//! The command registry: every action the app can perform, with its title,
//! category and default shortcut. The palette, keyboard handling and the
//! shortcut sheet are all driven from this one table (rebinding in M7 maps
//! user keys onto these ids).

use leptos::prelude::*;
use lumen_types::{LayoutSide, SortOrder, ViewType};

use crate::{
    i18n::t,
    state::{App, Modal, Pane, SettingsTab, Source, Theme, TreeKey, visible_rows},
    tf,
    util::{copy_to_clipboard, open_in_new_tab},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Category {
    Navigate,
    Entry,
    Timeline,
    Subscriptions,
    Layout,
    Media,
    App,
}

impl Category {
    pub const ALL: [Category; 7] = [
        Category::Navigate,
        Category::Entry,
        Category::Timeline,
        Category::Subscriptions,
        Category::Media,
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
            Category::Media => "Media",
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
                a.toast(t("Link copied"));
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
            if let Some(title) = selected_title(a) {
                copy_to_clipboard(&title);
                a.toast(t("Title copied"));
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
        "entry.print",
        "Print or save as PDF",
        Entry,
        "⌘P",
        true,
        |_| { crate::reader_extras::print() }
    ),
    cmd!("app.find", "Find in page", App, "", true, |a| a
        .find_open
        .set(true)),
    cmd!(
        "app.customize_toolbar",
        "Customise the reader toolbar…",
        App,
        "",
        true,
        |a| a.modal.set(Modal::Settings(SettingsTab::Appearance))
    ),
    cmd!("ai.toggle_chat", "AI chat", App, "⌘I", true, |a| {
        crate::components::chat::toggle(a)
    }),
    cmd!(
        "ai.summarize_timeline",
        "Summarize this timeline with AI",
        Timeline,
        "",
        true,
        |a| {
            crate::components::chat::ask(
            a,
            "Summarize the entries in this timeline. Group related stories, lead with what matters most, and link each point to its entry.".into(),
            Some(crate::components::chat::timeline_context(a)),
            true
        )
        }
    ),
    cmd!(
        "entry.translate",
        "Translate with AI",
        Entry,
        "Shift+T",
        true,
        |a| with_selected(a, |a, id| a.ai.toggle_translation(a, id))
    ),
    cmd!("entry.tts", "Read aloud", Entry, "⇧⌘V", true, |a| {
        with_selected(a, |a, id| a.ai.read_aloud(a, id))
    }),
    cmd!(
        "entry.summarize",
        "Summarize with AI",
        Entry,
        "",
        true,
        |a| with_selected(a, |a, id| a.ai.summarize(a, id, false, false))
    ),
    cmd!(
        "timeline.ai_rank",
        "Sort by AI relevance",
        Timeline,
        "",
        true,
        |a| crate::components::timeline::rank_by_ai(a)
    ),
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
            None => a.toast(t("Select a feed or folder first")),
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
                a.toast(t("Select a feed or folder first"))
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
            None => a.toast(t("Select a feed or folder first")),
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
        "Shift+E",
        true,
        |a| a.set_all_collapsed(false)
    ),
    // Views
    cmd!(
        "view.goto_articles",
        "Go to Articles",
        Navigate,
        "",
        true,
        |a| goto_view(a, ViewType::Articles)
    ),
    cmd!(
        "view.goto_social",
        "Go to Social",
        Navigate,
        "",
        true,
        |a| goto_view(a, ViewType::Social)
    ),
    cmd!(
        "view.goto_pictures",
        "Go to Pictures",
        Navigate,
        "",
        true,
        |a| goto_view(a, ViewType::Pictures)
    ),
    cmd!(
        "view.goto_videos",
        "Go to Videos",
        Navigate,
        "",
        true,
        |a| goto_view(a, ViewType::Videos)
    ),
    cmd!("view.goto_audio", "Go to Audio", Navigate, "", true, |a| {
        goto_view(a, ViewType::Audio)
    }),
    cmd!(
        "view.goto_notifications",
        "Go to Notifications",
        Navigate,
        "",
        true,
        |a| goto_view(a, ViewType::Notifications)
    ),
    // Media
    cmd!("entry.peek", "Quick look", Entry, "p", true, |a| {
        with_selected(a, |a, id| {
            a.open_entry(id);
            a.modal.set(if a.modal.get_untracked() == Modal::Peek {
                Modal::None
            } else {
                Modal::Peek
            });
        })
    }),
    cmd!("entry.save_to", "Save to…", Entry, "Shift+S", true, |a| {
        with_selected(a, |a, id| {
            let (vw, _) = crate::util::viewport();
            a.save_menu.set(Some((id, vw - 280.0, 60.0)));
        })
    }),
    cmd!("entry.gallery", "Image gallery", Entry, "i", true, |a| {
        match a.selected.get_untracked() {
            Some(id) if a.cache.with_untracked(|c| c.contains_key(&id)) => {
                crate::components::reader::open_gallery(a, None)
            }
            Some(id) => {
                let slides = a
                    .entries
                    .with_untracked(|l| {
                        l.iter().find(|e| e.id == id).map(|e| {
                            crate::media::image_slides(
                                &e.media,
                                e.title.clone(),
                                Some(id),
                                a.proxy_images.get_untracked(),
                            )
                        })
                    })
                    .unwrap_or_default();
                if slides.is_empty() {
                    a.toast(t("No images in this entry"))
                } else {
                    a.open_lightbox(slides, 0)
                }
            }
            None => a.toast(t("Select an entry first")),
        }
    }),
    cmd!(
        "player.toggle",
        "Play / pause audio",
        Media,
        "Space",
        true,
        player_toggle
    ),
    cmd!(
        "player.back",
        "Player: back 10 seconds",
        Media,
        "Shift+←",
        true,
        |a| a.player.skip(-10.0)
    ),
    cmd!(
        "player.forward",
        "Player: forward 30 seconds",
        Media,
        "Shift+→",
        true,
        |a| a.player.skip(30.0)
    ),
    cmd!(
        "player.mute",
        "Player: mute / unmute",
        Media,
        "",
        true,
        |a| a.player.toggle_mute()
    ),
    cmd!(
        "player.speed",
        "Player: change speed",
        Media,
        "",
        true,
        |a| {
            a.update_ui(|u| {
                let i = crate::player::RATES
                    .iter()
                    .position(|x| (x - u.player_rate).abs() < 0.01)
                    .unwrap_or(0);
                u.player_rate = crate::player::RATES[(i + 1) % crate::player::RATES.len()];
            });
            a.toast(tf!(
                "Speed {rate}×",
                rate = a.ui.with_untracked(|u| u.player_rate)
            ));
        }
    ),
    cmd!(
        "player.expand",
        "Player: full screen",
        Media,
        "",
        true,
        |a| {
            if a.player.track.with_untracked(|t| t.is_some()) {
                a.player.expanded.update(|e| *e = !*e);
            } else {
                a.toast(t("Nothing is playing"));
            }
        }
    ),
    cmd!(
        "player.open_entry",
        "Player: open the episode",
        Media,
        "",
        true,
        |a| {
            if let Some(id) = a
                .player
                .track
                .with_untracked(|t| t.as_ref().map(|t| t.entry_id))
            {
                a.player.expanded.set(false);
                a.selected.set(Some(id));
                a.ensure_cached(id);
                if a.is_wide_untracked() {
                    a.modal.set(Modal::Peek)
                } else {
                    a.focus.set(Pane::Reader)
                }
            }
        }
    ),
    cmd!("player.close", "Player: close", Media, "", true, |a| a
        .player
        .close(a)),
    cmd!(
        "timeline.masonry",
        "Pictures: switch masonry / grid",
        Timeline,
        "",
        true,
        picture_layout_toggle
    ),
    cmd!(
        "timeline.image_only",
        "Pictures: images only",
        Timeline,
        "",
        true,
        |a| a.update_ui(|u| u.pictures_image_only = !u.pictures_image_only)
    ),
    cmd!(
        "timeline.shorts",
        "Videos: show or hide YouTube Shorts",
        Timeline,
        "",
        true,
        |a| a.set_show_shorts(!a.ui.with_untracked(|u| u.show_shorts))
    ),
    // Layout
    cmd!(
        "layout.side",
        "Move the sidebar to the other side",
        Layout,
        "",
        true,
        |a| a.update_ui(|u| {
            u.layout_side = match u.layout_side {
                LayoutSide::Right => LayoutSide::Left,
                LayoutSide::Left => LayoutSide::Right,
            }
        })
    ),
    cmd!(
        "layout.wide",
        "Wide mode (list uses the full width)",
        Layout,
        "",
        true,
        |a| a.update_ui(|u| u.wide_mode = !u.wide_mode)
    ),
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
    cmd!("app.account", "Account…", App, "", true, |a| a
        .modal
        .set(Modal::Settings(SettingsTab::Account))),
    cmd!("app.sign_out", "Sign out", App, "", true, |_| {
        crate::auth::sign_out()
    }),
    cmd!("app.new_list", "New list…", App, "", true, |a| a
        .modal
        .set(Modal::EditList(None))),
    cmd!("app.new_inbox", "New inbox…", App, "", true, |a| a
        .modal
        .set(Modal::EditInbox(None))),
    cmd!("app.new_smart", "New smart folder…", App, "", true, |a| a
        .modal
        .set(Modal::EditSmart(None))),
    cmd!("app.feed_manager", "Feed manager…", App, "", true, |a| a
        .modal
        .set(Modal::FeedManager)),
    cmd!(
        "app.discover",
        "Discover feeds (RSSHub, lists, page to feed)…",
        App,
        "",
        true,
        |a| a.modal.set(Modal::Discover)
    ),
    cmd!("app.rules", "Rules…", App, "", true, |a| a
        .modal
        .set(Modal::Rules)),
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
        None => a.toast(t("Select an entry first")),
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
        Some(id) => a.activate_entry(id),
        None => {
            a.step_entry(1);
            if let Some(id) = a.selected.get_untracked() {
                a.activate_entry(id);
            }
        }
    }
}

fn goto_view(a: App, v: ViewType) {
    if a.ui.with_untracked(|u| u.hidden_views.contains(&v)) {
        a.toast(tf!(
            "{view} is hidden; showing it anyway",
            view = t(v.label())
        ));
    }
    a.set_view(v);
}

/// Play / pause: the player if it has a track, else the selected entry's audio.
fn player_toggle(a: App) {
    if a.player.track.with_untracked(|t| t.is_some()) {
        a.player.toggle();
    } else if let Some(id) = a.selected.get_untracked() {
        a.player.play(a, id, None);
    } else {
        a.toast(t("Nothing is playing"));
    }
}

fn picture_layout_toggle(a: App) {
    let masonry = a.pictures_masonry();
    a.update_ui(|u| u.pictures_masonry = !masonry);
    // A folder override would win over the global setting: say so.
    if untrack(|| a.pictures_masonry()) == masonry {
        a.toast(t(
            "This folder sets its own picture layout (Edit folder to change it)",
        ));
    }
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
    a.toast(t("Fetching full text…"));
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
            Err(e) => a.error(tf!("Full text unavailable: {e}", e = e)),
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
        a.toast(t("Link copied (sharing isn't available in this browser)"));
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
    let views = a.ui.with_untracked(|u| u.visible_views());
    let i = views
        .iter()
        .position(|v| *v == a.view.get_untracked())
        .unwrap_or(0) as i64;
    let n = views.len() as i64;
    a.set_view(views[((i + delta).rem_euclid(n)) as usize]);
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
