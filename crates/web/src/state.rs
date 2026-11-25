//! Application state (one `App` in context) and the actions that change it.
//!
//! All local actions are optimistic: the UI updates immediately and the API
//! call happens in the background; failures roll back and show a toast.

use std::collections::{HashMap, HashSet};

use leptos::{prelude::*, task::spawn_local};
use lumen_types::*;

use crate::api;

/// What the timeline is showing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Source {
    All,
    Feed(i64),
    Folder(i64),
    Starred,
    ReadLater,
    History,
    Search(String),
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
}

#[derive(Clone)]
pub struct Toast {
    pub id: u64,
    pub text: String,
    pub action: Option<(String, Callback<()>)>,
    pub error: bool,
}

/// Right-click menu target and position.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MenuState {
    pub target: TreeKey,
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
}

impl TreeRow {
    pub fn key(&self) -> TreeKey {
        match self {
            TreeRow::Folder { folder, .. } => TreeKey::Folder(folder.id),
            TreeRow::Feed { feed, .. } => TreeKey::Feed(feed.id),
        }
    }
}

#[derive(Clone, Copy)]
pub struct App {
    pub tree: RwSignal<Tree>,
    pub view: RwSignal<ViewType>,
    pub source: RwSignal<Source>,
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
    pub theme: RwSignal<Theme>,
    pub connected: RwSignal<bool>,
    next_toast: StoredValue<u64>,
    tree_refresh_queued: StoredValue<bool>,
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
            theme: RwSignal::new(crate::util::load_pref("theme").map_or(Theme::System, |t| {
                match t.as_str() {
                    "light" => Theme::Light,
                    "dark" => Theme::Dark,
                    _ => Theme::System,
                }
            })),
            connected: RwSignal::new(true),
            next_toast: StoredValue::new(0),
            tree_refresh_queued: StoredValue::new(false),
        }
    }

    // ── Toasts ──────────────────────────────────────────────────────────────

    pub fn toast(&self, text: impl Into<String>) {
        self.push_toast(text.into(), None, false);
    }

    pub fn error(&self, text: impl Into<String>) {
        self.push_toast(text.into(), None, true);
    }

    pub fn toast_undo(&self, text: impl Into<String>, undo: impl Fn() + Send + Sync + 'static) {
        self.push_toast(
            text.into(),
            Some(("Undo".into(), Callback::new(move |_| undo()))),
            false,
        );
    }

    fn push_toast(&self, text: String, action: Option<(String, Callback<()>)>, error: bool) {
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

    pub fn reload_tree(&self) {
        let this = *self;
        spawn_local(async move {
            match api::tree().await {
                Ok(t) => {
                    this.tree.set(t);
                    this.connected.set(true);
                }
                Err(e) => {
                    this.connected.set(e.status != 0);
                    this.error(format!("Couldn't load subscriptions: {e}"));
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
                this.error(format!("Couldn't save folder state: {e}"));
            }
        });
    }

    /// Collapse or expand every folder (only those not already in that state).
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

    fn query(&self, cursor: Option<String>) -> EntryQuery {
        let view = self.view.get_untracked();
        let unread = self.unread_only.get_untracked();
        let base_filter = if unread { Filter::Unread } else { Filter::All };
        let mut q = EntryQuery {
            cursor,
            limit: Some(60),
            filter: base_filter,
            ..Default::default()
        };
        match self.source.get_untracked() {
            Source::All => q.view = Some(view),
            Source::Feed(id) => q.feed_id = Some(id),
            Source::Folder(id) => {
                q.folder_id = Some(id);
                q.view = Some(view);
            }
            Source::Starred => q.filter = Filter::Starred,
            Source::ReadLater => q.filter = Filter::ReadLater,
            Source::History => q.filter = Filter::History,
            Source::Search(_) => {}
        }
        q
    }

    /// Reset and load the first page for the current source/view/filter.
    pub fn reload_entries(&self) {
        self.list_gen.update(|g| *g += 1);
        self.pending_new.set(0);
        self.cursor.set(None);
        self.loading.set(true);
        let generation = self.list_gen.get_untracked();
        let this = *self;
        spawn_local(async move {
            let result = match this.source.get_untracked() {
                Source::Search(q) => api::search(&q).await.map(|hits| {
                    let snippets = hits
                        .iter()
                        .map(|h| (h.entry.id, h.snippet.clone()))
                        .collect();
                    this.snippets.set(snippets);
                    EntryPage {
                        entries: hits.into_iter().map(|h| h.entry).collect(),
                        next_cursor: None,
                    }
                }),
                _ => api::entries(&this.query(None)).await,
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
                    this.error(format!("Couldn't load entries: {e}"));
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
                Err(e) => this.error(format!("Couldn't load more: {e}")),
            }
        });
    }

    pub fn select_source(&self, s: Source) {
        if self.source.get_untracked() != s {
            self.source.set(s);
            self.selected.set(None);
        }
        self.reload_entries();
    }

    pub fn set_view(&self, v: ViewType) {
        if self.view.get_untracked() == v {
            return;
        }
        self.view.set(v);
        // Feed/folder selections belong to the previous view's sidebar.
        if matches!(
            self.source.get_untracked(),
            Source::Feed(_) | Source::Folder(_)
        ) {
            self.source.set(Source::All);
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
                this.error(format!("Couldn't update entry: {e}"));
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
                this.error(format!("Couldn't star entry: {e}"));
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
            self.toast("Saved for later");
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
                this.error(format!("Couldn't update entry: {e}"));
            }
        });
    }

    /// Select an entry: show it, fetch its body (cached), mark it read and
    /// prefetch the next one.
    pub fn open_entry(&self, id: i64) {
        self.selected.set(Some(id));
        self.ensure_cached(id);
        self.set_read(id, true);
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
            match api::entry(id).await {
                Ok(e) => this.cache.update(|c| {
                    // Keep the cache bounded.
                    if c.len() > 300 {
                        c.clear();
                    }
                    c.insert(id, e);
                }),
                Err(e) => this.error(format!("Couldn't load entry: {e}")),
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
            Some(i) => (i as i64 + delta).clamp(0, list_len - 1),
            None => 0,
        } as usize;
        if let Some(id) = self.entries.with_untracked(|l| l.get(next).map(|e| e.id)) {
            self.open_entry(id);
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
        let Some(scope) = self.current_scope() else {
            self.toast("Nothing to mark here");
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
                Ok(r) if r.ids.is_empty() => this.toast("Already all read"),
                Ok(r) => {
                    this.reload_tree();
                    let ids = r.ids.clone();
                    let n = ids.len();
                    this.toast_undo(format!("Marked {n} as read"), move || {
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
                                Err(e) => this.error(format!("Undo failed: {e}")),
                            }
                        });
                    });
                }
                Err(e) => {
                    this.entries.set(before);
                    this.error(format!("Couldn't mark as read: {e}"));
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
                        this.toast_undo(format!("Marked {n} as read"), move || {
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
                Err(e) => this.error(format!("Couldn't mark as read: {e}")),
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
                        "Refreshing 1 feed…".into()
                    } else {
                        format!("Refreshing {n} feeds…")
                    });
                }
                Err(e) => this.error(format!("Couldn't refresh: {e}")),
            }
        });
    }

    /// Show entries that arrived since the list was loaded.
    pub fn show_new(&self) {
        self.reload_entries();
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
                Err(e) => this.error(format!("Couldn't move feed: {e}")),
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

/// Flatten the tree into visible rows for `view`, honouring collapsed folders.
pub fn visible_rows(t: &Tree, view: ViewType) -> Vec<TreeRow> {
    fn walk(nodes: &[FolderNode], view: ViewType, depth: usize, out: &mut Vec<TreeRow>) {
        for n in nodes.iter().filter(|n| folder_visible(n, view)) {
            let kids: Vec<&FolderNode> = n
                .children
                .iter()
                .filter(|c| folder_visible(c, view))
                .collect();
            let feeds: Vec<&FeedWithCount> = n
                .feeds
                .iter()
                .filter(|f| f.feed.view_type == view)
                .collect();
            out.push(TreeRow::Folder {
                folder: n.folder.clone(),
                depth,
                unread: view_unread(n, view),
                has_children: !kids.is_empty() || !feeds.is_empty(),
            });
            if !n.folder.collapsed {
                walk(&n.children, view, depth + 1, out);
                for f in feeds {
                    out.push(TreeRow::Feed {
                        feed: Box::new(f.feed.clone()),
                        depth: depth + 1,
                        unread: f.unread,
                    });
                }
            }
        }
    }
    let mut out = vec![];
    walk(&t.folders, view, 0, &mut out);
    for f in t.feeds.iter().filter(|f| f.feed.view_type == view) {
        out.push(TreeRow::Feed {
            feed: Box::new(f.feed.clone()),
            depth: 0,
            unread: f.unread,
        });
    }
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

/// Is `ancestor` the folder `id` or one of its ancestors?
pub fn is_within(t: &Tree, ancestor: i64, id: i64) -> bool {
    find_folder(&t.folders, ancestor)
        .is_some_and(|n| n.folder.id == id || find_folder(&n.children, id).is_some())
}
