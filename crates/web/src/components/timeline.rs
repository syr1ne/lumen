//! Middle pane: the entry list. Virtualised (only visible rows are in the
//! DOM), keyset-paginated, with a "new entries" pill instead of list jumps.

use leptos::{html, prelude::*};
use lumen_types::*;

use crate::{
    icons::{I, Icon},
    state::{App, Pane, Source, app},
    util::{full_date, proxied, relative_time, safe_snippet},
};

/// Fixed row height (px) — keeps virtualisation O(1).
pub const ROW_H: f64 = 92.0;
const OVERSCAN: usize = 8;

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
        Source::Search(q) => format!("“{q}”"),
    }
}

#[component]
pub fn Timeline() -> impl IntoView {
    let app = app();
    let scroller = NodeRef::<html::Div>::new();
    let scroll_top = RwSignal::new(0.0_f64);
    let viewport = RwSignal::new(800.0_f64);
    let search_input = NodeRef::<html::Input>::new();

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
    Effect::new(move |_| {
        app.list_gen.track();
        if let Some(el) = scroller.get_untracked() {
            el.set_scroll_top(0);
        }
        scroll_top.set(0.0);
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
        let Some(el) = scroller.get_untracked() else {
            return;
        };
        let top = i as f64 * ROW_H;
        let st = el.scroll_top() as f64;
        let h = el.client_height() as f64;
        if top < st {
            el.set_scroll_top(top as i32);
        } else if top + ROW_H > st + h {
            el.set_scroll_top((top + ROW_H - h) as i32);
        }
    });

    let range = Memo::new(move |_| {
        let len = app.entries.with(|l| l.len());
        let first = (scroll_top.get() / ROW_H).floor() as usize;
        let start = first.saturating_sub(OVERSCAN);
        let end = (first + (viewport.get() / ROW_H).ceil() as usize + OVERSCAN).min(len);
        (start, end)
    });

    // Infinite scroll.
    Effect::new(move |_| {
        let (_, end) = range.get();
        let len = app.entries.with(|l| l.len());
        if len > 0 && end + 15 >= len && app.cursor.with(|c| c.is_some()) {
            app.load_more();
        }
    });

    let visible = move || {
        let (start, end) = range.get();
        app.entries.with(|l| {
            l[start.min(l.len())..end.min(l.len())]
                .iter()
                .cloned()
                .enumerate()
                .map(|(i, e)| (start + i, e))
                .collect::<Vec<_>>()
        })
    };

    let is_collection = move || {
        matches!(
            app.source.get(),
            Source::Starred | Source::ReadLater | Source::History | Source::Search(_)
        )
    };

    view! {
        <section class="timeline" aria-label="Entries" on:click=move |_| app.focus.set(Pane::List)>
            <header class="pane-head">
                <button class="icon-btn mobile-only" aria-label="Subscriptions" on:click=move |ev| { ev.stop_propagation(); app.focus.set(Pane::Sidebar); }>
                    <Icon i=I::Back />
                </button>
                <h1 class="pane-title" title=move || source_title(app)>{move || source_title(app)}</h1>
                <div class="head-actions">
                    <Show when=move || !is_collection()>
                        <div class="segmented" role="group" aria-label="Filter">
                            <button class:on=move || !app.unread_only.get() on:click=move |_| { app.unread_only.set(false); app.reload_entries(); }>"All"</button>
                            <button class:on=move || app.unread_only.get() on:click=move |_| { app.unread_only.set(true); app.reload_entries(); }>"Unread"</button>
                        </div>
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
                    on:keydown=move |ev| if ev.key() == "Escape" {
                        if let Some(i) = search_input.get_untracked() { i.set_value(""); let _ = i.blur(); }
                        if matches!(app.source.get_untracked(), Source::Search(_)) { app.select_source(Source::All); }
                    } />
                <kbd>"/"</kbd>
            </form>

            <Show when=move || { app.pending_new.get() > 0 }>
                <button class="new-pill" on:click=move |_| app.show_new()>
                    {move || { let n = app.pending_new.get(); if n == 1 { "1 new entry".to_string() } else { format!("{n} new entries") } }}
                </button>
            </Show>

            <div class="scroller" node_ref=scroller role="list" tabindex="-1"
                on:scroll=move |_| if let Some(el) = scroller.get_untracked() { scroll_top.set(el.scroll_top() as f64) }>
                <div class="spacer" style:height=move || format!("{}px", app.entries.with(|l| l.len()) as f64 * ROW_H)>
                    <For each=visible
                        key=|(i, e)| format!("{i}-{}-{}-{}-{}-{}", e.id, e.read_at.is_some(), e.starred_at.is_some(), e.read_later_at.is_some(), e.media.len())
                        children=move |(i, e)| view! { <EntryRow index=i entry=e /> } />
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
fn EntryRow(index: usize, entry: EntrySummary) -> impl IntoView {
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

    view! {
        <article role="listitem" class="entry-row"
            class:read=read
            class:selected=move || app.selected.get() == Some(id)
            style:top=format!("{}px", index as f64 * ROW_H)
            style:height=format!("{ROW_H}px")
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
                on:error=|ev| { use wasm_bindgen::JsCast; if let Some(t) = ev.target().and_then(|t| t.dyn_into::<web_sys::HtmlElement>().ok()) { let _ = t.style().set_property("display", "none"); } } /> })}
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
