//! Middle pane: the entry list. Each view has its own layout:
//!
//! * rows (Articles, Audio, Notifications), optionally grouped by date
//! * a grid (Videos, Pictures in grid mode) or masonry (Pictures)
//! * a flowing column of posts (Social)
//!
//! Rows, grids and masonry are virtualised: positions are computed up front
//! from known sizes and only boxes near the viewport are in the DOM. Social
//! posts have unpredictable heights, so they flow normally and rely on
//! `content-visibility: auto` to skip rendering off-screen posts.
//!
//! Lists are keyset-paginated, with a "new entries" pill instead of jumps.

use std::collections::HashSet;

use leptos::{html, prelude::*};
use lumen_types::*;
use wasm_bindgen::{JsCast, prelude::Closure};

use crate::tf;

use crate::{
    components::views::{
        AudioRow, NotificationRow, PICTURE_CAPTION_H, PictureTile, Rect, RowActions, SocialCard,
        VIDEO_CAPTION_H, VideoCard, feed_name, open_menu,
    },
    i18n::t,
    icons::{I, Icon},
    state::{App, Source, app},
    util::{full_date, proxied, relative_time, safe_snippet},
};

/// Article row height (px).
pub const ROW_H: f64 = 92.0;
const AUDIO_ROW_H: f64 = 96.0;
const NOTIFICATION_ROW_H: f64 = 58.0;
/// Date header height (px).
const HEADER_H: f64 = 34.0;
/// Extra pixels rendered above and below the viewport.
const OVERSCAN_PX: f64 = 700.0;
/// Grid padding and gap (px).
const PAD: f64 = 14.0;
const GAP: f64 = 12.0;

/// The name of the list being shown (without any search).
pub fn source_title(app: App) -> String {
    match app.source.get() {
        Source::All => match app.view.get() {
            ViewType::Articles => t("All articles"),
            ViewType::Social => t("All social"),
            ViewType::Pictures => t("All pictures"),
            ViewType::Videos => t("All videos"),
            ViewType::Audio => t("All audio"),
            ViewType::Notifications => t("All notifications"),
        },
        Source::Feed(id) => app
            .feed(id)
            .map(|f| f.display_title().to_string())
            .unwrap_or_else(|| t("Feed")),
        Source::Folder(id) => app
            .folder(id)
            .map(|f| f.name)
            .unwrap_or_else(|| t("Folder")),
        Source::Starred => t("Starred"),
        Source::ReadLater => t("Read later"),
        Source::History => t("History"),
        Source::Everything => t("Everything"),
        Source::List(id) => app
            .collections
            .with(|c| c.lists.iter().find(|l| l.id == id).map(|l| l.title.clone()))
            .unwrap_or_else(|| t("List")),
        Source::Inbox(id) => app
            .collections
            .with(|c| {
                c.inboxes
                    .iter()
                    .find(|l| l.id == id)
                    .map(|l| l.title.clone())
            })
            .unwrap_or_else(|| t("Inbox")),
        Source::Smart(id) => app
            .collections
            .with(|c| c.smart.iter().find(|l| l.id == id).map(|l| l.name.clone()))
            .unwrap_or_else(|| t("Smart folder")),
    }
}

/// The heading: the list, or the search and the list it searches.
fn list_title(app: App) -> String {
    match app.search.get() {
        Some(q) => tf!("“{query}” in {list}", query = q, list = source_title(app)),
        None => source_title(app),
    }
}

/// What the search box searches.
fn search_placeholder(app: App) -> String {
    match app.source.get() {
        Source::Everything => t("Search everything"),
        _ => tf!("Search in {list}", list = source_title(app)),
    }
}

/// How the current list is laid out.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Mode {
    Rows(ViewType, f64),
    Grid {
        min_w: f64,
        ratio: f64,
        caption: f64,
        video: bool,
    },
    Masonry {
        min_w: f64,
        caption: f64,
    },
    Flow,
}

/// One rendered box: a date header or an entry (index into `App::entries`).
#[derive(Debug, Clone, PartialEq)]
enum Item {
    Header(String),
    Entry(usize),
}

#[derive(Debug, Clone, PartialEq, Default)]
struct Layout {
    items: Vec<Item>,
    rects: Vec<Rect>,
    height: f64,
}

impl Layout {
    fn rect_of_entry(&self, idx: usize) -> Option<Rect> {
        self.items
            .iter()
            .position(|it| *it == Item::Entry(idx))
            .map(|i| self.rects[i])
    }
}

fn columns(width: f64, min_w: f64) -> (usize, f64) {
    let inner = (width - 2.0 * PAD).max(min_w);
    let cols = (((inner + GAP) / (min_w + GAP)).floor() as usize).max(1);
    let w = (inner - GAP * (cols as f64 - 1.0)) / cols as f64;
    (cols, w)
}

/// Height / width of an entry's first image, clamped to sane tiles.
fn aspect(e: &EntrySummary) -> Option<f64> {
    let m = e.media.iter().find(|m| m.kind == MediaKind::Image)?;
    Some(match (m.width, m.height) {
        (Some(w), Some(h)) if w > 0 && h > 0 => (h as f64 / w as f64).clamp(0.4, 2.0),
        _ => 0.75,
    })
}

fn compute_layout(mode: Mode, entries: &[EntrySummary], width: f64, group: bool) -> Layout {
    let mut items = Vec::with_capacity(entries.len() + 16);
    let mut rects = Vec::with_capacity(entries.len() + 16);
    let height = match mode {
        Mode::Rows(_, h) => {
            let mut y = 0.0;
            let mut last_day = None;
            for (i, e) in entries.iter().enumerate() {
                if group {
                    let (day, label) = day_label(e.published_at.unwrap_or(e.inserted_at));
                    if last_day != Some(day) {
                        items.push(Item::Header(label));
                        rects.push(Rect {
                            x: 0.0,
                            y,
                            w: width,
                            h: HEADER_H,
                        });
                        y += HEADER_H;
                        last_day = Some(day);
                    }
                }
                items.push(Item::Entry(i));
                rects.push(Rect {
                    x: 0.0,
                    y,
                    w: width,
                    h,
                });
                y += h;
            }
            y
        }
        Mode::Grid {
            min_w,
            ratio,
            caption,
            ..
        } => {
            let (cols, w) = columns(width, min_w);
            let h = (w * ratio + caption).round();
            for i in 0..entries.len() {
                let (r, c) = (i / cols, i % cols);
                items.push(Item::Entry(i));
                rects.push(Rect {
                    x: PAD + c as f64 * (w + GAP),
                    y: PAD + r as f64 * (h + GAP),
                    w,
                    h,
                });
            }
            let rows = entries.len().div_ceil(cols);
            if rows == 0 {
                0.0
            } else {
                PAD * 2.0 + rows as f64 * (h + GAP) - GAP
            }
        }
        Mode::Masonry { min_w, caption } => {
            let (cols, w) = columns(width, min_w);
            let mut tops = vec![PAD; cols];
            for (i, e) in entries.iter().enumerate() {
                let media_h = match aspect(e) {
                    Some(a) => (w * a).round(),
                    None => 120.0,
                };
                let h = media_h + caption;
                let c = (0..cols)
                    .min_by(|a, b| tops[*a].total_cmp(&tops[*b]))
                    .unwrap_or(0);
                items.push(Item::Entry(i));
                rects.push(Rect {
                    x: PAD + c as f64 * (w + GAP),
                    y: tops[c],
                    w,
                    h,
                });
                tops[c] += h + GAP;
            }
            if entries.is_empty() {
                0.0
            } else {
                tops.into_iter().fold(0.0, f64::max) - GAP + PAD
            }
        }
        Mode::Flow => 0.0,
    };
    Layout {
        items,
        rects,
        height,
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
    let short_weekdays = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
    let months = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let wd = d.get_day() as usize % 7;
    let month = t(months[d.get_month() as usize % 12]);
    let label = match days {
        i64::MIN..=0 => t("Today"),
        1 => t("Yesterday"),
        2..=6 => t(weekdays[wd]),
        _ if d.get_full_year() == now.get_full_year() => tf!(
            "{weekday}, {month} {day}",
            weekday = t(short_weekdays[wd]),
            month = month,
            day = d.get_date()
        ),
        _ => tf!(
            "{month} {day}, {year}",
            month = month,
            day = d.get_date(),
            year = d.get_full_year()
        ),
    };
    (day.get_time() as i64, label)
}

/// Ids of the unread social posts whose cards satisfy `pred(top, bottom)`
/// (coordinates relative to the scroller's visible top).
fn flow_cards(scroller: &web_sys::HtmlElement, pred: impl Fn(f64, f64, f64) -> bool) -> Vec<i64> {
    let base = scroller.get_bounding_client_rect();
    let vh = base.height();
    let mut out = vec![];
    if let Ok(cards) = scroller.query_selector_all(".social-card:not(.read)") {
        for i in 0..cards.length() {
            let Some(el) = cards
                .get(i)
                .and_then(|n| n.dyn_into::<web_sys::Element>().ok())
            else {
                continue;
            };
            let r = el.get_bounding_client_rect();
            let (top, bottom) = (r.top() - base.top(), r.bottom() - base.top());
            if pred(top, bottom, vh)
                && let Some(id) = el.get_attribute("data-entry").and_then(|v| v.parse().ok())
            {
                out.push(id);
            }
        }
    }
    out
}

/// Sort the loaded entries by AI relevance (again: back to the normal order).
pub fn rank_by_ai(app: App) {
    if app.ai.ranking.get_untracked() {
        app.reload_entries();
        return;
    }
    let ids: Vec<i64> = app
        .entries
        .with_untracked(|e| e.iter().take(150).map(|x| x.id).collect());
    if ids.len() < 2 {
        return;
    }
    app.toast(t("Ranking with AI…"));
    leptos::task::spawn_local(async move {
        match crate::api::rank(&ids).await {
            Ok(order) => {
                app.entries.update(|list| {
                    let pos: std::collections::HashMap<i64, usize> =
                        order.iter().enumerate().map(|(i, id)| (*id, i)).collect();
                    list.sort_by_key(|e| pos.get(&e.id).copied().unwrap_or(usize::MAX));
                });
                app.ai.ranking.set(true);
            }
            Err(e) => app.error(tf!("Couldn't rank: {error}", error = e)),
        }
    });
}

#[component]
pub fn Timeline() -> impl IntoView {
    let app = app();
    let scroller = NodeRef::<html::Div>::new();
    let scroll_top = RwSignal::new(0.0_f64);
    let viewport = RwSignal::new(800.0_f64);
    let search_input = NodeRef::<html::Input>::new();

    // Translate titles of what's listed (cached ones, and feeds with
    // auto-translate on).
    Effect::new(move |_| {
        let ids: Vec<i64> = app.entries.with(|e| e.iter().map(|x| x.id).collect());
        app.ai.settings.track();
        untrack(|| app.ai.translate_list(ids));
    });
    // A new list isn't ranked.
    Effect::new(move |_| {
        app.list_gen.track();
        app.ai.ranking.set(false);
    });
    let rank = move |_| rank_by_ai(app);

    let mode = Memo::new(move |_| {
        let view = app.list_view();
        let image_only = app.ui.with(|u| u.pictures_image_only);
        let caption = if image_only { 0.0 } else { PICTURE_CAPTION_H };
        match view {
            ViewType::Articles => Mode::Rows(view, ROW_H),
            ViewType::Audio => Mode::Rows(view, AUDIO_ROW_H),
            ViewType::Notifications => Mode::Rows(view, NOTIFICATION_ROW_H),
            ViewType::Social => Mode::Flow,
            ViewType::Pictures if app.pictures_masonry() => Mode::Masonry {
                min_w: 220.0,
                caption,
            },
            ViewType::Pictures => Mode::Grid {
                min_w: 180.0,
                ratio: 1.0,
                caption,
                video: false,
            },
            ViewType::Videos => Mode::Grid {
                min_w: 270.0,
                ratio: 9.0 / 16.0,
                caption: VIDEO_CAPTION_H,
                video: true,
            },
        }
    });

    let layout = Memo::new(move |_| {
        let m = mode.get();
        let group = matches!(m, Mode::Rows(..))
            && app.ui.with(|u| u.group_by_date)
            && app.search.with(Option::is_none);
        let width = app.list_width.get();
        app.entries.with(|l| compute_layout(m, l, width, group))
    });

    // Measure the viewport and the list width (panes resize independently of
    // the window, so watch the element itself).
    let measure = move || {
        if let Some(el) = scroller.get_untracked() {
            viewport.set(el.client_height() as f64);
            let w = el.client_width() as f64;
            if w > 0.0 && (w - app.list_width.get_untracked()).abs() >= 1.0 {
                app.list_width.set(w);
            }
        }
    };
    Effect::new(move |_| {
        if let Some(el) = scroller.get() {
            measure();
            let cb = Closure::<dyn FnMut(js_sys::Array)>::new(move |_| measure());
            if let Ok(ro) = web_sys::ResizeObserver::new(cb.as_ref().unchecked_ref()) {
                ro.observe(&el);
                // The list pane lives as long as the app.
                std::mem::forget(ro);
            }
            cb.forget();
        }
    });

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

    // Keep the selected entry in view (keyboard navigation).
    Effect::new(move |_| {
        let Some(id) = app.selected.get() else { return };
        let Some(el) = scroller.get_untracked() else {
            return;
        };
        if mode.get_untracked() == Mode::Flow {
            if let Ok(Some(card)) = el.query_selector(&format!("[data-entry=\"{id}\"]")) {
                let opts = web_sys::ScrollIntoViewOptions::new();
                opts.set_block(web_sys::ScrollLogicalPosition::Nearest);
                card.scroll_into_view_with_scroll_into_view_options(&opts);
            }
            return;
        }
        let Some(i) = app
            .entries
            .with_untracked(|l| l.iter().position(|e| e.id == id))
        else {
            return;
        };
        let Some(r) = layout.with_untracked(|l| l.rect_of_entry(i)) else {
            return;
        };
        let st = el.scroll_top() as f64;
        let h = el.client_height() as f64;
        if r.y < st {
            el.set_scroll_top((r.y - if r.x > 0.0 { PAD } else { 0.0 }) as i32);
        } else if r.y + r.h > st + h {
            el.set_scroll_top((r.y + r.h - h + if r.x > 0.0 { PAD } else { 0.0 }) as i32);
        }
    });

    let visible_range = move |pad: f64| {
        let st = scroll_top.get();
        let vh = viewport.get();
        (st - pad, st + vh + pad)
    };

    // Infinite scroll.
    Effect::new(move |_| {
        let st = scroll_top.get();
        let vh = viewport.get();
        if !app.cursor.with(|c| c.is_some()) || app.entries.with(|l| l.is_empty()) {
            return;
        }
        let total = if mode.get() == Mode::Flow {
            scroller
                .get_untracked()
                .map(|el| el.scroll_height() as f64)
                .unwrap_or(0.0)
        } else {
            layout.with(|l| l.height)
        };
        if total - (st + vh) < 1800.0 {
            app.load_more();
        }
    });

    // Mark entries read once they scroll out of view above, and (Social,
    // Pictures) once they have been fully on screen — both optional.
    let pending_mark = StoredValue::new(false);
    Effect::new(move |_| {
        scroll_top.track();
        app.entries.track();
        let (on_scroll, on_render) = app
            .ui
            .with_untracked(|u| (u.mark_read_on_scroll, u.mark_read_on_render));
        let render_view = matches!(
            app.list_view_untracked(),
            ViewType::Social | ViewType::Pictures
        );
        if !(on_scroll || (on_render && render_view)) || pending_mark.get_value() {
            return;
        }
        pending_mark.set_value(true);
        set_timeout(
            move || {
                pending_mark.try_set_value(false);
                let Some(st) = scroll_top.try_get_untracked() else {
                    return;
                };
                let vh = viewport.get_untracked();
                let flow = mode.get_untracked() == Mode::Flow;
                let mut ids: Vec<i64> = if flow {
                    let Some(el) = scroller.get_untracked() else {
                        return;
                    };
                    flow_cards(&el, |top, bottom, vh| {
                        (on_scroll && st > 0.0 && bottom <= 0.0)
                            || (on_render && render_view && top >= -1.0 && bottom <= vh + 1.0)
                    })
                } else {
                    layout.with_untracked(|l| {
                        app.entries.with_untracked(|entries| {
                            l.items
                                .iter()
                                .zip(&l.rects)
                                .filter(|(_, r)| {
                                    (on_scroll && st > 0.0 && r.y + r.h <= st)
                                        || (on_render
                                            && render_view
                                            && r.y >= st - 1.0
                                            && r.y + r.h <= st + vh + 1.0)
                                })
                                .filter_map(|(it, _)| match it {
                                    Item::Entry(i) => entries
                                        .get(*i)
                                        .filter(|e| e.read_at.is_none())
                                        .map(|e| e.id),
                                    Item::Header(_) => None,
                                })
                                .collect()
                        })
                    })
                };
                ids.retain(|id| marked.with_value(|m| !m.contains(id)));
                if !ids.is_empty() {
                    marked.update_value(|m| m.extend(ids.iter().copied()));
                    app.mark_read_batch(ids);
                }
            },
            std::time::Duration::from_millis(if on_render { 900 } else { 400 }),
        );
    });

    let visible = move || {
        let (lo, hi) = visible_range(OVERSCAN_PX);
        layout.with(|l| {
            app.entries.with(|entries| {
                l.items
                    .iter()
                    .zip(&l.rects)
                    .filter(|(_, r)| r.y + r.h >= lo && r.y <= hi)
                    .filter_map(|(it, r)| match it {
                        Item::Header(label) => Some((*r, None, label.clone())),
                        Item::Entry(idx) => entries
                            .get(*idx)
                            .map(|e| (*r, Some(e.clone()), String::new())),
                    })
                    .collect::<Vec<_>>()
            })
        })
    };

    let is_collection = move || {
        app.search.with(Option::is_some)
            || matches!(
                app.source.get(),
                Source::Starred | Source::ReadLater | Source::History
            )
    };
    let oldest_first = move || {
        app.ui.track();
        app.source.track();
        app.tree.track();
        app.effective_sort() == SortOrder::Oldest
    };
    let pictures = move || app.list_view() == ViewType::Pictures;

    view! {
        <section class="timeline" aria-label=t("Entries")
            class:wide=move || app.is_wide()
            on:click=move |_| app.focus.set(crate::state::Pane::List)>
            <header class="pane-head">
                <button class="icon-btn mobile-only" aria-label=t("Subscriptions") on:click=move |ev| { ev.stop_propagation(); app.focus.set(crate::state::Pane::Sidebar); }>
                    <Icon i=I::Back />
                </button>
                <Show when=move || app.ui.with(|u| u.sidebar_collapsed)>
                    <button class="icon-btn desktop-only" title=t("Show subscriptions (⌘B)") aria-label=t("Show subscriptions")
                        on:click=move |_| app.update_ui(|u| u.sidebar_collapsed = false)>
                        <Icon i=I::Layers />
                    </button>
                </Show>
                <h1 class="pane-title" title=move || list_title(app)>{move || list_title(app)}</h1>
                <div class="head-actions">
                    <Show when=pictures>
                        <button class="icon-btn" title=move || if app.pictures_masonry() { t("Masonry layout (click for grid)") } else { t("Grid layout (click for masonry)") }
                            aria-label=t("Picture layout") on:click=move |_| crate::commands::run(app, "timeline.masonry")>
                            {move || view! { <Icon i=if app.pictures_masonry() { I::Masonry } else { I::Grid } /> }}
                        </button>
                        <button class="icon-btn" class:on=move || app.ui.with(|u| u.pictures_image_only)
                            title=t("Images only (hide captions)") aria-label=t("Images only")
                            aria-pressed=move || app.ui.with(|u| u.pictures_image_only).to_string()
                            on:click=move |_| crate::commands::run(app, "timeline.image_only")>
                            <Icon i=I::Picture />
                        </button>
                    </Show>
                    <Show when=move || app.list_view() == lumen_types::ViewType::Videos>
                        <button class="icon-btn text-btn shorts-toggle" class:on=move || app.ui.with(|u| u.show_shorts)
                            aria-pressed=move || app.ui.with(|u| u.show_shorts).to_string()
                            title=move || if app.ui.with(|u| u.show_shorts) { t("YouTube Shorts are shown (click to hide them)") } else { t("YouTube Shorts are hidden (click to show them)") }
                            on:click=move |_| app.set_show_shorts(!app.ui.with_untracked(|u| u.show_shorts))>
                            <Icon i=I::Video size=16 /><span>{t("Shorts")}</span>
                        </button>
                    </Show>
                    <Show when=move || !is_collection()>
                        <div class="segmented" role="group" aria-label=t("Filter")>
                            <button class:on=move || !app.unread_only.get() on:click=move |_| app.set_unread_only(false)>{t("All")}</button>
                            <button class:on=move || app.unread_only.get() on:click=move |_| app.set_unread_only(true)>{t("Unread")}</button>
                        </div>
                        <button class="icon-btn"
                            title=move || if oldest_first() { t("Oldest first (click for newest)") } else { t("Newest first (click for oldest)") }
                            aria-label=t("Sort order")
                            on:click=move |_| crate::commands::run(app, "timeline.sort")>
                            <span class="sort-glyph" class:flip=oldest_first><Icon i=I::Download size=16 /></span>
                        </button>
                        <Show when=move || app.ai.ready(lumen_types::AiTask::Chat)>
                            <button class="icon-btn" class:on=move || app.ai.ranking.get()
                                title=move || if app.ai.ranking.get() { t("Sorted by AI relevance (click to undo)") } else { t("Sort by AI relevance") }
                                aria-label=t("Sort by AI relevance") aria-pressed=move || app.ai.ranking.get().to_string()
                                on:click=rank>
                                <Icon i=I::Sparkle />
                            </button>
                        </Show>
                        <button class="icon-btn" title=t("Mark all as read (Shift+A)") aria-label=t("Mark all as read") on:click=move |_| app.mark_all_read()>
                            <Icon i=I::CheckAll />
                        </button>
                        <button class="icon-btn" title=t("Refresh (R)") aria-label=t("Refresh") on:click=move |_| app.refresh_current()>
                            <Icon i=I::Refresh />
                        </button>
                    </Show>
                </div>
            </header>
            // Searches the list on screen; Everything searches the whole library.
            <form class="search" role="search" on:submit=move |ev| {
                ev.prevent_default();
                let q = search_input.get_untracked().map(|i| i.value()).unwrap_or_default();
                app.run_search(&q);
            }>
                <Icon i=I::Search size=16 />
                <input id="search" node_ref=search_input type="search"
                    placeholder=move || search_placeholder(app) aria-label=move || search_placeholder(app)
                    prop:value=move || app.search.get().unwrap_or_default()
                    maxlength=MAX_SEARCH_CHARS autocomplete="off"
                    on:keydown=move |ev| {
                        if ev.key() == "Escape" {
                            if let Some(i) = search_input.get_untracked() { i.set_value(""); let _ = i.blur(); }
                            // Back to the whole list that was searched.
                            if app.search.with_untracked(Option::is_some) { app.run_search(""); }
                        }
                    } />
                <kbd>"/"</kbd>
            </form>

            <Show when=move || { app.pending_new.get() > 0 }>
                <button class="new-pill" on:click=move |_| app.show_new()>
                    {move || { let n = app.pending_new.get(); if n == 1 { t("1 new entry") } else { tf!("{n} new entries", n = n) } }}
                </button>
            </Show>

            <div class="scroller" node_ref=scroller role="list" tabindex="-1"
                class:dim-read=move || app.ui.with(|u| u.dim_read)
                class:no-thumbs=move || !app.ui.with(|u| u.show_thumbnails)
                class:thumbs-original=move || app.ui.with(|u| u.thumbnail_ratio == ThumbnailRatio::Original)
                class:flow=move || mode.get() == Mode::Flow
                class:image-only=move || app.ui.with(|u| u.pictures_image_only)
                on:scroll=move |_| if let Some(el) = scroller.get_untracked() { scroll_top.set(el.scroll_top() as f64) }>
                {move || if mode.get() == Mode::Flow {
                    view! { <SocialFlow /> }.into_any()
                } else {
                    view! {
                        <div class="spacer" style:height=move || format!("{}px", layout.with(|l| l.height))>
                            <For each=visible
                                key=move |(r, e, label)| match e {
                                    Some(e) => format!("{:.0}-{:.0}-{:.0}-{}-{}-{}-{}-{}-{:?}-{}", r.x, r.y, r.w, e.id, e.read_at.is_some(), e.starred_at.is_some(), e.read_later_at.is_some(), e.media.len(), e.play_position.map(|p| p as i64), e.play_completed_at.is_some()),
                                    None => format!("{:.0}-h-{label}", r.y),
                                }
                                children=move |(r, e, label)| match (e, mode.get_untracked()) {
                                    (None, _) => view! { <h2 class="date-header" style:top=format!("{}px", r.y)>{label}</h2> }.into_any(),
                                    (Some(e), Mode::Rows(ViewType::Audio, _)) => view! { <AudioRow rect=r entry=e /> }.into_any(),
                                    (Some(e), Mode::Rows(ViewType::Notifications, _)) => view! { <NotificationRow rect=r entry=e /> }.into_any(),
                                    (Some(e), Mode::Grid { video: true, .. }) => view! { <VideoCard rect=r entry=e /> }.into_any(),
                                    (Some(e), Mode::Grid { .. } | Mode::Masonry { .. }) => {
                                        let image_only = app.ui.with_untracked(|u| u.pictures_image_only);
                                        view! { <PictureTile rect=r entry=e image_only=image_only /> }.into_any()
                                    }
                                    (Some(e), _) => view! { <EntryRow top=r.y entry=e /> }.into_any(),
                                } />
                        </div>
                    }.into_any()
                }}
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

/// Social posts in a normal flow (variable heights), with date headers.
#[component]
fn SocialFlow() -> impl IntoView {
    let app = app();
    // (key, entry or None for a date header, header label)
    let rows = move || {
        let group = app.ui.with(|u| u.group_by_date);
        app.entries.with(|l| {
            let mut out: Vec<(String, Option<EntrySummary>, String)> =
                Vec::with_capacity(l.len() + 8);
            let mut last_day = None;
            for e in l {
                if group {
                    let (day, label) = day_label(e.published_at.unwrap_or(e.inserted_at));
                    if last_day != Some(day) {
                        out.push((format!("h-{day}"), None, label));
                        last_day = Some(day);
                    }
                }
                let key = format!(
                    "{}-{}-{}-{}",
                    e.id,
                    e.read_at.is_some(),
                    e.starred_at.is_some(),
                    e.read_later_at.is_some()
                );
                out.push((key, Some(e.clone()), String::new()));
            }
            out
        })
    };
    view! {
        <div class="social-flow">
            <For each=rows key=|(k, _, _)| k.clone() children=move |(_, e, label)| match e {
                Some(e) => view! { <SocialCard entry=e /> }.into_any(),
                None => view! { <h2 class="date-header flow-header">{label}</h2> }.into_any(),
            } />
        </div>
    }
}

#[component]
fn EntryRow(top: f64, entry: EntrySummary) -> impl IntoView {
    let app = app();
    let id = entry.id;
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
    // Reactive: search results can reuse a row that was rendered before the
    // snippets arrived (same entry, same position).
    let snippet = move || app.snippets.with(|s| s.get(&id).map(|s| safe_snippet(s)));
    let read = entry.read_at.is_some();
    let starred = entry.starred_at.is_some();
    let later = entry.read_later_at.is_some();
    let title = entry
        .title
        .clone()
        .unwrap_or_else(|| entry.description.clone().unwrap_or_else(|| t("Untitled")));
    let excerpt = if entry.title.is_some() {
        entry.description.clone().unwrap_or_default()
    } else {
        String::new()
    };

    // Hover-to-read: only if the pointer stays on the row long enough.
    let hover_token = StoredValue::new(0u32);
    let on_enter = move |_| {
        if read || !app.ui.with_untracked(|u| u.mark_read_on_hover) || !crate::util::has_hover() {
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
            on:contextmenu=move |ev| open_menu(app, id, &ev)
            on:click=move |ev| {
                // Don't let the list's own click handler pull focus back.
                ev.stop_propagation();
                app.activate_entry(id);
            }>
            <span class="unread-mark" aria-label=if read { String::new() } else { t("Unread") }></span>
            <div class="entry-text">
                <div class="entry-meta">
                    <span class="feed-name">{feed_name(app, entry.feed_id)}</span>
                    <span class="sep">"·"</span>
                    <time title=full_date(ts)>{relative_time(ts)}</time>
                    {starred.then(|| view! { <span class="flag star" title=t("Starred")><Icon i=I::StarFilled size=12 /></span> })}
                    {later.then(|| view! { <span class="flag later" title=t("Read later")><Icon i=I::BookmarkFilled size=12 /></span> })}
                </div>
                {move || {
                    let tr = app.ai.list.with(|m| m.get(&id).cloned());
                    let both = app.ai.bilingual();
                    let tr_title = tr.as_ref().and_then(|t| t.title.clone());
                    let shown = match (&tr_title, both) {
                        (Some(t), false) => t.clone(),
                        _ => title.clone(),
                    };
                    view! {
                        <h2 class="entry-title"><crate::spotlight::Spot text=shown />
                            {tr_title.filter(|_| both).map(|t| view! { <span class="title-tr">{t}</span> })}</h2>
                    }
                }}
                {move || match snippet() {
                    Some(s) => view! { <p class="entry-excerpt" inner_html=s></p> }.into_any(),
                    None => {
                        let tr = app.ai.list.with(|m| m.get(&id).and_then(|t| t.description.clone()));
                        let text = match tr { Some(t) if !app.ai.bilingual() || excerpt.is_empty() => t, _ => excerpt.clone() };
                        view! { <p class="entry-excerpt"><crate::spotlight::Spot text=text /></p> }.into_any()
                    }
                }}
            </div>
            {thumb.map(|src| view! { <img class="thumb" src=src alt="" loading="lazy" decoding="async"
                on:error=|ev| {
                    if let Some(t) = ev.target().and_then(|t| t.dyn_into::<web_sys::HtmlElement>().ok()) {
                        let _ = t.style().set_property("display", "none");
                    }
                } /> })}
            <RowActions id=id read=read starred=starred later=later />
        </article>
    }
}

#[component]
fn EmptyList() -> impl IntoView {
    let app = app();
    // A search that found nothing in a list can be widened to everything.
    let widen = move || {
        app.search
            .get()
            .filter(|_| app.source.get() != Source::Everything)
    };
    let message = move || match app.source.get() {
        Source::Everything if app.search.with(Option::is_some) => t("No matches."),
        _ if app.search.with(Option::is_some) => {
            tf!("No matches in {list}.", list = source_title(app))
        }
        Source::Starred => t("Nothing starred yet. Press S on an entry to keep it here."),
        Source::ReadLater => t("Nothing saved for later. Press B on an entry to queue it."),
        Source::History => t("Entries you read show up here."),
        _ if app.unread_only.get() => t("All caught up."),
        _ if app
            .tree
            .with(|t| t.feeds.is_empty() && t.folders.is_empty()) =>
        {
            t("Press ⌘K to add your first feed, or import an OPML file.")
        }
        _ => t("No entries here yet."),
    };
    view! {
        <div class="empty">
            <p>{message}</p>
            {move || widen().map(|q| view! {
                <button class="button" on:click=move |_| app.show_list(Source::Everything, Some(q.clone()))>
                    {t("Search everything")}
                </button>
            })}
        </div>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(id: i64, w: Option<u32>, h: Option<u32>) -> EntrySummary {
        EntrySummary {
            id,
            feed_id: None,
            inbox_id: None,
            url: None,
            title: None,
            author: None,
            author_avatar: None,
            description: None,
            published_at: None,
            inserted_at: 0,
            media: vec![Media {
                kind: MediaKind::Image,
                url: format!("https://img.test/{id}.jpg"),
                mime: None,
                width: w,
                height: h,
                preview_url: None,
                duration_secs: None,
                blurhash: None,
            }],
            attachments: vec![],
            content: None,
            read_at: None,
            starred_at: None,
            read_later_at: None,
            play_position: None,
            play_completed_at: None,
        }
    }

    #[test]
    fn grid_wraps_into_columns() {
        let es: Vec<_> = (0..5).map(|i| entry(i, None, None)).collect();
        let mode = Mode::Grid {
            min_w: 180.0,
            ratio: 1.0,
            caption: 0.0,
            video: false,
        };
        // 600px wide → 3 columns.
        let l = compute_layout(mode, &es, 600.0, false);
        assert_eq!(l.rects.len(), 5);
        assert_eq!(l.rects[0].y, l.rects[2].y);
        assert!(l.rects[3].y > l.rects[0].y);
        assert_eq!(l.rects[3].x, l.rects[0].x);
        assert!(l.rects[2].x + l.rects[2].w <= 600.0 - PAD + 0.01);
    }

    #[test]
    fn masonry_fills_the_shortest_column() {
        // Two columns: a tall image, then two short ones that stack beside it.
        let es = vec![
            entry(1, Some(100), Some(200)),
            entry(2, Some(200), Some(100)),
            entry(3, Some(200), Some(100)),
        ];
        let mode = Mode::Masonry {
            min_w: 220.0,
            caption: 0.0,
        };
        let l = compute_layout(mode, &es, 500.0, false);
        assert_ne!(l.rects[0].x, l.rects[1].x);
        assert_eq!(l.rects[1].x, l.rects[2].x);
        assert!(l.rects[2].y > l.rects[1].y);
        assert!((l.height - (l.rects[0].y + l.rects[0].h + PAD)).abs() < 1.0);
    }
}
