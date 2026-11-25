//! Middle pane: the entry list. Virtualised (only visible rows are in the
//! DOM), keyset-paginated, optionally grouped by date, with a "new entries"
//! pill instead of list jumps.

use std::collections::HashSet;

use leptos::{html, prelude::*};
use lumen_types::*;

use crate::{
    icons::{I, Icon},
    state::{App, EntryMenu, Pane, Source, app},
    util::{full_date, proxied, relative_time, safe_snippet},
};

/// Entry row height (px).
pub const ROW_H: f64 = 92.0;
/// Date header height (px).
const HEADER_H: f64 = 34.0;
/// Extra pixels rendered above and below the viewport.
const OVERSCAN_PX: f64 = 600.0;

fn source_title(app: App) -> String {
    match app.source.get() {
        Source::All => format!("All {}", app.view.get().label().to_lowercase()),
        Source::Feed(id) => app
            .feed(id)
            .map(|f| f.display_title().to_string())
            .unwrap_or_else(|| "Feed".into()),
        Source::Folder(id) => app
            .folder(id)
            .map(|f| f.name)
            .unwrap_or_else(|| "Folder".into()),
        Source::Starred => "Starred".into(),
        Source::ReadLater => "Read later".into(),
        Source::History => "History".into(),
        Source::Everything => "Everything".into(),
        Source::Search(q) => format!("“{q}”"),
    }
}

/// One rendered row: a date header or an entry (index into `App::entries`).
#[derive(Debug, Clone, PartialEq)]
enum Item {
    Header(String),
    Entry(usize),
}

#[derive(Debug, Clone, PartialEq, Default)]
struct Layout {
    items: Vec<Item>,
    tops: Vec<f64>,
    height: f64,
}

impl Layout {
    fn item_height(i: &Item) -> f64 {
        match i {
            Item::Header(_) => HEADER_H,
            Item::Entry(_) => ROW_H,
        }
    }
    /// Index of the first item whose bottom is below `y`.
    fn first_after(&self, y: f64) -> usize {
        self.tops.partition_point(|t| *t + ROW_H <= y)
    }
    fn top_of_entry(&self, idx: usize) -> Option<f64> {
        self.items
            .iter()
            .position(|it| *it == Item::Entry(idx))
            .map(|i| self.tops[i])
    }
}

/// "Today", "Yesterday", a weekday within the last week, else a date.
fn day_label(ts: i64) -> (i64, String) {
    let d = js_sys::Date::new(&wasm_bindgen::JsValue::from_f64(ts as f64));
    let day = js_sys::Date::new_with_year_month_day(
        d.get_full_year(),
        d.get_month() as i32,
        d.get_date() as i32,
    );
    let now = js_sys::Date::new_0();
    let today = js_sys::Date::new_with_year_month_day(
        now.get_full_year(),
        now.get_month() as i32,
        now.get_date() as i32,
    );
    let days = ((today.get_time() - day.get_time()) / 86_400_000.0).round() as i64;
    let weekdays = [
        "Sunday",
        "Monday",
        "Tuesday",
        "Wednesday",
        "Thursday",
        "Friday",
        "Saturday",
    ];
    let months = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let wd = weekdays[d.get_day() as usize % 7];
    let label = match days {
        i64::MIN..=0 => "Today".to_string(),
        1 => "Yesterday".to_string(),
        2..=6 => wd.to_string(),
        _ if d.get_full_year() == now.get_full_year() => {
            format!(
                "{}, {} {}",
                &wd[..3],
                months[d.get_month() as usize % 12],
                d.get_date()
            )
        }
        _ => format!(
            "{} {}, {}",
            months[d.get_month() as usize % 12],
            d.get_date(),
            d.get_full_year()
        ),
    };
    (day.get_time() as i64, label)
}

#[component]
pub fn Timeline() -> impl IntoView {
    let app = app();
    let scroller = NodeRef::<html::Div>::new();
    let scroll_top = RwSignal::new(0.0_f64);
    let viewport = RwSignal::new(800.0_f64);
    let search_input = NodeRef::<html::Input>::new();

    let layout = Memo::new(move |_| {
        let group =
            app.ui.with(|u| u.group_by_date) && !matches!(app.source.get(), Source::Search(_));
        app.entries.with(|l| {
            let mut items = Vec::with_capacity(l.len() + 16);
            let mut last_day = None;
            for (i, e) in l.iter().enumerate() {
                if group {
                    let (day, label) = day_label(e.published_at.unwrap_or(e.inserted_at));
                    if last_day != Some(day) {
                        items.push(Item::Header(label));
                        last_day = Some(day);
                    }
                }
                items.push(Item::Entry(i));
            }
            let mut tops = Vec::with_capacity(items.len());
            let mut y = 0.0;
            for it in &items {
                tops.push(y);
                y += Layout::item_height(it);
            }
            Layout {
                items,
                tops,
                height: y,
            }
        })
    });

    // Measure the viewport on mount and on resize.
    let measure = move || {
        if let Some(el) = scroller.get_untracked() {
            viewport.set(el.client_height() as f64);
        }
    };
    Effect::new(move |_| {
        if scroller.get().is_some() {
            measure();
        }
    });
    let _resize = window_event_listener(leptos::ev::resize, move |_| measure());

    // Reset scroll when the list is replaced.
    let marked: StoredValue<HashSet<i64>> = StoredValue::new(HashSet::new());
    Effect::new(move |_| {
        app.list_gen.track();
        if let Some(el) = scroller.get_untracked() {
            el.set_scroll_top(0);
        }
        scroll_top.set(0.0);
        marked.update_value(|m| m.clear());
    });

    // Keep the selected row in view (keyboard navigation).
    Effect::new(move |_| {
        let Some(id) = app.selected.get() else { return };
        let Some(i) = app
            .entries
            .with_untracked(|l| l.iter().position(|e| e.id == id))
        else {
            return;
        };
        let Some(top) = layout.with_untracked(|l| l.top_of_entry(i)) else {
            return;
        };
        let Some(el) = scroller.get_untracked() else {
            return;
        };
        let st = el.scroll_top() as f64;
        let h = el.client_height() as f64;
        if top < st {
            el.set_scroll_top(top as i32);
        } else if top + ROW_H > st + h {
            el.set_scroll_top((top + ROW_H - h) as i32);
        }
    });

    let range = Memo::new(move |_| {
        let st = scroll_top.get();
        let vh = viewport.get();
        layout.with(|l| {
            let start = l.first_after((st - OVERSCAN_PX).max(0.0));
            let end = l.first_after(st + vh + OVERSCAN_PX).min(l.items.len());
            (start, end.max(start))
        })
    });

    // Infinite scroll.
    Effect::new(move |_| {
        let (_, end) = range.get();
        let n = layout.with(|l| l.items.len());
        if n > 0 && end + 15 >= n && app.cursor.with(|c| c.is_some()) {
            app.load_more();
        }
    });

    // Mark entries read once they scroll out of view above (optional).
    let pending_scroll_mark = StoredValue::new(false);
    Effect::new(move |_| {
        let st = scroll_top.get();
        if !app.ui.with_untracked(|u| u.mark_read_on_scroll)
            || st <= 0.0
            || pending_scroll_mark.get_value()
        {
            return;
        }
        pending_scroll_mark.set_value(true);
        set_timeout(
            move || {
                pending_scroll_mark.try_set_value(false);
                let Some(st) = scroll_top.try_get_untracked() else {
                    return;
                };
                let ids: Vec<i64> = layout.with_untracked(|l| {
                    app.entries.with_untracked(|entries| {
                        l.items
                            .iter()
                            .zip(&l.tops)
                            .take_while(|(_, top)| **top + ROW_H <= st)
                            .filter_map(|(it, _)| match it {
                                Item::Entry(i) => entries
                                    .get(*i)
                                    .filter(|e| e.read_at.is_none())
                                    .map(|e| e.id),
                                Item::Header(_) => None,
                            })
                            .filter(|id| marked.with_value(|m| !m.contains(id)))
                            .collect()
                    })
                });
                if !ids.is_empty() {
                    marked.update_value(|m| m.extend(ids.iter().copied()));
                    app.mark_read_batch(ids);
                }
            },
            std::time::Duration::from_millis(400),
        );
    });

    let visible = move || {
        let (start, end) = range.get();
        layout.with(|l| {
            app.entries.with(|entries| {
                (start..end)
                    .filter_map(|i| {
                        let top = l.tops[i];
                        match &l.items[i] {
                            Item::Header(label) => Some((top, None, label.clone())),
                            Item::Entry(idx) => entries
                                .get(*idx)
                                .map(|e| (top, Some(e.clone()), String::new())),
                        }
                    })
                    .collect::<Vec<_>>()
            })
        })
    };

    let is_collection = move || {
        matches!(
            app.source.get(),
            Source::Starred | Source::ReadLater | Source::History | Source::Search(_)
        )
    };
    let oldest_first = move || {
        app.ui.track();
        app.source.track();
        app.tree.track();
        app.effective_sort() == SortOrder::Oldest
    };

    view! {
        <section class="timeline" aria-label="Entries" on:click=move |_| app.focus.set(Pane::List)>
            <header class="pane-head">
                <button class="icon-btn mobile-only" aria-label="Subscriptions" on:click=move |ev| { ev.stop_propagation(); app.focus.set(Pane::Sidebar); }>
                    <Icon i=I::Back />
                </button>
                <Show when=move || app.ui.with(|u| u.sidebar_collapsed)>
                    <button class="icon-btn desktop-only" title="Show subscriptions (⌘B)" aria-label="Show subscriptions"
                        on:click=move |_| app.update_ui(|u| u.sidebar_collapsed = false)>
                        <Icon i=I::Layers />
                    </button>
                </Show>
                <h1 class="pane-title" title=move || source_title(app)>{move || source_title(app)}</h1>
                <div class="head-actions">
                    <Show when=move || !is_collection()>
                        <div class="segmented" role="group" aria-label="Filter">
                            <button class:on=move || !app.unread_only.get() on:click=move |_| app.set_unread_only(false)>"All"</button>
                            <button class:on=move || app.unread_only.get() on:click=move |_| app.set_unread_only(true)>"Unread"</button>
                        </div>
                        <button class="icon-btn"
                            title=move || if oldest_first() { "Oldest first (click for newest)" } else { "Newest first (click for oldest)" }
                            aria-label="Sort order"
                            on:click=move |_| crate::commands::run(app, "timeline.sort")>
                            <span class="sort-glyph" class:flip=oldest_first><Icon i=I::Download size=16 /></span>
                        </button>
                        <button class="icon-btn" title="Mark all as read (Shift+A)" aria-label="Mark all as read" on:click=move |_| app.mark_all_read()>
                            <Icon i=I::CheckAll />
                        </button>
                        <button class="icon-btn" title="Refresh (R)" aria-label="Refresh" on:click=move |_| app.refresh_current()>
                            <Icon i=I::Refresh />
                        </button>
                    </Show>
                </div>
            </header>
            <form class="search" role="search" on:submit=move |ev| {
                ev.prevent_default();
                let q = search_input.get_untracked().map(|i| i.value()).unwrap_or_default();
                let q = q.trim().to_string();
                if q.is_empty() { app.select_source(Source::All) } else { app.select_source(Source::Search(q)) }
            }>
                <Icon i=I::Search size=16 />
                <input id="search" node_ref=search_input type="search" placeholder="Search everything" aria-label="Search entries"
                    autocomplete="off"
                    on:keydown=move |ev| {
                        if ev.key() == "Escape" {
                            if let Some(i) = search_input.get_untracked() { i.set_value(""); let _ = i.blur(); }
                            if matches!(app.source.get_untracked(), Source::Search(_)) { app.select_source(Source::All); }
                        }
                    } />
                <kbd>"/"</kbd>
            </form>

            <Show when=move || { app.pending_new.get() > 0 }>
                <button class="new-pill" on:click=move |_| app.show_new()>
                    {move || { let n = app.pending_new.get(); if n == 1 { "1 new entry".to_string() } else { format!("{n} new entries") } }}
                </button>
            </Show>

            <div class="scroller" node_ref=scroller role="list" tabindex="-1"
                class:dim-read=move || app.ui.with(|u| u.dim_read)
                class:no-thumbs=move || !app.ui.with(|u| u.show_thumbnails)
                class:thumbs-original=move || app.ui.with(|u| u.thumbnail_ratio == ThumbnailRatio::Original)
                on:scroll=move |_| if let Some(el) = scroller.get_untracked() { scroll_top.set(el.scroll_top() as f64) }>
                <div class="spacer" style:height=move || format!("{}px", layout.with(|l| l.height))>
                    <For each=visible
                        key=|(top, e, label)| match e {
                            Some(e) => format!("{top}-{}-{}-{}-{}-{}", e.id, e.read_at.is_some(), e.starred_at.is_some(), e.read_later_at.is_some(), e.media.len()),
                            None => format!("{top}-h-{label}"),
                        }
                        children=move |(top, e, label)| match e {
                            Some(e) => view! { <EntryRow top=top entry=e /> }.into_any(),
                            None => view! { <h2 class="date-header" style:top=format!("{top}px")>{label}</h2> }.into_any(),
                        } />
                </div>
                <Show when=move || app.loaded_once.get() && !app.loading.get() && app.entries.with(|l| l.is_empty())>
                    <EmptyList />
                </Show>
                <Show when=move || !app.loaded_once.get()>
                    <div class="skeletons" aria-hidden="true">
                        {(0..8).map(|_| view! { <div class="skeleton-row"><span></span><span></span><span></span></div> }).collect_view()}
                    </div>
                </Show>
            </div>
        </section>
    }
}

#[component]
fn EntryRow(top: f64, entry: EntrySummary) -> impl IntoView {
    let app = app();
    let id = entry.id;
    let feed = entry.feed_id.and_then(|f| app.feed(f));
    let feed_name = feed
        .as_ref()
        .map(|f| f.display_title().to_string())
        .unwrap_or_default();
    let ts = entry.published_at.unwrap_or(entry.inserted_at);
    let thumb = entry
        .media
        .iter()
        .find(|m| m.kind == MediaKind::Image)
        .or_else(|| entry.media.first())
        .map(|m| {
            proxied(
                m.preview_url.as_deref().unwrap_or(&m.url),
                app.proxy_images.get_untracked(),
            )
        });
    let snippet = app
        .snippets
        .with_untracked(|s| s.get(&id).map(|s| safe_snippet(s)));
    let read = entry.read_at.is_some();
    let starred = entry.starred_at.is_some();
    let later = entry.read_later_at.is_some();
    let title = entry.title.clone().unwrap_or_else(|| {
        entry
            .description
            .clone()
            .unwrap_or_else(|| "Untitled".into())
    });
    let excerpt = if entry.title.is_some() {
        entry.description.clone().unwrap_or_default()
    } else {
        String::new()
    };

    // Hover-to-read: only if the pointer stays on the row long enough.
    let hover_token = StoredValue::new(0u32);
    let on_enter = move |_| {
        if read || !app.ui.with_untracked(|u| u.mark_read_on_hover) {
            return;
        }
        let token = hover_token.get_value().wrapping_add(1);
        hover_token.set_value(token);
        let delay = app.ui.with_untracked(|u| u.hover_delay_ms) as u64;
        set_timeout(
            move || {
                if hover_token.try_get_value() == Some(token) {
                    app.set_read(id, true);
                }
            },
            std::time::Duration::from_millis(delay),
        );
    };
    let on_leave = move |_| {
        hover_token.try_update_value(|t| *t = t.wrapping_add(1));
    };

    view! {
        <article role="listitem" class="entry-row"
            class:read=read
            class:selected=move || app.selected.get() == Some(id)
            style:top=format!("{top}px")
            style:height=format!("{ROW_H}px")
            on:mouseenter=on_enter
            on:mouseleave=on_leave
            on:contextmenu=move |ev| {
                ev.prevent_default();
                app.entry_menu.set(Some(EntryMenu { id, x: ev.client_x() as f64, y: ev.client_y() as f64 }));
            }
            on:click=move |ev| {
                // Don't let the list's own click handler pull focus back.
                ev.stop_propagation();
                app.open_entry(id);
                app.focus.set(Pane::Reader);
            }>
            <span class="unread-mark" aria-label=if read { "" } else { "Unread" }></span>
            <div class="entry-text">
                <div class="entry-meta">
                    <span class="feed-name">{feed_name}</span>
                    <span class="sep">"·"</span>
                    <time title=full_date(ts)>{relative_time(ts)}</time>
                    {starred.then(|| view! { <span class="flag star" title="Starred"><Icon i=I::StarFilled size=12 /></span> })}
                    {later.then(|| view! { <span class="flag later" title="Read later"><Icon i=I::BookmarkFilled size=12 /></span> })}
                </div>
                <h2 class="entry-title">{title}</h2>
                {match snippet {
                    Some(s) => view! { <p class="entry-excerpt" inner_html=s></p> }.into_any(),
                    None => view! { <p class="entry-excerpt">{excerpt}</p> }.into_any(),
                }}
            </div>
            {thumb.map(|src| view! { <img class="thumb" src=src alt="" loading="lazy" decoding="async"
                on:error=|ev| {
                    use wasm_bindgen::JsCast;
                    if let Some(t) = ev.target().and_then(|t| t.dyn_into::<web_sys::HtmlElement>().ok()) {
                        let _ = t.style().set_property("display", "none");
                    }
                } /> })}
            <div class="row-actions" on:click=|ev| ev.stop_propagation()>
                <button class="icon-btn small" title="Star (S)" aria-label="Star" on:click=move |_| app.toggle_star(id)>
                    <Icon i=if starred { I::StarFilled } else { I::Star } size=15 />
                </button>
                <button class="icon-btn small" title="Read later (B)" aria-label="Read later" on:click=move |_| app.toggle_read_later(id)>
                    <Icon i=if later { I::BookmarkFilled } else { I::Bookmark } size=15 />
                </button>
                <button class="icon-btn small" title=if read { "Mark unread (M)" } else { "Mark read (M)" } aria-label="Toggle read" on:click=move |_| app.toggle_read(id)>
                    <Icon i=if read { I::Circle } else { I::Check } size=15 />
                </button>
            </div>
        </article>
    }
}

#[component]
fn EmptyList() -> impl IntoView {
    let app = app();
    let message = move || match app.source.get() {
        Source::Starred => "Nothing starred yet. Press S on an entry to keep it here.".to_string(),
        Source::ReadLater => {
            "Nothing saved for later. Press B on an entry to queue it.".to_string()
        }
        Source::History => "Entries you read show up here.".to_string(),
        Source::Search(_) => "No matches.".to_string(),
        _ if app.unread_only.get() => "All caught up.".to_string(),
        _ if app
            .tree
            .with(|t| t.feeds.is_empty() && t.folders.is_empty()) =>
        {
            "Press ⌘K to add your first feed, or import an OPML file.".to_string()
        }
        _ => "No entries here yet.".to_string(),
    };
    view! { <div class="empty"><p>{message}</p></div> }
}
