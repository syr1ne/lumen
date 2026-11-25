//! The command registry: every action the app can perform, with its title,
//! category and default shortcut. The palette, keyboard handling and the
//! shortcut sheet are all driven from this one table (rebinding in M7 maps
//! user keys onto these ids).

use leptos::prelude::*;
use lumen_types::{SortOrder, ViewType};

use crate::{
    state::{App, Modal, Pane, SettingsTab, Source, Theme, TreeKey, visible_rows},
    util::{copy_to_clipboard, open_in_new_tab},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Category {
    Navigate,
    Entry,
    Timeline,
    Subscriptions,
    Layout,
    App,
}

impl Category {
    pub const ALL: [Category; 6] = [
        Category::Navigate,
        Category::Entry,
        Category::Timeline,
        Category::Subscriptions,
        Category::Layout,
        Category::App,
    ];
    pub fn label(self) -> &'static str {
        match self {
            Category::Navigate => "Navigate",
            Category::Entry => "Entry",
            Category::Timeline => "Timeline",
            Category::Subscriptions => "Subscriptions",
            Category::Layout => "Layout",
            Category::App => "App",
        }
    }
}

pub struct Command {
    pub id: &'static str,
    pub title: &'static str,
    pub category: Category,
    /// Default keys for display, space-separated alternatives ("j ↓").
    /// A chord is written with `+` (Shift+A) and a sequence with `·` (g·s).
    pub keys: &'static str,
    /// Shown in the ⌘K palette.
    pub palette: bool,
    pub run: fn(App),
}

macro_rules! cmd {
    ($id:literal, $title:literal, $cat:ident, $keys:literal, $pal:literal, $run:expr) => {
        Command {
            id: $id,
            title: $title,
            category: Category::$cat,
            keys: $keys,
            palette: $pal,
            run: $run,
        }
    };
}

pub static COMMANDS: &[Command] = &[
    // Navigate
    cmd!("entry.next", "Next entry", Navigate, "j ↓", false, |a| a
        .step_entry(1)),
    cmd!(
        "entry.prev",
        "Previous entry",
        Navigate,
        "k ↑",
        false,
        |a| a.step_entry(-1)
    ),
    cmd!("entry.first", "First entry", Navigate, "g·g", true, |a| a
        .select_index(0)),
    cmd!(
        "entry.last",
        "Last loaded entry",
        Navigate,
        "Shift+G",
        true,
        |a| {
            let n = a.entries.with_untracked(|l| l.len());
            if n > 0 {
                a.select_index(n - 1)
            }
        }
    ),
    cmd!(
        "entry.open",
        "Open entry",
        Navigate,
        "l Enter",
        false,
        open_entry
    ),
    cmd!(
        "reader.next",
        "Next entry (in reader)",
        Navigate,
        "→",
        false,
        |a| a.step_entry(1)
    ),
    cmd!(
        "reader.prev",
        "Previous entry (in reader)",
        Navigate,
        "←",
        false,
        |a| a.step_entry(-1)
    ),
    cmd!(
        "reader.down",
        "Scroll article down",
        Navigate,
        "j Space",
        false,
        |a| scroll_reader(a, 0.8)
    ),
    cmd!(
        "reader.up",
        "Scroll article up",
        Navigate,
        "k",
        false,
        |a| scroll_reader(a, -0.8)
    ),
    cmd!(
        "sub.next",
        "Next subscription",
        Navigate,
        "Shift+J",
        false,
        |a| step_tree(a, 1, true)
    ),
    cmd!(
        "sub.prev",
        "Previous subscription",
        Navigate,
        "Shift+K",
        false,
        |a| step_tree(a, -1, true)
    ),
    cmd!("view.next", "Next view", Navigate, "Tab", true, |a| {
        cycle_view(a, 1)
    }),
    cmd!(
        "view.prev",
        "Previous view",
        Navigate,
        "Shift+Tab",
        true,
        |a| cycle_view(a, -1)
    ),
    cmd!("go.all", "Go to All", Navigate, "g·a", true, |a| a
        .select_source(Source::All)),
    cmd!(
        "go.everything",
        "Go to Everything (all views)",
        Navigate,
        "g·e",
        true,
        |a| a.select_source(Source::Everything)
    ),
    cmd!("go.starred", "Go to Starred", Navigate, "g·s", true, |a| a
        .select_source(Source::Starred)),
    cmd!(
        "go.later",
        "Go to Read later",
        Navigate,
        "g·l",
        true,
        |a| a.select_source(Source::ReadLater)
    ),
    cmd!("go.history", "Go to History", Navigate, "g·h", true, |a| a
        .select_source(Source::History)),
    // Entry
    cmd!("entry.star", "Star / unstar", Entry, "s", true, |a| {
        with_selected(a, |a, id| a.toggle_star(id))
    }),
    cmd!("entry.read", "Toggle read", Entry, "m", true, |a| {
        with_selected(a, |a, id| a.toggle_read(id))
    }),
    cmd!("entry.later", "Read later", Entry, "b", true, |a| {
        with_selected(a, |a, id| a.toggle_read_later(id))
    }),
    cmd!(
        "entry.browser",
        "Open original in browser",
        Entry,
        "v",
        true,
        |a| {
            if let Some(u) = selected_url(a) {
                open_in_new_tab(&u)
            }
        }
    ),
    cmd!(
        "entry.copy_link",
        "Copy link",
        Entry,
        "c Shift+⌘C",
        true,
        |a| {
            if let Some(u) = selected_url(a) {
                copy_to_clipboard(&u);
                a.toast("Link copied");
            }
        }
    ),
    cmd!(
        "entry.copy_title",
        "Copy title",
        Entry,
        "Shift+⌘B",
        true,
        |a| {
            if let Some(t) = selected_title(a) {
                copy_to_clipboard(&t);
                a.toast("Title copied");
            }
        }
    ),
    cmd!(
        "entry.full_text",
        "Full text (readability)",
        Entry,
        "f",
        true,
        |a| with_selected(a, toggle_full_text)
    ),
    cmd!(
        "entry.website",
        "View website in the reader",
        Entry,
        "w",
        true,
        |a| {
            with_selected(a, |a, id| {
                a.show_website
                    .update(|w| *w = if *w == Some(id) { None } else { Some(id) })
            })
        }
    ),
    cmd!("entry.share", "Share", Entry, "Alt+⌘S", true, share),
    cmd!(
        "entry.read_above",
        "Mark above as read",
        Entry,
        "",
        true,
        |a| with_selected(a, |a, id| a.mark_relative(id, true))
    ),
    cmd!(
        "entry.read_below",
        "Mark below as read",
        Entry,
        "",
        true,
        |a| with_selected(a, |a, id| a.mark_relative(id, false))
    ),
    // Timeline
    cmd!(
        "timeline.mark_all",
        "Mark all as read",
        Timeline,
        "Shift+A",
        true,
        |a| a.mark_all_read()
    ),
    cmd!("timeline.refresh", "Refresh", Timeline, "r", true, |a| a
        .refresh_current()),
    cmd!(
        "timeline.unread",
        "Toggle unread only",
        Timeline,
        "u",
        true,
        |a| a.set_unread_only(!a.unread_only.get_untracked())
    ),
    cmd!(
        "timeline.sort",
        "Toggle sort: newest / oldest first",
        Timeline,
        "",
        true,
        |a| {
            let next = if a.effective_sort() == SortOrder::Newest {
                SortOrder::Oldest
            } else {
                SortOrder::Newest
            };
            a.update_ui(|u| u.sort = next);
            a.reload_entries();
        }
    ),
    cmd!(
        "timeline.group_date",
        "Toggle group by date",
        Timeline,
        "",
        true,
        |a| a.update_ui(|u| u.group_by_date = !u.group_by_date)
    ),
    cmd!(
        "timeline.search",
        "Search entries",
        Timeline,
        "/",
        false,
        focus_search
    ),
    // Subscriptions
    cmd!(
        "sub.edit",
        "Edit feed or folder…",
        Subscriptions,
        "e",
        true,
        |a| match a.current_subscription() {
            Some(TreeKey::Feed(id)) => a.modal.set(Modal::EditFeed(id)),
            Some(TreeKey::Folder(id)) => a.modal.set(Modal::EditFolder(id)),
            None => a.toast("Select a feed or folder first"),
        }
    ),
    cmd!(
        "sub.move",
        "Move to folder…",
        Subscriptions,
        "",
        true,
        |a| {
            let sel = a.tree_selection.get_untracked();
            let items: Vec<TreeKey> = if sel.is_empty() {
                a.current_subscription().into_iter().collect()
            } else {
                sel.into_iter().collect()
            };
            if items.is_empty() {
                a.toast("Select a feed or folder first")
            } else {
                a.ask_move(items)
            }
        }
    ),
    cmd!(
        "sub.unsubscribe",
        "Unsubscribe / delete folder",
        Subscriptions,
        "⌘⌫",
        true,
        |a| match a.current_subscription() {
            Some(TreeKey::Feed(id)) => a.unsubscribe(id),
            Some(TreeKey::Folder(id)) =>
                a.delete_folder(id, lumen_types::DeleteMode::MoveChildrenUp),
            None => a.toast("Select a feed or folder first"),
        }
    ),
    cmd!(
        "sub.open_feed",
        "Open feed URL in browser",
        Subscriptions,
        "o",
        true,
        |a| {
            if let Some(TreeKey::Feed(id)) = a.current_subscription()
                && let Some(f) = a.feed(id)
            {
                open_in_new_tab(&f.url)
            }
        }
    ),
    cmd!(
        "sub.open_site",
        "Open website in browser",
        Subscriptions,
        "⌘O",
        true,
        |a| {
            if let Some(TreeKey::Feed(id)) = a.current_subscription()
                && let Some(u) = a.feed(id).and_then(|f| f.site_url)
            {
                open_in_new_tab(&u)
            }
        }
    ),
    cmd!(
        "sub.refetch",
        "Re-fetch feed (ignore cache)",
        Subscriptions,
        "",
        true,
        |a| {
            if let Some(TreeKey::Feed(id)) = a.current_subscription() {
                a.refetch(id)
            }
        }
    ),
    cmd!(
        "sub.toggle_folder",
        "Collapse / expand folder",
        Subscriptions,
        "z",
        true,
        |a| {
            if let Some(TreeKey::Folder(id)) = a.current_subscription() {
                a.toggle_folder(id)
            }
        }
    ),
    cmd!(
        "sub.collapse_all",
        "Collapse all folders",
        Subscriptions,
        "Shift+C",
        true,
        |a| a.set_all_collapsed(true)
    ),
    cmd!(
        "sub.expand_all",
        "Expand all folders",
        Subscriptions,
        "",
        true,
        |a| a.set_all_collapsed(false)
    ),
    // Layout
    cmd!(
        "layout.sidebar",
        "Show / hide subscriptions",
        Layout,
        "⌘B",
        true,
        |a| { a.update_ui(|u| u.sidebar_collapsed = !u.sidebar_collapsed) }
    ),
    cmd!(
        "focus.sidebar",
        "Focus subscriptions",
        Layout,
        "g·f h",
        true,
        |a| a.focus.set(Pane::Sidebar)
    ),
    cmd!(
        "focus.timeline",
        "Focus timeline",
        Layout,
        "g·t",
        true,
        |a| a.focus.set(Pane::List)
    ),
    cmd!("focus.reader", "Focus reader", Layout, "g·r", true, |a| a
        .focus
        .set(Pane::Reader)),
    cmd!("theme.light", "Theme: light", Layout, "", true, |a| a
        .theme
        .set(Theme::Light)),
    cmd!("theme.dark", "Theme: dark", Layout, "", true, |a| a
        .theme
        .set(Theme::Dark)),
    cmd!(
        "theme.system",
        "Theme: match system",
        Layout,
        "",
        true,
        |a| a.theme.set(Theme::System)
    ),
    // App
    cmd!("app.palette", "Command palette", App, "⌘K", false, |a| a
        .modal
        .set(Modal::Palette)),
    cmd!("app.add", "Add feed…", App, "⌘N", true, |a| a
        .modal
        .set(Modal::AddFeed)),
    cmd!("app.undo", "Undo", App, "⌘Z", true, |a| a.undo_last()),
    cmd!("app.settings", "Settings…", App, "⌘,", true, |a| a
        .modal
        .set(Modal::Settings(SettingsTab::General))),
    cmd!("app.data", "Import or export OPML…", App, "", true, |a| a
        .modal
        .set(Modal::Data)),
    cmd!("app.refresh_all", "Refresh all feeds", App, "", true, |a| a
        .refresh(None, None)),
    cmd!("app.help", "Keyboard shortcuts", App, "?", true, |a| a
        .modal
        .set(Modal::Help)),
];

pub fn get(id: &str) -> Option<&'static Command> {
    COMMANDS.iter().find(|c| c.id == id)
}

pub fn run(app: App, id: &str) {
    if let Some(c) = get(id) {
        (c.run)(app);
    }
}

// ── Implementations used by several commands ────────────────────────────────

fn with_selected(a: App, f: fn(App, i64)) {
    match a.selected.get_untracked() {
        Some(id) => f(a, id),
        None => a.toast("Select an entry first"),
    }
}

fn selected_url(a: App) -> Option<String> {
    let id = a.selected.get_untracked()?;
    a.entries
        .with_untracked(|l| l.iter().find(|e| e.id == id).and_then(|e| e.url.clone()))
        .or_else(|| {
            a.cache
                .with_untracked(|c| c.get(&id).and_then(|e| e.url.clone()))
        })
}

fn selected_title(a: App) -> Option<String> {
    let id = a.selected.get_untracked()?;
    a.entries
        .with_untracked(|l| l.iter().find(|e| e.id == id).and_then(|e| e.title.clone()))
        .or_else(|| {
            a.cache
                .with_untracked(|c| c.get(&id).and_then(|e| e.title.clone()))
        })
}

fn open_entry(a: App) {
    match a.selected.get_untracked() {
        Some(id) => a.open_entry(id),
        None => a.step_entry(1),
    }
    a.focus.set(Pane::Reader);
}

pub fn toggle_full_text(a: App, id: i64) {
    if a.show_full_text.with_untracked(|s| s.contains(&id)) {
        a.show_full_text.update(|s| {
            s.remove(&id);
        });
        return;
    }
    let has = a
        .cache
        .with_untracked(|c| c.get(&id).is_some_and(|e| e.content_readable.is_some()));
    if has {
        a.show_full_text.update(|s| {
            s.insert(id);
        });
        return;
    }
    a.toast("Fetching full text…");
    leptos::task::spawn_local(async move {
        match crate::api::full_text(id).await {
            Ok(e) => {
                a.cache.update(|c| {
                    c.insert(id, e);
                });
                a.show_full_text.update(|s| {
                    s.insert(id);
                });
            }
            Err(e) => a.error(format!("Full text unavailable: {e}")),
        }
    });
}

fn share(a: App) {
    let (Some(url), title) = (selected_url(a), selected_title(a)) else {
        return;
    };
    let nav = window().navigator();
    let data = web_sys::ShareData::new();
    data.set_url(&url);
    if let Some(t) = &title {
        data.set_title(t);
    }
    if js_sys::Reflect::has(&nav, &"share".into()).unwrap_or(false) {
        let _ = nav.share_with_data(&data);
    } else {
        copy_to_clipboard(&url);
        a.toast("Link copied (sharing isn't available in this browser)");
    }
}

fn focus_search(_: App) {
    use wasm_bindgen::JsCast;
    if let Some(i) = document()
        .get_element_by_id("search")
        .and_then(|el| el.dyn_into::<web_sys::HtmlInputElement>().ok())
    {
        let _ = i.focus();
        i.select();
    }
}

fn scroll_reader(_: App, pages: f64) {
    if let Some(el) = document().query_selector(".reader-scroll").ok().flatten() {
        let h = el.client_height() as f64;
        let before = el.scroll_top();
        el.set_scroll_top(before + (h * pages) as i32);
    }
}

/// Reader `j` / space at the bottom of an article moves to the next entry.
pub fn reader_down_or_next(a: App) {
    if let Some(el) = document().query_selector(".reader-scroll").ok().flatten() {
        let at_bottom = el.scroll_top() + el.client_height() >= el.scroll_height() - 4;
        if at_bottom {
            a.step_entry(1);
            return;
        }
    }
    scroll_reader(a, 0.8);
}

fn cycle_view(a: App, delta: i64) {
    let i = ViewType::ALL
        .iter()
        .position(|v| *v == a.view.get_untracked())
        .unwrap_or(0) as i64;
    let n = ViewType::ALL.len() as i64;
    a.set_view(ViewType::ALL[((i + delta).rem_euclid(n)) as usize]);
}

/// Move the sidebar cursor; with `open`, also select that feed/folder.
pub fn step_tree(app: App, delta: i64, open: bool) {
    let opts = app.row_opts_untracked();
    let rows: Vec<TreeKey> = app
        .tree
        .with_untracked(|t| visible_rows(t, app.view.get_untracked(), &opts))
        .iter()
        .filter_map(|r| r.key())
        .collect();
    if rows.is_empty() {
        return;
    }
    let current = app.current_subscription();
    let idx = current.and_then(|c| rows.iter().position(|r| *r == c));
    let next = match idx {
        Some(i) => (i as i64 + delta).clamp(0, rows.len() as i64 - 1) as usize,
        None if delta > 0 => 0,
        None => rows.len() - 1,
    };
    let key = rows[next];
    app.tree_cursor.set(Some(key));
    if open {
        app.select_source(match key {
            TreeKey::Folder(id) => Source::Folder(id),
            TreeKey::Feed(id) => Source::Feed(id),
        });
    }
}
