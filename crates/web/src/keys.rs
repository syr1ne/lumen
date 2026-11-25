//! Global keyboard shortcuts (vim-style, single keys plus `g` chords).
//!
//! The table below is also what the `?` cheat sheet shows. Rebinding (M7)
//! will map these action names to user-chosen keys.

use leptos::prelude::*;
use lumen_types::ViewType;

use crate::{
    components::overlays::is_typing,
    state::{App, Modal, Pane, Source, TreeKey, TreeRow, visible_rows},
};

pub const SHORTCUTS: &[(&str, &[(&str, &str)])] = &[
    (
        "Navigate",
        &[
            ("j", "Next entry"),
            ("k", "Previous entry"),
            ("Shift+J", "Next feed or folder"),
            ("Shift+K", "Previous feed or folder"),
            ("g g", "First entry"),
            ("Shift+G", "Last loaded entry"),
            ("h", "Focus list / sidebar"),
            ("l", "Open entry"),
            ("← →", "Collapse / expand folder (sidebar)"),
            ("1 2 3 4 5 6", "Switch view"),
        ],
    ),
    (
        "Entry",
        &[
            ("s", "Star"),
            ("m", "Toggle read"),
            ("b", "Read later"),
            ("v", "Open original"),
            ("c", "Copy link"),
        ],
    ),
    (
        "Lists",
        &[
            ("Shift+A", "Mark all as read"),
            ("r", "Refresh"),
            ("u", "Toggle unread only"),
            ("g s", "Go to Starred"),
            ("g l", "Go to Read later"),
            ("g h", "Go to History"),
            ("g a", "Go to All"),
            ("Shift+C", "Collapse all folders"),
        ],
    ),
    (
        "App",
        &[
            ("⌘K", "Command palette"),
            ("⌘N", "Add feed"),
            ("/", "Search"),
            ("?", "This sheet"),
            ("Esc", "Close / back"),
        ],
    ),
];

pub fn install(app: App) {
    let pending_g = StoredValue::new(false);
    let handle = window_event_listener(leptos::ev::keydown, move |ev| {
        let key = ev.key();
        let meta = ev.meta_key() || ev.ctrl_key();

        // Palette and add-feed work everywhere, even inside inputs.
        if meta && key.eq_ignore_ascii_case("k") {
            ev.prevent_default();
            app.modal.update(|m| {
                *m = if *m == Modal::Palette {
                    Modal::None
                } else {
                    Modal::Palette
                }
            });
            return;
        }
        if meta && key.eq_ignore_ascii_case("n") {
            ev.prevent_default();
            app.modal.set(Modal::AddFeed);
            return;
        }
        if key == "Escape" {
            if app.menu.get_untracked().is_some() {
                app.menu.set(None);
            } else if app.modal.get_untracked() != Modal::None {
                app.modal.set(Modal::None);
            } else if app.focus.get_untracked() == Pane::Reader {
                app.focus.set(Pane::List);
            }
            return;
        }
        if meta
            || ev.alt_key()
            || is_typing(&ev)
            || app.modal.get_untracked() != Modal::None
            || app.renaming.get_untracked().is_some()
        {
            return;
        }

        // `g` chords.
        if pending_g.get_value() {
            pending_g.set_value(false);
            match key.as_str() {
                "g" => app.select_index(0),
                "s" => app.select_source(Source::Starred),
                "l" => app.select_source(Source::ReadLater),
                "h" => app.select_source(Source::History),
                "a" => app.select_source(Source::All),
                _ => {}
            }
            ev.prevent_default();
            return;
        }

        let selected = app.selected.get_untracked();
        let handled = match key.as_str() {
            "g" => {
                pending_g.set_value(true);
                set_timeout(
                    move || pending_g.set_value(false),
                    std::time::Duration::from_millis(900),
                );
                true
            }
            "j" | "ArrowDown" if app.focus.get_untracked() != Pane::Sidebar => {
                app.step_entry(1);
                true
            }
            "k" | "ArrowUp" if app.focus.get_untracked() != Pane::Sidebar => {
                app.step_entry(-1);
                true
            }
            "j" | "ArrowDown" => {
                step_tree(app, 1, false);
                true
            }
            "k" | "ArrowUp" => {
                step_tree(app, -1, false);
                true
            }
            "J" => {
                step_tree(app, 1, true);
                true
            }
            "K" => {
                step_tree(app, -1, true);
                true
            }
            "G" => {
                let n = app.entries.with_untracked(|l| l.len());
                if n > 0 {
                    app.select_index(n - 1);
                }
                true
            }
            "ArrowLeft" if app.focus.get_untracked() == Pane::Sidebar => {
                expand_cursor(app, false);
                true
            }
            "ArrowRight" if app.focus.get_untracked() == Pane::Sidebar => {
                expand_cursor(app, true);
                true
            }
            "h" => {
                app.focus.set(if app.focus.get_untracked() == Pane::Reader {
                    Pane::List
                } else {
                    Pane::Sidebar
                });
                true
            }
            "l" | "Enter" if app.focus.get_untracked() == Pane::Sidebar => {
                if let Some(k) = app.tree_cursor.get_untracked() {
                    app.select_source(match k {
                        TreeKey::Folder(id) => Source::Folder(id),
                        TreeKey::Feed(id) => Source::Feed(id),
                    });
                }
                app.focus.set(Pane::List);
                true
            }
            "l" | "Enter" => {
                match selected {
                    Some(id) => app.open_entry(id),
                    None => app.step_entry(1),
                }
                app.focus.set(Pane::Reader);
                true
            }
            "s" => selected.map(|id| app.toggle_star(id)).is_some(),
            "m" => selected.map(|id| app.toggle_read(id)).is_some(),
            "b" => selected.map(|id| app.toggle_read_later(id)).is_some(),
            "v" => {
                if let Some(u) = selected.and_then(|id| entry_url(app, id)) {
                    crate::util::open_in_new_tab(&u);
                }
                true
            }
            "c" => {
                if let Some(u) = selected.and_then(|id| entry_url(app, id)) {
                    crate::util::copy_to_clipboard(&u);
                    app.toast("Link copied");
                }
                true
            }
            "A" => {
                app.mark_all_read();
                true
            }
            "C" => {
                app.set_all_collapsed(true);
                true
            }
            "r" => {
                app.refresh_current();
                true
            }
            "u" => {
                app.unread_only.update(|u| *u = !*u);
                app.reload_entries();
                true
            }
            "/" => {
                if let Some(el) = document().get_element_by_id("search") {
                    use wasm_bindgen::JsCast;
                    if let Ok(i) = el.dyn_into::<web_sys::HtmlInputElement>() {
                        let _ = i.focus();
                        i.select();
                    }
                }
                true
            }
            "?" => {
                app.modal.set(Modal::Help);
                true
            }
            "1" | "2" | "3" | "4" | "5" | "6" => {
                let i: usize = key.parse::<usize>().unwrap_or(1) - 1;
                app.set_view(ViewType::ALL[i]);
                true
            }
            _ => false,
        };
        if handled {
            ev.prevent_default();
        }
    });
    // The listener lives as long as the app.
    std::mem::forget(handle);
}

fn entry_url(app: App, id: i64) -> Option<String> {
    app.entries
        .with_untracked(|l| l.iter().find(|e| e.id == id).and_then(|e| e.url.clone()))
        .or_else(|| {
            app.cache
                .with_untracked(|c| c.get(&id).and_then(|e| e.url.clone()))
        })
}

/// Move the tree cursor; with `open`, also select that feed/folder (J/K).
fn step_tree(app: App, delta: i64, open: bool) {
    let rows = app
        .tree
        .with_untracked(|t| visible_rows(t, app.view.get_untracked()));
    if rows.is_empty() {
        return;
    }
    let current = app
        .tree_cursor
        .get_untracked()
        .or_else(|| match app.source.get_untracked() {
            Source::Feed(id) => Some(TreeKey::Feed(id)),
            Source::Folder(id) => Some(TreeKey::Folder(id)),
            _ => None,
        });
    let idx = current.and_then(|c| rows.iter().position(|r| r.key() == c));
    let next = match idx {
        Some(i) => (i as i64 + delta).clamp(0, rows.len() as i64 - 1) as usize,
        None if delta > 0 => 0,
        None => rows.len() - 1,
    };
    let key = rows[next].key();
    app.tree_cursor.set(Some(key));
    if open {
        app.select_source(match key {
            TreeKey::Folder(id) => Source::Folder(id),
            TreeKey::Feed(id) => Source::Feed(id),
        });
    }
}

fn expand_cursor(app: App, expand: bool) {
    let Some(TreeKey::Folder(id)) = app.tree_cursor.get_untracked() else {
        return;
    };
    let rows = app
        .tree
        .with_untracked(|t| visible_rows(t, app.view.get_untracked()));
    if let Some(TreeRow::Folder { folder, .. }) =
        rows.iter().find(|r| r.key() == TreeKey::Folder(id))
        && folder.collapsed == expand
    {
        app.toggle_folder(id);
    }
}
