//! Global keyboard handling. Keys map to command ids from `commands.rs`;
//! some keys depend on which pane has focus (sidebar, list, reader).

use leptos::prelude::*;

use crate::{
    commands::{self, reader_down_or_next, run, step_tree},
    components::overlays::is_typing,
    state::{App, Modal, Pane, Source, TreeKey, TreeRow, visible_rows},
};

pub fn install(app: App) {
    let pending_g = StoredValue::new(false);
    let handle = window_event_listener(leptos::ev::keydown, move |ev| {
        let key = ev.key();
        let meta = ev.meta_key() || ev.ctrl_key();
        let shift = ev.shift_key();
        let modal = app.modal.get_untracked();
        // Quick look keeps list navigation working; other dialogs take the keys.
        let peek = modal == Modal::Peek;
        let modal_open = modal != Modal::None && !peek;
        let typing = is_typing(&ev);

        // The lightbox sits above everything and owns the keyboard.
        if app.lightbox.with_untracked(|l| l.is_some()) {
            match key.as_str() {
                "Escape" => app.lightbox.set(None),
                "ArrowLeft" | "k" | "h" => app.step_lightbox(-1),
                "ArrowRight" | "j" | "l" | " " => app.step_lightbox(1),
                "+" | "=" => crate::components::media::zoom_lightbox(app, 1),
                "-" | "_" => crate::components::media::zoom_lightbox(app, -1),
                "0" => crate::components::media::zoom_lightbox(app, 0),
                _ => return,
            }
            ev.prevent_default();
            return;
        }
        if app.player.expanded.get_untracked() && key == "Escape" {
            app.player.expanded.set(false);
            return;
        }

        // Work everywhere, even in text fields.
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
        if meta && !shift && key.eq_ignore_ascii_case("n") {
            ev.prevent_default();
            app.modal.set(Modal::AddFeed);
            return;
        }
        if meta && key == "," {
            ev.prevent_default();
            run(app, "app.settings");
            return;
        }
        if key == "Escape" {
            if app.menu.get_untracked().is_some() || app.entry_menu.get_untracked().is_some() {
                app.menu.set(None);
                app.entry_menu.set(None);
            } else if modal == Modal::Rules {
                // The rules editor asks before discarding unsaved changes.
            } else if modal_open || peek {
                app.modal.set(Modal::None);
            } else if app.show_website.get_untracked().is_some() {
                app.show_website.set(None);
            } else if app.focus.get_untracked() == Pane::Reader {
                app.focus.set(Pane::List);
            }
            return;
        }
        if typing || modal_open || app.renaming.get_untracked().is_some() {
            return;
        }
        if crate::shortcuts::dispatch(app, &ev) {
            return;
        }

        // AI shortcut hotkeys (user-defined, e.g. Alt+K).
        if let Some(sc) = app.ai.settings.with_untracked(|s| {
            s.shortcuts
                .iter()
                .find(|x| x.enabled && hotkey_matches(&x.hotkey, &ev))
                .cloned()
        }) {
            ev.prevent_default();
            let entry = if sc.targets.entry {
                app.selected.get_untracked()
            } else {
                None
            };
            crate::components::chat::run_shortcut(app, &sc, entry);
            return;
        }

        // ⌘ chords.
        if meta {
            let id = match (key.to_ascii_lowercase().as_str(), shift, ev.alt_key()) {
                ("z", false, _) => Some("app.undo"),
                ("i", false, _) => Some("ai.toggle_chat"),
                ("v", true, _) => Some("entry.tts"),
                ("b", false, _) => Some("layout.sidebar"),
                ("o", false, _) => Some("sub.open_site"),
                ("backspace", _, _) => Some("sub.unsubscribe"),
                ("c", true, _) => Some("entry.copy_link"),
                ("b", true, _) => Some("entry.copy_title"),
                ("s", _, true) | ("ß", _, true) => Some("entry.share"),
                _ => None,
            };
            if let Some(id) = id {
                ev.prevent_default();
                run(app, id);
            }
            return;
        }
        if ev.alt_key() {
            return;
        }

        // Tab cycles views only when nothing has keyboard focus, so normal
        // focus navigation keeps working.
        if key == "Tab" {
            let body_focused = document()
                .active_element()
                .is_none_or(|el| el.tag_name().eq_ignore_ascii_case("body"));
            if body_focused {
                ev.prevent_default();
                run(app, if shift { "view.prev" } else { "view.next" });
            }
            return;
        }

        // `g` sequences.
        if pending_g.get_value() {
            pending_g.set_value(false);
            let id = match key.as_str() {
                "g" => Some("entry.first"),
                "a" => Some("go.all"),
                "e" => Some("go.everything"),
                "s" => Some("go.starred"),
                "l" => Some("go.later"),
                "h" => Some("go.history"),
                "f" => Some("focus.sidebar"),
                "t" => Some("focus.timeline"),
                "r" => Some("focus.reader"),
                _ => None,
            };
            if let Some(id) = id {
                run(app, id);
            }
            ev.prevent_default();
            return;
        }

        let pane = app.focus.get_untracked();
        let has_track = app.player.track.with_untracked(|t| t.is_some());
        if shift && has_track && (key == "ArrowLeft" || key == "ArrowRight") {
            ev.prevent_default();
            run(
                app,
                if key == "ArrowLeft" {
                    "player.back"
                } else {
                    "player.forward"
                },
            );
            return;
        }
        let id: Option<&str> = match (pane, key.as_str()) {
            (_, "g") => {
                pending_g.set_value(true);
                set_timeout(
                    move || pending_g.set_value(false),
                    std::time::Duration::from_millis(900),
                );
                ev.prevent_default();
                return;
            }
            // Reader-focused navigation.
            (Pane::Reader, "j") | (Pane::Reader, " ") => {
                ev.prevent_default();
                reader_down_or_next(app);
                return;
            }
            (Pane::Reader, "k") => Some("reader.up"),
            // Space: play / pause; in quick look without a player, scroll.
            (_, " ") if has_track => Some("player.toggle"),
            (_, " ") if peek => {
                ev.prevent_default();
                reader_down_or_next(app);
                return;
            }
            (_, "ArrowRight") if peek => Some("reader.next"),
            (_, "ArrowLeft") if peek => Some("reader.prev"),
            (Pane::Reader, "ArrowRight") => Some("reader.next"),
            (Pane::Reader, "ArrowLeft") => Some("reader.prev"),
            // Sidebar-focused navigation.
            (Pane::Sidebar, "j") | (Pane::Sidebar, "ArrowDown") => {
                step_tree(app, 1, false);
                None
            }
            (Pane::Sidebar, "k") | (Pane::Sidebar, "ArrowUp") => {
                step_tree(app, -1, false);
                None
            }
            (Pane::Sidebar, "ArrowLeft") => {
                expand_cursor(app, false);
                None
            }
            (Pane::Sidebar, "ArrowRight") => {
                expand_cursor(app, true);
                None
            }
            (Pane::Sidebar, "l") | (Pane::Sidebar, "Enter") => {
                if let Some(k) = app.tree_cursor.get_untracked() {
                    app.select_source(match k {
                        TreeKey::Folder(id) => Source::Folder(id),
                        TreeKey::Feed(id) => Source::Feed(id),
                    });
                }
                app.focus.set(Pane::List);
                None
            }
            // List.
            (_, "j") | (_, "ArrowDown") => Some("entry.next"),
            (_, "k") | (_, "ArrowUp") => Some("entry.prev"),
            (_, "l") | (_, "Enter") => Some("entry.open"),
            (_, "h") => {
                app.focus.set(if pane == Pane::Reader {
                    Pane::List
                } else {
                    Pane::Sidebar
                });
                None
            }
            (_, "J") => Some("sub.next"),
            (_, "K") => Some("sub.prev"),
            (_, "G") => Some("entry.last"),
            (_, "A") => Some("timeline.mark_all"),
            (_, "C") => Some("sub.collapse_all"),
            (_, "s") => Some("entry.star"),
            (_, "m") => Some("entry.read"),
            (_, "b") => Some("entry.later"),
            (_, "v") => Some("entry.browser"),
            (_, "c") => Some("entry.copy_link"),
            (_, "f") => Some("entry.full_text"),
            (_, "w") => Some("entry.website"),
            (_, "T") => Some("entry.translate"),
            (_, "r") => Some("timeline.refresh"),
            (_, "u") => Some("timeline.unread"),
            (_, "e") => Some("sub.edit"),
            (_, "o") => Some("sub.open_feed"),
            (_, "z") => Some("sub.toggle_folder"),
            (_, "/") => Some("timeline.search"),
            (_, "?") => Some("app.help"),
            (_, "i") => Some("entry.gallery"),
            (_, "S") => Some("entry.save_to"),
            (_, "p") => Some("entry.peek"),
            (_, k @ ("1" | "2" | "3" | "4" | "5" | "6")) => {
                // Numbers follow the (customisable) tab order.
                let i: usize = k.parse::<usize>().unwrap_or(1) - 1;
                if let Some(v) = app.ui.with_untracked(|u| u.visible_views()).get(i) {
                    app.set_view(*v);
                }
                None
            }
            _ => {
                return;
            }
        };
        ev.prevent_default();
        if let Some(id) = id {
            commands::run(app, id);
        }
    });
    // The listener lives as long as the app.
    std::mem::forget(handle);
}

fn expand_cursor(app: App, expand: bool) {
    let Some(TreeKey::Folder(id)) = app.tree_cursor.get_untracked() else {
        return;
    };
    let opts = app.row_opts_untracked();
    let rows = app
        .tree
        .with_untracked(|t| visible_rows(t, app.view.get_untracked(), &opts));
    if let Some(TreeRow::Folder { folder, .. }) =
        rows.iter().find(|r| r.key() == Some(TreeKey::Folder(id)))
        && folder.collapsed == expand
    {
        app.toggle_folder(id);
    }
}

/// Whether a key event matches a hotkey like `Alt+K`, `Ctrl+Shift+S` or `⌘J`.
pub fn hotkey_matches(spec: &str, ev: &web_sys::KeyboardEvent) -> bool {
    let spec = spec.trim();
    if spec.is_empty() {
        return false;
    }
    let parts: Vec<String> = spec
        .split('+')
        .map(|p| p.trim().to_lowercase())
        .filter(|p| !p.is_empty())
        .collect();
    let Some((key, mods)) = parts.split_last() else {
        return false;
    };
    let has = |names: &[&str]| mods.iter().any(|m| names.contains(&m.as_str()));
    let (alt, ctrl, shift, meta) = (
        has(&["alt", "option", "opt", "⌥"]),
        has(&["ctrl", "control", "⌃"]),
        has(&["shift", "⇧"]),
        has(&["cmd", "meta", "⌘", "command", "super"]),
    );
    if alt != ev.alt_key()
        || ctrl != ev.ctrl_key()
        || shift != ev.shift_key()
        || meta != ev.meta_key()
    {
        return false;
    }
    // With Alt, macOS changes `key` (Alt+K = "˚"), so compare the physical key too.
    let code = ev.code().to_lowercase();
    let code_key = code
        .strip_prefix("key")
        .or_else(|| code.strip_prefix("digit"))
        .unwrap_or(&code);
    ev.key().to_lowercase() == *key || code_key == key
}
