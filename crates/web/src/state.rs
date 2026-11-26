//! Application state (one `App` in context) and the actions that change it.
//!
//! All local actions are optimistic: the UI updates immediately and the API
//! call happens in the background; failures roll back and show a toast.

use std::collections::{HashMap, HashSet};

use leptos::{prelude::*, task::spawn_local};
use lumen_types::*;

use crate::{api, i18n::t, media::Slide, player::Player, tf};

/// Image / video viewer state (shown above everything else).
#[derive(Debug, Clone, PartialEq)]
pub struct Lightbox {
    pub slides: Vec<Slide>,
    pub index: usize,
}

/// What the timeline is showing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Source {
    All,
    Feed(i64),
    Folder(i64),
    Starred,
    ReadLater,
    History,
    /// Every entry from every view.
    Everything,
    List(i64),
    Inbox(i64),
    /// A smart folder (saved search).
    Smart(i64),
}

/// Lists, inboxes and smart folders (shown under the subscriptions).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Collections {
    pub lists: Vec<FeedList>,
    pub inboxes: Vec<Inbox>,
    pub smart: Vec<SmartFolder>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TreeKey {
    Folder(i64),
    Feed(i64),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pane {
    Sidebar,
    List,
    Reader,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Modal {
    None,
    Palette,
    AddFeed,
    Help,
    Data,
    Settings(SettingsTab),
    EditFeed(i64),
    EditFolder(i64),
    /// Move `App::move_targets` to another folder.
    MoveTo,
    /// Quick look: the selected entry in a window over the list.
    Peek,
    Rules,
    /// Create (None) or edit a list.
    EditList(Option<i64>),
    EditInbox(Option<i64>),
    EditSmart(Option<i64>),
    FeedManager,
    Discover,
    /// Confirm leaving for another site (the URL is in `reader_extras`).
    ExternalLink,
    /// The first-run tour.
    Welcome,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsTab {
    General,
    Appearance,
    Feeds,
    Collections,
    Media,
    Notifications,
    Integrations,
    Ai,
    Shortcuts,
    Data,
    Account,
    Users,
    About,
}

impl SettingsTab {
    pub const ALL: [SettingsTab; 13] = [
        SettingsTab::General,
        SettingsTab::Appearance,
        SettingsTab::Feeds,
        SettingsTab::Collections,
        SettingsTab::Media,
        SettingsTab::Notifications,
        SettingsTab::Integrations,
        SettingsTab::Ai,
        SettingsTab::Shortcuts,
        SettingsTab::Data,
        SettingsTab::Account,
        SettingsTab::Users,
        SettingsTab::About,
    ];
    pub fn label(self) -> &'static str {
        match self {
            SettingsTab::General => "General",
            SettingsTab::Appearance => "Appearance",
            SettingsTab::Feeds => "Feeds",
            SettingsTab::Collections => "Collections",
            SettingsTab::Media => "Images & media",
            SettingsTab::Notifications => "Notifications",
            SettingsTab::Integrations => "Integrations",
            SettingsTab::Ai => "AI",
            SettingsTab::Shortcuts => "Shortcuts",
            SettingsTab::Data => "Data",
            SettingsTab::Account => "Account",
            SettingsTab::Users => "Users",
            SettingsTab::About => "About",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Theme {
    System,
    Light,
    Dark,
}

impl Theme {
    pub fn as_str(self) -> &'static str {
        match self {
            Theme::System => "system",
            Theme::Light => "light",
            Theme::Dark => "dark",
        }
    }

    /// Whether the page looks dark with this choice.
    pub fn is_dark(self, system_dark: bool) -> bool {
        match self {
            Theme::System => system_dark,
            Theme::Light => false,
            Theme::Dark => true,
        }
    }

    /// The theme button's next choice: always the opposite of what is on
    /// screen, and "match system" whenever that is what the device shows
    /// anyway. (A system → dark → light cycle needs two clicks to change
    /// anything when the device is already dark.)
    pub fn toggled(self, system_dark: bool) -> Theme {
        let want_dark = !self.is_dark(system_dark);
        if want_dark == system_dark {
            Theme::System
        } else if want_dark {
            Theme::Dark
        } else {
            Theme::Light
        }
    }
}

/// Whether the device prefers a dark appearance right now.
pub fn system_prefers_dark() -> bool {
    window()
        .match_media("(prefers-color-scheme: dark)")
        .ok()
        .flatten()
        .is_some_and(|m| m.matches())
}

/// A deferred action (toast button / undo). A plain `Arc`, not a Leptos
/// `Callback`: callbacks are owned by the component that created them, and
/// undo must keep working after the menu or dialog that started it closes.
pub type Action = std::sync::Arc<dyn Fn() + Send + Sync>;

#[derive(Clone)]
pub struct Toast {
    pub id: u64,
    pub text: String,
    pub action: Option<(String, Action)>,
    pub error: bool,
}

/// Right-click menu target and position.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MenuState {
    pub target: TreeKey,
    pub x: f64,
    pub y: f64,
}

/// Right-click menu on a timeline entry.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EntryMenu {
    pub id: i64,
    pub x: f64,
    pub y: f64,
}

/// A visible row of the (view-filtered, collapse-aware) sidebar tree.
#[derive(Debug, Clone, PartialEq)]
pub enum TreeRow {
    Folder {
        folder: Folder,
        depth: usize,
        unread: i64,
        has_children: bool,
    },
    Feed {
        feed: Box<Feed>,
        depth: usize,
        unread: i64,
    },
    /// Virtual group of feeds from the same website (`group_by_site`).
    Group {
        id: String,
        host: String,
        depth: usize,
        unread: i64,
        count: usize,
        collapsed: bool,
    },
}

impl TreeRow {
    /// Feeds and folders have a key; virtual "by site" groups don't.
    pub fn key(&self) -> Option<TreeKey> {
        match self {
            TreeRow::Folder { folder, .. } => Some(TreeKey::Folder(folder.id)),
            TreeRow::Feed { feed, .. } => Some(TreeKey::Feed(feed.id)),
            TreeRow::Group { .. } => None,
        }
    }
}

#[derive(Clone, Copy)]
pub struct App {
    pub tree: RwSignal<Tree>,
    pub view: RwSignal<ViewType>,
    pub source: RwSignal<Source>,
    /// Search words narrowing `source` to its best matches.
    pub search: RwSignal<Option<String>>,
    pub unread_only: RwSignal<bool>,

    pub entries: RwSignal<Vec<EntrySummary>>,
    pub snippets: RwSignal<HashMap<i64, String>>,
    pub cursor: RwSignal<Option<String>>,
    pub loading: RwSignal<bool>,
    pub loaded_once: RwSignal<bool>,
    /// Bumped whenever the list is reset, so stale page loads are discarded.
    pub list_gen: RwSignal<u64>,
    pub pending_new: RwSignal<usize>,

    pub selected: RwSignal<Option<i64>>,
    pub cache: RwSignal<HashMap<i64, Entry>>,

    pub modal: RwSignal<Modal>,
    pub menu: RwSignal<Option<MenuState>>,
    pub focus: RwSignal<Pane>,
    pub tree_cursor: RwSignal<Option<TreeKey>>,
    pub tree_selection: RwSignal<HashSet<TreeKey>>,
    pub renaming: RwSignal<Option<TreeKey>>,

    pub toasts: RwSignal<Vec<Toast>>,
    pub proxy_images: RwSignal<bool>,
    /// Server-side UI preferences (see `UiSettings`).
    pub ui: RwSignal<UiSettings>,
    pub entry_menu: RwSignal<Option<EntryMenu>>,
    pub move_targets: RwSignal<Vec<TreeKey>>,
    /// Feeds / folders removed in the UI whose deletion is still undoable.
    pub pending_removal: RwSignal<HashSet<TreeKey>>,
    /// Folder groups ("by site") the user collapsed, keyed by folder + host.
    pub collapsed_groups: RwSignal<HashSet<String>>,
    /// Full text toggled on in the reader, per entry.
    pub show_full_text: RwSignal<HashSet<i64>>,
    /// Entry whose original page is embedded in the reader.
    pub show_website: RwSignal<Option<i64>>,
    pub theme: RwSignal<Theme>,
    /// The device's light/dark preference, kept current (see `main.rs`).
    pub system_dark: RwSignal<bool>,
    pub connected: RwSignal<bool>,
    pub player: Player,
    pub lightbox: RwSignal<Option<Lightbox>>,
    /// Zoom and pan of the image in the viewer (reset per image).
    pub lb_zoom: RwSignal<crate::media::Zoom>,
    pub collections: RwSignal<Collections>,
    pub integrations: RwSignal<crate::components::integrations::Integrations>,
    /// "Save to…" menu: (entry id, x, y).
    pub save_menu: RwSignal<Option<(i64, f64, f64)>>,
    /// Address to look up when the add-feed dialog opens (from Discover).
    pub add_feed_prefill: RwSignal<Option<String>>,
    /// The find bar (desktop app).
    pub find_open: RwSignal<bool>,
    /// Search words to start Discover with.
    pub discover_query: RwSignal<String>,
    /// Width of the entry list in px (grid and masonry layouts).
    pub list_width: RwSignal<f64>,
    /// AI settings and providers.
    pub ai: crate::ai::AiState,
    /// Highlights of the entry open in the reader.
    pub highlights: RwSignal<Vec<Highlight>>,
    next_toast: StoredValue<u64>,
    tree_refresh_queued: StoredValue<bool>,
    ui_save_queued: StoredValue<bool>,
    undo_stack: StoredValue<Vec<Action>>,
    open_mode_applied: StoredValue<HashSet<i64>>,
}

pub fn app() -> App {
    expect_context::<App>()
}

impl App {
    pub fn new() -> Self {
        Self {
            tree: RwSignal::new(Tree::default()),
            view: RwSignal::new(ViewType::Articles),
            source: RwSignal::new(Source::All),
            search: RwSignal::new(None),
            unread_only: RwSignal::new(false),
            entries: RwSignal::new(vec![]),
            snippets: RwSignal::new(HashMap::new()),
            cursor: RwSignal::new(None),
            loading: RwSignal::new(false),
            loaded_once: RwSignal::new(false),
            list_gen: RwSignal::new(0),
            pending_new: RwSignal::new(0),
            selected: RwSignal::new(None),
            cache: RwSignal::new(HashMap::new()),
            modal: RwSignal::new(Modal::None),
            menu: RwSignal::new(None),
            focus: RwSignal::new(Pane::List),
            tree_cursor: RwSignal::new(None),
            tree_selection: RwSignal::new(HashSet::new()),
            renaming: RwSignal::new(None),
            toasts: RwSignal::new(vec![]),
            proxy_images: RwSignal::new(true),
            // The side is remembered on the device too, so the first paint
            // (before the settings arrive) is already on the right side.
            ui: RwSignal::new(UiSettings {
                layout_side: match crate::util::load_pref("layout_side").as_deref() {
                    Some("left") => LayoutSide::Left,
                    _ => LayoutSide::Right,
                },
                ..UiSettings::default()
            }),
            entry_menu: RwSignal::new(None),
            move_targets: RwSignal::new(vec![]),
            pending_removal: RwSignal::new(HashSet::new()),
            collapsed_groups: RwSignal::new(HashSet::new()),
            show_full_text: RwSignal::new(HashSet::new()),
            show_website: RwSignal::new(None),
            theme: RwSignal::new(crate::util::load_pref("theme").map_or(Theme::System, |t| {
                match t.as_str() {
                    "light" => Theme::Light,
                    "dark" => Theme::Dark,
                    _ => Theme::System,
                }
            })),
            system_dark: RwSignal::new(system_prefers_dark()),
            connected: RwSignal::new(true),
            player: Player::new(),
            lightbox: RwSignal::new(None),
            lb_zoom: RwSignal::new(Default::default()),
            collections: RwSignal::new(Collections::default()),
            integrations: RwSignal::new(Default::default()),
            save_menu: RwSignal::new(None),
            add_feed_prefill: RwSignal::new(None),
            find_open: RwSignal::new(false),
            discover_query: RwSignal::new(String::new()),
            list_width: RwSignal::new(400.0),
            ai: crate::ai::AiState::new(),
            highlights: RwSignal::new(vec![]),
            next_toast: StoredValue::new(0),
            tree_refresh_queued: StoredValue::new(false),
            ui_save_queued: StoredValue::new(false),
            undo_stack: StoredValue::new(vec![]),
            open_mode_applied: StoredValue::new(HashSet::new()),
        }
    }

    // ── Toasts ──────────────────────────────────────────────────────────────

    pub fn toast(&self, text: impl Into<String>) {
        self.push_toast(text.into(), None, false);
    }

    pub fn error(&self, text: impl Into<String>) {
        self.push_toast(text.into(), None, true);
    }

    /// A toast with an Undo button; ⌘Z runs the most recent undo too.
    pub fn toast_undo(&self, text: impl Into<String>, undo: impl Fn() + Send + Sync + 'static) {
        let done = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let cb: Action = std::sync::Arc::new(move || {
            // Each undo runs at most once (button and ⌘Z share it).
            if !done.swap(true, std::sync::atomic::Ordering::SeqCst) {
                undo();
            }
        });
        self.undo_stack.update_value(|s| {
            s.push(cb.clone());
            if s.len() > 20 {
                s.remove(0);
            }
        });
        self.push_toast(text.into(), Some((t("Undo"), cb)), false);
    }

    /// A toast with one action button.
    pub fn toast_action(
        &self,
        text: impl Into<String>,
        label: &str,
        f: impl Fn() + Send + Sync + 'static,
    ) {
        self.push_toast(text.into(), Some((t(label), std::sync::Arc::new(f))), false);
    }

    /// Open an entry the way a rule asked (full text or the website), once
    /// per entry per session so the user can switch back.
    fn apply_open_mode(&self, id: i64) {
        if self.selected.get_untracked() != Some(id)
            || self.open_mode_applied.with_value(|s| s.contains(&id))
        {
            return;
        }
        let Some((mode, has_url, has_readable)) = self.cache.with_untracked(|c| {
            c.get(&id).map(|e| {
                (
                    e.open_mode.clone(),
                    e.url.is_some(),
                    e.content_readable.is_some(),
                )
            })
        }) else {
            return;
        };
        let Some(mode) = mode else { return };
        self.open_mode_applied.update_value(|s| {
            s.insert(id);
        });
        match mode.as_str() {
            "website" if has_url => self.show_website.set(Some(id)),
            "full_text" if has_readable => self.show_full_text.update(|s| {
                s.insert(id);
            }),
            "full_text" => crate::commands::toggle_full_text(*self, id),
            _ => {}
        }
    }

    /// ⌘Z: undo the most recent undoable action.
    pub fn undo_last(&self) {
        match self.undo_stack.try_update_value(|s| s.pop()).flatten() {
            Some(cb) => cb(),
            None => self.toast(t("Nothing to undo")),
        }
    }

    /// Run `commit` after the undo window unless the user undoes first.
    /// Used for unsubscribe / delete so mistakes cost nothing.
    pub fn deferred(
        &self,
        text: impl Into<String>,
        key: TreeKey,
        commit: impl Fn() + Send + Sync + 'static,
    ) {
        let undone = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        self.pending_removal.update(|p| {
            p.insert(key);
        });
        let u = undone.clone();
        let this = *self;
        self.toast_undo(text, move || {
            u.store(true, std::sync::atomic::Ordering::SeqCst);
            this.pending_removal.update(|p| {
                p.remove(&key);
            });
        });
        set_timeout(
            move || {
                if !undone.load(std::sync::atomic::Ordering::SeqCst) {
                    commit();
                }
            },
            std::time::Duration::from_millis(6000),
        );
    }

    // ── UI settings ─────────────────────────────────────────────────────────

    pub fn load_ui(&self) {
        let this = *self;
        spawn_local(async move {
            // Saved copy first (layout, theme bits, filters), then the server's.
            let early = move |ui: UiSettings| {
                if this.ui_save_queued.get_value() {
                    return;
                }
                let changed_filter = ui.unread_only != this.unread_only.get_untracked()
                    || ui.sort != this.ui.with_untracked(|u| u.sort)
                    || ui.show_shorts != this.ui.with_untracked(|u| u.show_shorts);
                this.unread_only.set(ui.unread_only);
                this.ui.set(ui);
                if changed_filter {
                    this.reload_entries();
                }
            };
            if let Ok(ui) = api::ui_settings_swr(early).await {
                let changed_filter = ui.unread_only != this.unread_only.get_untracked()
                    || ui.sort != this.ui.with_untracked(|u| u.sort)
                    || ui.show_shorts != this.ui.with_untracked(|u| u.show_shorts);
                this.unread_only.set(ui.unread_only);
                this.ui.set(ui);
                crate::about::after_ui_loaded(this);
                if changed_filter {
                    this.reload_entries();
                }
            }
        });
    }

    /// Change a UI setting and save it (debounced).
    /// Send a pending (debounced) settings save right away: the page is being
    /// hidden or reloaded, and a normal request could be cancelled.
    pub fn flush_ui_save(&self) {
        if !self.ui_save_queued.get_value() {
            return;
        }
        self.ui_save_queued.set_value(false);
        let Ok(body) = serde_json::to_string(&self.ui.get_untracked()) else {
            return;
        };
        let init = web_sys::RequestInit::new();
        init.set_method("PUT");
        // `keepalive` has no typed setter in web-sys.
        let _ = js_sys::Reflect::set(&init, &"keepalive".into(), &true.into());
        init.set_body(&body.into());
        let headers = js_sys::Object::new();
        let _ = js_sys::Reflect::set(&headers, &"content-type".into(), &"application/json".into());
        init.set_headers(&headers);
        let _ = window().fetch_with_str_and_init("/api/settings/ui", &init);
    }

    pub fn update_ui(&self, f: impl FnOnce(&mut UiSettings)) {
        self.ui.update(f);
        if self.ui_save_queued.get_value() {
            return;
        }
        self.ui_save_queued.set_value(true);
        let this = *self;
        set_timeout(
            move || {
                // Already sent by `flush_ui_save` (page hidden).
                if !this.ui_save_queued.get_value() {
                    return;
                }
                this.ui_save_queued.set_value(false);
                let ui = this.ui.get_untracked();
                spawn_local(async move {
                    if let Err(e) = api::save_ui_settings(&ui).await {
                        this.error(tf!("Couldn't save settings: {e}", e = e));
                    }
                });
            },
            std::time::Duration::from_millis(300),
        );
    }

    pub fn set_unread_only(&self, on: bool) {
        self.unread_only.set(on);
        self.update_ui(|u| u.unread_only = on);
        self.reload_entries();
    }

    /// Videos: list YouTube Shorts or leave them out (saved).
    pub fn set_show_shorts(&self, on: bool) {
        if self.ui.with_untracked(|u| u.show_shorts) == on {
            return;
        }
        self.update_ui(|u| u.show_shorts = on);
        if self.list_view_untracked() == ViewType::Videos {
            self.reload_entries();
        }
    }

    /// Effective sort for the current list (folder override, then global).
    pub fn effective_sort(&self) -> SortOrder {
        let global = self.ui.with_untracked(|u| u.sort);
        match self.source.get_untracked() {
            Source::Folder(id) => self
                .folder(id)
                .and_then(|f| f.settings.sort)
                .unwrap_or(global),
            Source::Feed(id) => self
                .feed(id)
                .and_then(|f| f.folder_id)
                .and_then(|fid| self.folder(fid))
                .and_then(|f| f.settings.sort)
                .unwrap_or(global),
            _ => global,
        }
    }

    fn push_toast(&self, text: String, action: Option<(String, Action)>, error: bool) {
        let id = self.next_toast.get_value();
        self.next_toast.set_value(id + 1);
        self.toasts.update(|t| {
            t.push(Toast {
                id,
                text,
                action,
                error,
            });
            if t.len() > 4 {
                t.remove(0);
            }
        });
        let toasts = self.toasts;
        set_timeout(
            move || toasts.update(|t| t.retain(|x| x.id != id)),
            std::time::Duration::from_millis(if error { 7000 } else { 5000 }),
        );
    }

    pub fn dismiss_toast(&self, id: u64) {
        self.toasts.update(|t| t.retain(|x| x.id != id));
    }

    // ── Tree ────────────────────────────────────────────────────────────────

    /// Reload lists, inboxes and smart folders (with their unread counts).
    pub fn reload_collections(&self) {
        let this = *self;
        spawn_local(async move {
            let (lists, inboxes, smart) =
                futures::join!(api::lists(), api::inboxes(), api::smart_folders());
            match (lists, inboxes, smart) {
                (Ok(lists), Ok(inboxes), Ok(smart)) => this.collections.set(Collections {
                    lists,
                    inboxes,
                    smart,
                }),
                (Err(e), _, _) | (_, Err(e), _) | (_, _, Err(e)) => {
                    if e.status != 0 {
                        this.error(tf!("Couldn't load lists and inboxes: {e}", e = e));
                    }
                }
            }
        });
    }

    pub fn list_by_id(&self, id: i64) -> Option<FeedList> {
        self.collections
            .with_untracked(|c| c.lists.iter().find(|l| l.id == id).cloned())
    }
    pub fn inbox_by_id(&self, id: i64) -> Option<Inbox> {
        self.collections
            .with_untracked(|c| c.inboxes.iter().find(|l| l.id == id).cloned())
    }
    pub fn smart_by_id(&self, id: i64) -> Option<SmartFolder> {
        self.collections
            .with_untracked(|c| c.smart.iter().find(|l| l.id == id).cloned())
    }

    pub fn reload_tree(&self) {
        self.reload_collections();
        let this = *self;
        spawn_local(async move {
            // Show the saved tree straight away on the first load.
            let first = this
                .tree
                .with_untracked(|t| t.folders.is_empty() && t.feeds.is_empty());
            let early = move |t: Tree| {
                if first {
                    this.tree.set(t);
                }
            };
            match api::tree_swr(early).await {
                Ok(t) => {
                    this.tree.set(t);
                    this.connected.set(true);
                }
                Err(e) => {
                    this.connected.set(e.status != 0);
                    this.error(tf!("Couldn't load subscriptions: {e}", e = e));
                }
            }
        });
    }

    /// Coalesce bursts of SSE events into one tree reload.
    pub fn reload_tree_soon(&self) {
        if self.tree_refresh_queued.get_value() {
            return;
        }
        self.tree_refresh_queued.set_value(true);
        let this = *self;
        set_timeout(
            move || {
                this.tree_refresh_queued.set_value(false);
                this.reload_tree();
            },
            std::time::Duration::from_millis(400),
        );
    }

    pub fn feed(&self, id: i64) -> Option<Feed> {
        self.tree.with(|t| find_feed(t, id).cloned())
    }

    pub fn folder(&self, id: i64) -> Option<Folder> {
        self.tree
            .with(|t| find_folder(&t.folders, id).map(|n| n.folder.clone()))
    }

    /// Optimistically change a feed's unread count (and its ancestors').
    pub fn adjust_unread(&self, feed_id: i64, delta: i64) {
        if delta == 0 {
            return;
        }
        self.tree.update(|t| {
            fn walk(nodes: &mut [FolderNode], feed_id: i64, delta: i64) -> bool {
                for n in nodes {
                    let hit = n.feeds.iter_mut().find(|f| f.feed.id == feed_id).map(|f| {
                        f.unread = (f.unread + delta).max(0);
                    });
                    if hit.is_some() || walk(&mut n.children, feed_id, delta) {
                        n.unread = (n.unread + delta).max(0);
                        return true;
                    }
                }
                false
            }
            let found = walk(&mut t.folders, feed_id, delta)
                || t.feeds
                    .iter_mut()
                    .find(|f| f.feed.id == feed_id)
                    .map(|f| f.unread = (f.unread + delta).max(0))
                    .is_some();
            if found {
                t.total_unread = (t.total_unread + delta).max(0);
            }
        });
    }

    pub fn toggle_folder(&self, id: i64) {
        let Some(f) = self.folder(id) else { return };
        let collapsed = !f.collapsed;
        self.tree.update(|t| {
            if let Some(n) = find_folder_mut(&mut t.folders, id) {
                n.folder.collapsed = collapsed;
            }
        });
        let this = *self;
        spawn_local(async move {
            if let Err(e) = api::update_folder(
                id,
                &FolderPatch {
                    collapsed: Some(collapsed),
                    ..Default::default()
                },
            )
            .await
            {
                this.error(tf!("Couldn't save folder state: {e}", e = e));
            }
        });
    }

    /// Collapse or expand every folder (only those not already in that state).
    /// Whether any folder is open / closed (for the expand-all toggle).
    pub fn any_folder(&self, collapsed: bool) -> bool {
        fn walk(n: &[FolderNode], collapsed: bool) -> bool {
            n.iter()
                .any(|x| x.folder.collapsed == collapsed || walk(&x.children, collapsed))
        }
        self.tree.with(|t| walk(&t.folders, collapsed))
    }

    pub fn set_all_collapsed(&self, collapsed: bool) {
        fn walk(n: &[FolderNode], collapsed: bool, out: &mut Vec<i64>) {
            for x in n {
                if x.folder.collapsed != collapsed {
                    out.push(x.folder.id);
                }
                walk(&x.children, collapsed, out);
            }
        }
        let mut ids = vec![];
        self.tree
            .with_untracked(|t| walk(&t.folders, collapsed, &mut ids));
        for id in ids {
            self.toggle_folder(id);
        }
    }

    // ── Timeline ────────────────────────────────────────────────────────────

    /// The view whose layout the list uses. Collections, search results and
    /// Everything mix views, so they always use the article list.
    pub fn list_view(&self) -> ViewType {
        if self.search.with(Option::is_some) {
            return ViewType::Articles;
        }
        match self.source.get() {
            Source::All | Source::Feed(_) | Source::Folder(_) => self.view.get(),
            Source::List(id) => self
                .collections
                .with(|c| c.lists.iter().find(|l| l.id == id).map(|l| l.view_type))
                .unwrap_or(ViewType::Articles),
            Source::Inbox(id) => self
                .collections
                .with(|c| c.inboxes.iter().find(|l| l.id == id).map(|l| l.view_type))
                .unwrap_or(ViewType::Articles),
            Source::Smart(id) => self
                .collections
                .with(|c| {
                    c.smart
                        .iter()
                        .find(|l| l.id == id)
                        .and_then(|l| l.query.view)
                })
                .unwrap_or(ViewType::Articles),
            _ => ViewType::Articles,
        }
    }

    pub fn list_view_untracked(&self) -> ViewType {
        untrack(|| self.list_view())
    }

    /// Wide layout: the list takes the reader's space and entries open in a
    /// quick-look window. Always on for Pictures and Videos.
    pub fn is_wide(&self) -> bool {
        matches!(self.list_view(), ViewType::Pictures | ViewType::Videos)
            || self.ui.with(|u| u.wide_mode)
    }

    pub fn is_wide_untracked(&self) -> bool {
        untrack(|| self.is_wide())
    }

    /// Pictures layout for the current list (folders can override it).
    pub fn pictures_masonry(&self) -> bool {
        let global = self.ui.with(|u| u.pictures_masonry);
        let folder = match self.source.get() {
            Source::Folder(id) => Some(id),
            Source::Feed(id) => self.feed(id).and_then(|f| f.folder_id),
            _ => None,
        };
        let mut cur = folder;
        let mut guard = 0;
        while let Some(id) = cur {
            let Some(f) = self.folder(id) else { break };
            if let Some(v) = f.settings.pictures_masonry {
                return v;
            }
            cur = f.parent_id;
            guard += 1;
            if guard > 64 {
                break;
            }
        }
        global
    }

    /// Open an entry the way the layout wants: in the reader pane, or in the
    /// quick-look window when the list is wide.
    pub fn activate_entry(&self, id: i64) {
        self.open_entry(id);
        if self.is_wide_untracked() {
            self.focus.set(Pane::List);
            self.modal.set(Modal::Peek);
        } else {
            self.focus.set(Pane::Reader);
        }
    }

    pub fn open_lightbox(&self, slides: Vec<Slide>, index: usize) {
        if slides.is_empty() {
            return;
        }
        let index = index.min(slides.len() - 1);
        if let Some(id) = slides[index].entry_id
            && self.ui.with_untracked(|u| u.mark_read_on_open)
        {
            self.set_read(id, true);
        }
        self.lightbox.set(Some(Lightbox { slides, index }));
    }

    pub fn step_lightbox(&self, delta: i64) {
        let mut mark = None;
        self.lightbox.update(|lb| {
            if let Some(lb) = lb {
                let n = lb.slides.len() as i64;
                let i = (lb.index as i64 + delta).clamp(0, n - 1) as usize;
                lb.index = i;
                mark = lb.slides[i].entry_id;
            }
        });
        if let Some(id) = mark
            && self.ui.with_untracked(|u| u.mark_read_on_open)
        {
            self.set_read(id, true);
        }
    }

    /// The entries the current source covers, without the list's own
    /// filter, paging and display options. Searches use it as their scope:
    /// Everything doesn't narrow, so it searches the whole library.
    fn source_query(&self) -> EntryQuery {
        let view = Some(self.view.get_untracked());
        let mut q = EntryQuery::default();
        match self.source.get_untracked() {
            Source::All => q.view = view,
            Source::Feed(id) => q.feed_id = Some(id),
            Source::Folder(id) => {
                q.folder_id = Some(id);
                q.view = view;
            }
            Source::Starred => q.filter = Filter::Starred,
            Source::ReadLater => q.filter = Filter::ReadLater,
            Source::History => q.filter = Filter::History,
            Source::Everything => {}
            Source::List(id) => q.list_id = Some(id),
            Source::Inbox(id) => q.inbox_id = Some(id),
            Source::Smart(id) => q.smart_id = Some(id),
        }
        q
    }

    fn query(&self, cursor: Option<String>) -> EntryQuery {
        let mut q = self.source_query();
        if q.filter == Filter::All && self.unread_only.get_untracked() {
            q.filter = Filter::Unread;
        }
        let list_view = self.list_view_untracked();
        EntryQuery {
            cursor,
            limit: Some(60),
            sort: self.effective_sort(),
            include_content: list_view == ViewType::Social,
            hide_shorts: list_view == ViewType::Videos
                && !self.ui.with_untracked(|u| u.show_shorts),
            ..q
        }
    }

    /// Reset and load the first page for the current source/view/filter.
    pub fn reload_entries(&self) {
        self.list_gen.update(|g| *g += 1);
        self.pending_new.set(0);
        self.cursor.set(None);
        self.loading.set(true);
        let generation = self.list_gen.get_untracked();
        // A search covers what the list covers, as it is now.
        let search = self
            .search
            .get_untracked()
            .map(|q| (q, self.source_query()));
        // Search highlights belong to search results only.
        if search.is_none() && self.snippets.with_untracked(|s| !s.is_empty()) {
            self.snippets.set(HashMap::new());
        }
        let this = *self;
        spawn_local(async move {
            let result = match search {
                Some((q, scope)) => {
                    // With semantic search on, results are ranked by meaning
                    // and words together; snippets still come from the words.
                    let semantic = if this.ai.semantic_ready() {
                        api::semantic_search(&q, scope.clone()).await.ok()
                    } else {
                        None
                    };
                    api::search(&q, scope).await.map(|hits| {
                        let snippets = hits
                            .iter()
                            .map(|h| (h.entry.id, h.snippet.clone()))
                            .collect();
                        this.snippets.set(snippets);
                        let entries = match semantic {
                            Some(s) if !s.is_empty() => s.into_iter().map(|h| h.entry).collect(),
                            _ => hits.into_iter().map(|h| h.entry).collect(),
                        };
                        EntryPage {
                            entries,
                            next_cursor: None,
                        }
                    })
                }
                None => {
                    // The saved first page renders at once; the fresh one
                    // replaces it (same ids, so the selection stays).
                    let early = move |page: EntryPage| {
                        if this.list_gen.get_untracked() == generation
                            && this.loading.get_untracked()
                        {
                            this.entries.set(page.entries);
                            this.cursor.set(page.next_cursor);
                            this.loaded_once.set(true);
                        }
                    };
                    api::entries_swr(&this.query(None), early).await
                }
            };
            if this.list_gen.get_untracked() != generation {
                return;
            }
            this.loading.set(false);
            this.loaded_once.set(true);
            match result {
                Ok(page) => {
                    this.entries.set(page.entries);
                    this.cursor.set(page.next_cursor);
                }
                Err(e) => {
                    this.entries.set(vec![]);
                    this.error(tf!("Couldn't load entries: {e}", e = e));
                }
            }
        });
    }

    pub fn load_more(&self) {
        if self.loading.get_untracked() {
            return;
        }
        let Some(cursor) = self.cursor.get_untracked() else {
            return;
        };
        self.loading.set(true);
        let generation = self.list_gen.get_untracked();
        let this = *self;
        spawn_local(async move {
            let result = api::entries(&this.query(Some(cursor))).await;
            if this.list_gen.get_untracked() != generation {
                return;
            }
            this.loading.set(false);
            match result {
                Ok(page) => {
                    this.entries.update(|e| {
                        let seen: HashSet<i64> = e.iter().map(|x| x.id).collect();
                        e.extend(page.entries.into_iter().filter(|x| !seen.contains(&x.id)));
                    });
                    this.cursor.set(page.next_cursor);
                }
                Err(e) => this.error(tf!("Couldn't load more: {e}", e = e)),
            }
        });
    }

    pub fn select_source(&self, s: Source) {
        self.show_list(s, None);
    }

    /// Search the current list (an empty search shows the whole list).
    pub fn run_search(&self, q: &str) {
        self.show_list(self.source.get_untracked(), Some(q.to_string()));
    }

    /// Show `source`, narrowed to entries matching `search` when given, and
    /// load it (again, if it's already showing).
    pub fn show_list(&self, source: Source, search: Option<String>) {
        let search = search.as_deref().and_then(normalize_search);
        let new_source = self.source.get_untracked() != source;
        let new_search = self.search.get_untracked() != search;
        if new_source {
            self.source.set(source);
        }
        if new_search {
            self.search.set(search);
        }
        if new_source || new_search {
            self.selected.set(None);
        }
        self.reload_entries();
    }

    pub fn set_view(&self, v: ViewType) {
        if self.view.get_untracked() == v {
            return;
        }
        self.view.set(v);
        if self.modal.get_untracked() == Modal::Peek {
            self.modal.set(Modal::None);
        }
        // Feed/folder selections belong to the previous view's sidebar, and
        // a search of a view's list ends with it.
        let source = self.source.get_untracked();
        if matches!(source, Source::Feed(_) | Source::Folder(_)) {
            self.source.set(Source::All);
        }
        if matches!(source, Source::All | Source::Feed(_) | Source::Folder(_))
            && self.search.with_untracked(Option::is_some)
        {
            self.search.set(None);
        }
        self.selected.set(None);
        self.reload_entries();
    }

    /// Scope of the current list for "mark all as read".
    fn current_scope(&self) -> Option<Scope> {
        match self.source.get_untracked() {
            Source::All => Some(Scope::View(self.view.get_untracked())),
            Source::Feed(id) => Some(Scope::Feed(id)),
            Source::Folder(id) => Some(Scope::Folder(id)),
            Source::List(id) => Some(Scope::List(id)),
            Source::Inbox(id) => Some(Scope::Inbox(id)),
            _ => None,
        }
    }

    // ── Entry state ─────────────────────────────────────────────────────────

    fn patch_local(
        &self,
        id: i64,
        f: impl Fn(&mut Option<i64>, &mut Option<i64>, &mut Option<i64>) + Copy,
    ) {
        self.entries.update(|list| {
            if let Some(e) = list.iter_mut().find(|e| e.id == id) {
                f(&mut e.read_at, &mut e.starred_at, &mut e.read_later_at);
            }
        });
        self.cache.update(|c| {
            if let Some(e) = c.get_mut(&id) {
                f(&mut e.read_at, &mut e.starred_at, &mut e.read_later_at);
            }
        });
    }

    fn summary(&self, id: i64) -> Option<(Option<i64>, bool, bool, bool)> {
        let from_list = self.entries.with_untracked(|l| {
            l.iter().find(|e| e.id == id).map(|e| {
                (
                    e.feed_id,
                    e.read_at.is_some(),
                    e.starred_at.is_some(),
                    e.read_later_at.is_some(),
                )
            })
        });
        from_list.or_else(|| {
            self.cache.with_untracked(|c| {
                c.get(&id).map(|e| {
                    (
                        e.feed_id,
                        e.read_at.is_some(),
                        e.starred_at.is_some(),
                        e.read_later_at.is_some(),
                    )
                })
            })
        })
    }

    pub fn set_read(&self, id: i64, read: bool) {
        let Some((feed_id, was_read, _, _)) = self.summary(id) else {
            return;
        };
        if was_read == read {
            return;
        }
        let now = js_sys::Date::now() as i64;
        self.patch_local(id, move |r, _, _| *r = if read { Some(now) } else { None });
        if let Some(fid) = feed_id {
            self.adjust_unread(fid, if read { -1 } else { 1 });
        }
        let this = *self;
        spawn_local(async move {
            if let Err(e) = api::set_state(&EntryStatePatch {
                ids: vec![id],
                read: Some(read),
                ..Default::default()
            })
            .await
            {
                this.patch_local(id, move |r, _, _| *r = if read { None } else { Some(now) });
                if let Some(fid) = feed_id {
                    this.adjust_unread(fid, if read { 1 } else { -1 });
                }
                this.error(tf!("Couldn't update entry: {e}", e = e));
            }
        });
    }

    pub fn toggle_read(&self, id: i64) {
        if let Some((_, read, _, _)) = self.summary(id) {
            self.set_read(id, !read);
        }
    }

    pub fn toggle_star(&self, id: i64) {
        let Some((_, _, starred, _)) = self.summary(id) else {
            return;
        };
        let on = !starred;
        let now = js_sys::Date::now() as i64;
        self.patch_local(id, move |_, s, _| *s = on.then_some(now));
        let this = *self;
        spawn_local(async move {
            if let Err(e) = api::set_state(&EntryStatePatch {
                ids: vec![id],
                starred: Some(on),
                ..Default::default()
            })
            .await
            {
                this.patch_local(id, move |_, s, _| *s = (!on).then_some(now));
                this.error(tf!("Couldn't star entry: {e}", e = e));
            }
        });
    }

    pub fn toggle_read_later(&self, id: i64) {
        let Some((_, _, _, later)) = self.summary(id) else {
            return;
        };
        let on = !later;
        let now = js_sys::Date::now() as i64;
        self.patch_local(id, move |_, _, l| *l = on.then_some(now));
        if on {
            self.toast(t("Saved for later"));
        }
        let this = *self;
        spawn_local(async move {
            if let Err(e) = api::set_state(&EntryStatePatch {
                ids: vec![id],
                read_later: Some(on),
                ..Default::default()
            })
            .await
            {
                this.patch_local(id, move |_, _, l| *l = (!on).then_some(now));
                this.error(tf!("Couldn't update entry: {e}", e = e));
            }
        });
    }

    /// Select an entry: show it, fetch its body (cached), mark it read and
    /// prefetch the next one.
    pub fn open_entry(&self, id: i64) {
        self.selected.set(Some(id));
        self.ensure_cached(id);
        self.apply_open_mode(id);
        if self.ui.with_untracked(|u| u.mark_read_on_open) {
            self.set_read(id, true);
        }
        let next = self.entries.with_untracked(|l| {
            l.iter()
                .position(|e| e.id == id)
                .and_then(|i| l.get(i + 1))
                .map(|e| e.id)
        });
        if let Some(n) = next {
            self.ensure_cached(n);
        }
    }

    pub fn ensure_cached(&self, id: i64) {
        if self.cache.with_untracked(|c| c.contains_key(&id)) {
            return;
        }
        let this = *self;
        spawn_local(async move {
            // A saved copy shows the article at once; the fresh one follows.
            let early = move |e: Entry| {
                this.cache.update(|c| {
                    c.entry(id).or_insert(e);
                });
            };
            match api::entry_swr(id, early).await {
                Ok(e) => {
                    this.cache.update(|c| {
                        // Keep the cache bounded.
                        if c.len() > 300 {
                            c.clear();
                        }
                        c.insert(id, e);
                    });
                    this.apply_open_mode(id);
                }
                Err(e) => this.error(tf!("Couldn't load entry: {e}", e = e)),
            }
        });
    }

    /// Move the selection by `delta` entries (j/k).
    pub fn step_entry(&self, delta: i64) {
        let list_len = self.entries.with_untracked(|l| l.len()) as i64;
        if list_len == 0 {
            return;
        }
        let cur = self.selected.get_untracked();
        let idx = cur.and_then(|id| {
            self.entries
                .with_untracked(|l| l.iter().position(|e| e.id == id))
        });
        let next = match idx {
            Some(i) if i as i64 + delta < 0 => {
                self.toast(t("Already at the first entry"));
                return;
            }
            Some(i)
                if i as i64 + delta >= list_len && self.cursor.with_untracked(|c| c.is_none()) =>
            {
                self.toast(t("Already at the last entry"));
                return;
            }
            Some(i) => (i as i64 + delta).clamp(0, list_len - 1),
            None => 0,
        } as usize;
        if let Some(id) = self.entries.with_untracked(|l| l.get(next).map(|e| e.id)) {
            // In a wide list without the quick-look window, j/k only move the
            // selection; Enter opens it.
            if self.is_wide_untracked() && self.modal.get_untracked() != Modal::Peek {
                self.selected.set(Some(id));
            } else {
                self.open_entry(id);
            }
            if next as i64 >= list_len - 10 {
                self.load_more();
            }
        }
    }

    pub fn select_index(&self, i: usize) {
        if let Some(id) = self.entries.with_untracked(|l| l.get(i).map(|e| e.id)) {
            self.open_entry(id);
        }
    }

    pub fn mark_all_read(&self) {
        // Smart folders and search results are computed lists: mark what's
        // loaded.
        if matches!(self.source.get_untracked(), Source::Smart(_))
            || self.search.with_untracked(Option::is_some)
        {
            let ids: Vec<i64> = self.entries.with_untracked(|l| {
                l.iter()
                    .filter(|e| e.read_at.is_none())
                    .map(|e| e.id)
                    .collect()
            });
            if ids.is_empty() {
                self.toast(t("Already all read"));
            } else {
                self.mark_read_batch(ids);
            }
            return;
        }
        let Some(scope) = self.current_scope() else {
            self.toast(t("Nothing to mark here"));
            return;
        };
        let this = *self;
        let before = self.entries.get_untracked();
        let now = js_sys::Date::now() as i64;
        self.entries.update(|l| {
            l.iter_mut()
                .for_each(|e| e.read_at = e.read_at.or(Some(now)))
        });
        spawn_local(async move {
            match api::mark_read(&MarkReadRequest {
                scope,
                ..Default::default()
            })
            .await
            {
                Ok(r) if r.ids.is_empty() => this.toast(t("Already all read")),
                Ok(r) => {
                    this.reload_tree();
                    let ids = r.ids.clone();
                    let n = ids.len();
                    this.toast_undo(tf!("Marked {n} as read", n = n), move || {
                        let ids = ids.clone();
                        let before = before.clone();
                        spawn_local(async move {
                            match api::set_state(&EntryStatePatch {
                                ids,
                                read: Some(false),
                                ..Default::default()
                            })
                            .await
                            {
                                Ok(_) => {
                                    this.entries.set(before);
                                    this.reload_tree();
                                }
                                Err(e) => this.error(tf!("Undo failed: {e}", e = e)),
                            }
                        });
                    });
                }
                Err(e) => {
                    this.entries.set(before);
                    this.error(tf!("Couldn't mark as read: {e}", e = e));
                }
            }
        });
    }

    pub fn mark_folder_or_feed_read(&self, key: TreeKey) {
        let scope = match key {
            TreeKey::Folder(id) => Scope::Folder(id),
            TreeKey::Feed(id) => Scope::Feed(id),
        };
        let this = *self;
        spawn_local(async move {
            match api::mark_read(&MarkReadRequest {
                scope,
                ..Default::default()
            })
            .await
            {
                Ok(r) => {
                    this.reload_tree();
                    this.reload_entries();
                    let ids = r.ids;
                    let n = ids.len();
                    if n > 0 {
                        this.toast_undo(tf!("Marked {n} as read", n = n), move || {
                            let ids = ids.clone();
                            spawn_local(async move {
                                let _ = api::set_state(&EntryStatePatch {
                                    ids,
                                    read: Some(false),
                                    ..Default::default()
                                })
                                .await;
                                this.reload_tree();
                                this.reload_entries();
                            });
                        });
                    }
                }
                Err(e) => this.error(tf!("Couldn't mark as read: {e}", e = e)),
            }
        });
    }

    pub fn refresh_current(&self) {
        let (feed, folder) = match self.source.get_untracked() {
            Source::Feed(id) => (Some(id), None),
            Source::Folder(id) => (None, Some(id)),
            _ => (None, None),
        };
        self.refresh(feed, folder);
    }

    pub fn refresh(&self, feed: Option<i64>, folder: Option<i64>) {
        let this = *self;
        spawn_local(async move {
            match api::refresh(feed, folder).await {
                Ok(v) => {
                    let n = v.get("queued").and_then(|q| q.as_u64()).unwrap_or(0);
                    this.toast(if n == 1 {
                        t("Refreshing 1 feed…")
                    } else {
                        tf!("Refreshing {n} feeds…", n = n)
                    });
                }
                Err(e) => this.error(tf!("Couldn't refresh: {e}", e = e)),
            }
        });
    }

    /// Mark several entries read at once (scroll-past marking).
    pub fn mark_read_batch(&self, ids: Vec<i64>) {
        let now = js_sys::Date::now() as i64;
        let mut per_feed: HashMap<i64, i64> = HashMap::new();
        let ids: Vec<i64> = self.entries.with_untracked(|l| {
            ids.into_iter()
                .filter(|id| l.iter().any(|e| e.id == *id && e.read_at.is_none()))
                .inspect(|id| {
                    if let Some(f) = l.iter().find(|e| e.id == *id).and_then(|e| e.feed_id) {
                        *per_feed.entry(f).or_default() += 1;
                    }
                })
                .collect()
        });
        if ids.is_empty() {
            return;
        }
        self.entries.update(|l| {
            for e in l.iter_mut().filter(|e| ids.contains(&e.id)) {
                e.read_at = Some(now);
            }
        });
        for (f, n) in per_feed {
            self.adjust_unread(f, -n);
        }
        let this = *self;
        spawn_local(async move {
            if let Err(e) = api::set_state(&EntryStatePatch {
                ids,
                read: Some(true),
                ..Default::default()
            })
            .await
            {
                this.error(tf!("Couldn't mark as read: {e}", e = e));
                this.reload_tree();
            }
        });
    }

    /// Show entries that arrived since the list was loaded.
    pub fn show_new(&self) {
        self.reload_entries();
    }

    /// Mark everything above or below an entry (in list order) as read.
    pub fn mark_relative(&self, id: i64, above: bool) {
        let Some(scope) = self.current_scope() else {
            self.toast(t("Open a feed, folder or view to use this"));
            return;
        };
        let Some((idx, ts)) = self.entries.with_untracked(|l| {
            l.iter()
                .position(|e| e.id == id)
                .map(|i| (i, l[i].published_at.unwrap_or(l[i].inserted_at)))
        }) else {
            return;
        };
        let newest_first = self.effective_sort() == SortOrder::Newest;
        let (older_than, newer_than) = if above == newest_first {
            (None, Some(ts))
        } else {
            (Some(ts), None)
        };
        let now = js_sys::Date::now() as i64;
        let before = self.entries.get_untracked();
        self.entries.update(|l| {
            for (i, e) in l.iter_mut().enumerate() {
                if (above && i < idx) || (!above && i > idx) {
                    e.read_at = e.read_at.or(Some(now));
                }
            }
        });
        let this = *self;
        spawn_local(async move {
            match api::mark_read(&MarkReadRequest {
                scope,
                older_than,
                newer_than,
            })
            .await
            {
                Ok(r) => {
                    this.reload_tree();
                    let ids = r.ids;
                    let n = ids.len();
                    this.toast_undo(tf!("Marked {n} as read", n = n), move || {
                        let ids = ids.clone();
                        let before = before.clone();
                        spawn_local(async move {
                            if api::set_state(&EntryStatePatch {
                                ids,
                                read: Some(false),
                                ..Default::default()
                            })
                            .await
                            .is_ok()
                            {
                                this.entries.set(before);
                                this.reload_tree();
                            }
                        });
                    });
                }
                Err(e) => {
                    this.entries.set(before);
                    this.error(tf!("Couldn't mark as read: {e}", e = e));
                }
            }
        });
    }

    /// Unsubscribe with a 6-second undo window.
    pub fn unsubscribe(&self, id: i64) {
        let name = self
            .feed(id)
            .map(|f| f.display_title().to_string())
            .unwrap_or_else(|| t("feed"));
        if self.source.get_untracked() == Source::Feed(id) {
            self.select_source(Source::All);
        }
        let this = *self;
        self.deferred(
            tf!("Unsubscribed from {name}", name = name),
            TreeKey::Feed(id),
            move || {
                spawn_local(async move {
                    match api::unsubscribe(id).await {
                        Ok(()) => {
                            this.pending_removal.update(|p| {
                                p.remove(&TreeKey::Feed(id));
                            });
                            this.reload_tree();
                        }
                        Err(e) => {
                            this.pending_removal.update(|p| {
                                p.remove(&TreeKey::Feed(id));
                            });
                            this.error(tf!("Couldn't unsubscribe: {e}", e = e));
                        }
                    }
                });
            },
        );
    }

    /// Delete a folder with a 6-second undo window.
    pub fn delete_folder(&self, id: i64, mode: DeleteMode) {
        let name = self
            .folder(id)
            .map(|f| f.name)
            .unwrap_or_else(|| t("folder"));
        if self.source.get_untracked() == Source::Folder(id) {
            self.select_source(Source::All);
        }
        let this = *self;
        let text = if mode == DeleteMode::DeleteFeeds {
            tf!("Deleted {name} and its feeds", name = name)
        } else {
            tf!("Deleted {name}", name = name)
        };
        self.deferred(text, TreeKey::Folder(id), move || {
            spawn_local(async move {
                let result = api::delete_folder(id, mode).await;
                this.pending_removal.update(|p| {
                    p.remove(&TreeKey::Folder(id));
                });
                match result {
                    Ok(()) => this.reload_tree(),
                    Err(e) => this.error(tf!("Couldn't delete folder: {e}", e = e)),
                }
            });
        });
    }

    /// Open the "Move to…" picker for these items.
    pub fn ask_move(&self, items: Vec<TreeKey>) {
        if items.is_empty() {
            return;
        }
        self.move_targets.set(items);
        self.modal.set(Modal::MoveTo);
    }

    /// The feed or folder keyboard actions apply to: the sidebar cursor, else
    /// the open feed/folder.
    pub fn current_subscription(&self) -> Option<TreeKey> {
        self.tree_cursor
            .get_untracked()
            .or_else(|| match self.source.get_untracked() {
                Source::Feed(id) => Some(TreeKey::Feed(id)),
                Source::Folder(id) => Some(TreeKey::Folder(id)),
                _ => None,
            })
    }

    // ── Moving things around (drag and drop) ────────────────────────────────

    pub fn move_feed(&self, id: i64, folder_id: Option<i64>, sort_order: Option<f64>) {
        let this = *self;
        spawn_local(async move {
            let patch = FeedPatch {
                folder_id: Some(folder_id),
                sort_order,
                ..Default::default()
            };
            match api::update_feed(id, &patch).await {
                Ok(_) => this.reload_tree(),
                Err(e) => this.error(tf!("Couldn't move feed: {e}", e = e)),
            }
        });
    }

    pub fn move_folder(&self, id: i64, parent_id: Option<i64>, sort_order: Option<f64>) {
        let this = *self;
        spawn_local(async move {
            let patch = FolderPatch {
                parent_id: Some(parent_id),
                sort_order,
                ..Default::default()
            };
            match api::update_folder(id, &patch).await {
                Ok(_) => this.reload_tree(),
                Err(e) => this.error(format!("{e}")),
            }
        });
    }
}

// ── Tree helpers ────────────────────────────────────────────────────────────

pub fn find_feed(t: &Tree, id: i64) -> Option<&Feed> {
    fn walk(n: &[FolderNode], id: i64) -> Option<&Feed> {
        n.iter().find_map(|x| {
            x.feeds
                .iter()
                .find(|f| f.feed.id == id)
                .map(|f| &f.feed)
                .or_else(|| walk(&x.children, id))
        })
    }
    t.feeds
        .iter()
        .find(|f| f.feed.id == id)
        .map(|f| &f.feed)
        .or_else(|| walk(&t.folders, id))
}

pub fn find_folder(n: &[FolderNode], id: i64) -> Option<&FolderNode> {
    n.iter().find_map(|x| {
        if x.folder.id == id {
            Some(x)
        } else {
            find_folder(&x.children, id)
        }
    })
}

pub fn find_folder_mut(n: &mut [FolderNode], id: i64) -> Option<&mut FolderNode> {
    for x in n {
        if x.folder.id == id {
            return Some(x);
        }
        if let Some(f) = find_folder_mut(&mut x.children, id) {
            return Some(f);
        }
    }
    None
}

/// Does this folder subtree contain feeds, but none of `view`? Such folders
/// are hidden in that view; empty folders are shown everywhere.
fn folder_visible(n: &FolderNode, view: ViewType) -> bool {
    fn counts(n: &FolderNode, view: ViewType) -> (usize, usize) {
        let mut total = n.feeds.len();
        let mut matching = n.feeds.iter().filter(|f| f.feed.view_type == view).count();
        for c in &n.children {
            let (t, m) = counts(c, view);
            total += t;
            matching += m;
        }
        (total, matching)
    }
    let (total, matching) = counts(n, view);
    total == 0 || matching > 0
}

fn view_unread(n: &FolderNode, view: ViewType) -> i64 {
    n.feeds
        .iter()
        .filter(|f| f.feed.view_type == view)
        .map(|f| f.unread)
        .sum::<i64>()
        + n.children.iter().map(|c| view_unread(c, view)).sum::<i64>()
}

/// Options that shape the sidebar rows.
#[derive(Debug, Clone, Default)]
pub struct RowOpts {
    pub sort: SubscriptionSort,
    pub group_by_site: bool,
    /// Hide feeds/folders with nothing unread (only while "Unread" is on).
    pub hide_read: bool,
    pub pending_removal: HashSet<TreeKey>,
    pub collapsed_groups: HashSet<String>,
}

impl App {
    /// Same as `row_opts` without subscribing (for event handlers).
    pub fn row_opts_untracked(&self) -> RowOpts {
        untrack(|| self.row_opts())
    }

    /// Re-fetch a feed ignoring HTTP caches.
    pub fn refetch(&self, id: i64) {
        let this = *self;
        self.toast(t("Re-fetching…"));
        spawn_local(async move {
            match api::refetch(id).await {
                Ok(r) => {
                    match r.error {
                        Some(e) => this.error(tf!("Re-fetch failed: {e}", e = e)),
                        None if r.new_entries > 0 => {
                            this.toast(tf!("{n} new entries", n = r.new_entries))
                        }
                        None => this.toast(t("Feed is up to date")),
                    }
                    this.reload_tree();
                    this.reload_entries();
                }
                Err(e) => this.error(tf!("Re-fetch failed: {e}", e = e)),
            }
        });
    }

    pub fn row_opts(&self) -> RowOpts {
        let ui = self.ui.get();
        RowOpts {
            sort: ui.subscription_sort,
            group_by_site: ui.group_by_site,
            hide_read: ui.hide_read_subscriptions && self.unread_only.get(),
            pending_removal: self.pending_removal.get(),
            collapsed_groups: self.collapsed_groups.get(),
        }
    }
}

fn site_of(f: &Feed) -> String {
    crate::util::host(f.site_url.as_deref().unwrap_or(&f.url))
}

/// Flatten the tree into visible rows for `view`, honouring collapsed folders
/// and the sidebar options.
pub fn visible_rows(t: &Tree, view: ViewType, o: &RowOpts) -> Vec<TreeRow> {
    fn sort_feeds(feeds: &mut [&FeedWithCount], s: SubscriptionSort) {
        let name = |f: &FeedWithCount| f.feed.display_title().to_lowercase();
        match s {
            SubscriptionSort::Manual => {}
            SubscriptionSort::NameAsc => feeds.sort_by_key(|f| name(f)),
            SubscriptionSort::NameDesc => feeds.sort_by_key(|f| std::cmp::Reverse(name(f))),
            SubscriptionSort::UnreadDesc => {
                feeds.sort_by_key(|f| (std::cmp::Reverse(f.unread), name(f)))
            }
            SubscriptionSort::UnreadAsc => feeds.sort_by_key(|f| (f.unread, name(f))),
        }
    }
    fn sort_folders(folders: &mut [(&FolderNode, i64)], s: SubscriptionSort) {
        let name = |f: &FolderNode| f.folder.name.to_lowercase();
        match s {
            SubscriptionSort::Manual => {}
            SubscriptionSort::NameAsc => folders.sort_by_key(|(f, _)| name(f)),
            SubscriptionSort::NameDesc => folders.sort_by_key(|(f, _)| std::cmp::Reverse(name(f))),
            SubscriptionSort::UnreadDesc => {
                folders.sort_by_key(|(f, u)| (std::cmp::Reverse(*u), name(f)))
            }
            SubscriptionSort::UnreadAsc => folders.sort_by_key(|(f, u)| (*u, name(f))),
        }
    }
    fn feeds_level(
        parent: &str,
        feeds: &[FeedWithCount],
        view: ViewType,
        depth: usize,
        o: &RowOpts,
        out: &mut Vec<TreeRow>,
    ) {
        let mut list: Vec<&FeedWithCount> = feeds
            .iter()
            .filter(|f| {
                f.feed.view_type == view && !o.pending_removal.contains(&TreeKey::Feed(f.feed.id))
            })
            .filter(|f| !o.hide_read || f.unread > 0)
            .collect();
        sort_feeds(&mut list, o.sort);
        if !o.group_by_site {
            for f in list {
                out.push(TreeRow::Feed {
                    feed: Box::new(f.feed.clone()),
                    depth,
                    unread: f.unread,
                });
            }
            return;
        }
        // Group feeds sharing a site (2+), keeping first-appearance order.
        let mut order: Vec<String> = vec![];
        let mut by_site: HashMap<String, Vec<&FeedWithCount>> = HashMap::new();
        for f in list {
            let h = site_of(&f.feed);
            if !by_site.contains_key(&h) {
                order.push(h.clone());
            }
            by_site.entry(h).or_default().push(f);
        }
        for h in order {
            let group = &by_site[&h];
            if group.len() < 2 {
                let f = group[0];
                out.push(TreeRow::Feed {
                    feed: Box::new(f.feed.clone()),
                    depth,
                    unread: f.unread,
                });
                continue;
            }
            let id = format!("{parent}/{h}");
            let collapsed = o.collapsed_groups.contains(&id);
            out.push(TreeRow::Group {
                id: id.clone(),
                host: h.clone(),
                depth,
                unread: group.iter().map(|f| f.unread).sum(),
                count: group.len(),
                collapsed,
            });
            if !collapsed {
                for f in group {
                    out.push(TreeRow::Feed {
                        feed: Box::new(f.feed.clone()),
                        depth: depth + 1,
                        unread: f.unread,
                    });
                }
            }
        }
    }
    fn walk(
        nodes: &[FolderNode],
        view: ViewType,
        depth: usize,
        o: &RowOpts,
        out: &mut Vec<TreeRow>,
    ) {
        let mut folders: Vec<(&FolderNode, i64)> = nodes
            .iter()
            .filter(|n| {
                folder_visible(n, view)
                    && !o.pending_removal.contains(&TreeKey::Folder(n.folder.id))
            })
            .map(|n| (n, view_unread(n, view)))
            .filter(|(_, u)| !o.hide_read || *u > 0)
            .collect();
        sort_folders(&mut folders, o.sort);
        for (n, unread) in folders {
            let kids = n.children.iter().any(|c| folder_visible(c, view));
            let feeds = n.feeds.iter().any(|f| f.feed.view_type == view);
            out.push(TreeRow::Folder {
                folder: n.folder.clone(),
                depth,
                unread,
                has_children: kids || feeds,
            });
            if !n.folder.collapsed {
                walk(&n.children, view, depth + 1, o, out);
                feeds_level(&n.folder.id.to_string(), &n.feeds, view, depth + 1, o, out);
            }
        }
    }
    let mut out = vec![];
    walk(&t.folders, view, 0, o, &mut out);
    feeds_level("root", &t.feeds, view, 0, o, &mut out);
    out
}

/// Unread count per view (for the view switcher badges).
pub fn unread_by_view(t: &Tree) -> HashMap<ViewType, i64> {
    let mut m = HashMap::new();
    fn walk(n: &[FolderNode], m: &mut HashMap<ViewType, i64>) {
        for x in n {
            for f in &x.feeds {
                *m.entry(f.feed.view_type).or_default() += f.unread;
            }
            walk(&x.children, m);
        }
    }
    walk(&t.folders, &mut m);
    for f in &t.feeds {
        *m.entry(f.feed.view_type).or_default() += f.unread;
    }
    m
}

/// All folders as `(id, indented name)` for pickers.
pub fn folder_options(t: &Tree) -> Vec<(i64, String, usize)> {
    fn walk(n: &[FolderNode], depth: usize, out: &mut Vec<(i64, String, usize)>) {
        for x in n {
            out.push((x.folder.id, x.folder.name.clone(), depth));
            walk(&x.children, depth + 1, out);
        }
    }
    let mut out = vec![];
    walk(&t.folders, 0, &mut out);
    out
}

/// Search words as searched: trimmed, at most `MAX_SEARCH_CHARS`
/// characters, and `None` when there are none.
pub fn normalize_search(q: &str) -> Option<String> {
    let q = q.trim();
    (!q.is_empty()).then(|| q.chars().take(MAX_SEARCH_CHARS).collect())
}

/// Is `ancestor` the folder `id` or one of its ancestors?
pub fn is_within(t: &Tree, ancestor: i64, id: i64) -> bool {
    find_folder(&t.folders, ancestor)
        .is_some_and(|n| n.folder.id == id || find_folder(&n.children, id).is_some())
}

#[cfg(test)]
mod tests {
    use super::{Theme, normalize_search};

    #[test]
    fn search_words_are_trimmed_and_capped() {
        assert_eq!(normalize_search("  "), None);
        assert_eq!(
            normalize_search(" rust  async "),
            Some("rust  async".into())
        );
        let long = "é".repeat(lumen_types::MAX_SEARCH_CHARS + 9);
        assert_eq!(
            normalize_search(&long).map(|q| q.chars().count()),
            Some(lumen_types::MAX_SEARCH_CHARS)
        );
    }

    #[test]
    fn theme_button_changes_what_is_on_screen_every_click() {
        for system_dark in [false, true] {
            for start in [Theme::System, Theme::Light, Theme::Dark] {
                let mut t = start;
                for _ in 0..4 {
                    let next = t.toggled(system_dark);
                    assert_ne!(
                        next.is_dark(system_dark),
                        t.is_dark(system_dark),
                        "{start:?} on a {} device",
                        if system_dark { "dark" } else { "light" }
                    );
                    t = next;
                }
            }
        }
        // Dark device: system (dark) → light → system.
        assert_eq!(Theme::System.toggled(true), Theme::Light);
        assert_eq!(Theme::Light.toggled(true), Theme::System);
        assert_eq!(Theme::Dark.toggled(true), Theme::Light);
        // Light device: system (light) → dark → system.
        assert_eq!(Theme::System.toggled(false), Theme::Dark);
        assert_eq!(Theme::Dark.toggled(false), Theme::System);
    }
}
