//! Left pane: view switcher, collections and the nested subscription tree
//! (expand/collapse, unread roll-ups, inline rename, drag and drop).

use leptos::{prelude::*, task::spawn_local};
use lumen_types::*;

use crate::{
    api,
    i18n::t,
    icons::{I, Icon, view_icon},
    state::{
        App, MenuState, Modal, Pane, Source, TreeKey, TreeRow, app, unread_by_view, visible_rows,
    },
    tf,
};

#[derive(Debug, Clone, Copy, PartialEq)]
enum Zone {
    Before,
    Into,
    After,
}

#[component]
pub fn Sidebar() -> impl IntoView {
    let app = app();
    let rows = Memo::new(move |_| {
        let opts = app.row_opts();
        app.tree.with(|t| visible_rows(t, app.view.get(), &opts))
    });
    let by_view = Memo::new(move |_| app.tree.with(unread_by_view));
    // Drag state lives here (dataTransfer isn't readable during dragover).
    let dragging: RwSignal<Vec<TreeKey>> = RwSignal::new(vec![]);
    let drop_hint: RwSignal<Option<(TreeKey, Zone)>> = RwSignal::new(None);

    let new_folder = move |_| {
        spawn_local(async move {
            match api::create_folder(&NewFolder {
                name: t("New folder"),
                ..Default::default()
            })
            .await
            {
                Ok(f) => {
                    app.reload_tree();
                    app.renaming.set(Some(TreeKey::Folder(f.id)));
                }
                Err(e) => app.error(tf!("Couldn't create folder: {error}", error = e)),
            }
        });
    };

    view! {
        <nav class="sidebar" aria-label=t("Subscriptions") on:click=move |_| app.focus.set(Pane::Sidebar)>
            <header class="sidebar-head">
                <div class="brand"><span class="brand-mark" aria-hidden="true"></span>"Lumen"</div>
                <div class="head-actions">
                    <button class="icon-btn" title=t("Search and commands (⌘K)") aria-label=t("Search and commands")
                        on:click=move |_| app.modal.set(Modal::Palette)>
                        <Icon i=I::Search />
                    </button>
                    <button class="icon-btn" title=t("Add feed (⌘N)") aria-label=t("Add feed")
                        on:click=move |_| app.modal.set(Modal::AddFeed)>
                        <Icon i=I::Plus />
                    </button>
                </div>
            </header>

            <div class="views" role="tablist" aria-label=t("Views")
                style=move || format!("grid-template-columns:repeat({}, 1fr)", app.ui.with(|u| u.visible_views().len()))>
                {move || app.ui.with(|u| u.visible_views()).into_iter().enumerate().map(|(i, v)| {
                    let count = move || by_view.with(|m| m.get(&v).copied().unwrap_or(0));
                    view! {
                        <button role="tab" class="view-tab"
                            class:active=move || app.view.get() == v
                            aria-selected=move || (app.view.get() == v).to_string()
                            title=format!("{} ({})", t(v.label()), i + 1)
                            on:click=move |_| app.set_view(v)>
                            <Icon i=view_icon(v) />
                            <Show when=move || { count() > 0 }>
                                <span class="dot" aria-label=move || tf!("{count} unread", count = count())></span>
                            </Show>
                        </button>
                    }
                }).collect_view()}
            </div>
            <div class="view-name">{move || t(app.view.get().label())}</div>

            <ul class="collections" role="list">
                <CollectionItem label=t("All") icon=I::Layers source=Source::All
                    count=Signal::derive(move || by_view.with(|m| m.get(&app.view.get()).copied().unwrap_or(0))) />
                <CollectionItem label=t("Starred") icon=I::Star source=Source::Starred count=Signal::derive(|| 0) />
                <CollectionItem label=t("Read later") icon=I::Bookmark source=Source::ReadLater count=Signal::derive(|| 0) />
                <CollectionItem label=t("History") icon=I::History source=Source::History count=Signal::derive(|| 0) />
                <CollectionItem label=t("Everything") icon=I::Inbox source=Source::Everything
                    count=Signal::derive(move || app.tree.with(|t| t.total_unread)) />
            </ul>

            <div class="section-head">
                <span>{t("Subscriptions")}</span>
                <div class="head-actions">
                    <button class="icon-btn small" title=t("New folder") aria-label=t("New folder") on:click=new_folder>
                        <Icon i=I::Folder size=16 />
                    </button>
                    // Opens every folder, and closes them all on the next
                    // press: the icon and label name the next action.
                    {move || {
                        let expand = app.any_folder(true);
                        let (label, title) = if expand {
                            (t("Expand all folders"), t("Expand all folders (Shift+E)"))
                        } else {
                            (t("Collapse all folders"), t("Collapse all folders (Shift+C)"))
                        };
                        view! {
                            <button class="icon-btn small fold-all" title=title aria-label=label
                                data-next=if expand { "expand" } else { "collapse" }
                                disabled=move || app.tree.with(|t| t.folders.is_empty())
                                on:click=move |_| app.set_all_collapsed(!expand)>
                                <Icon i=if expand { I::Unfold } else { I::Fold } size=16 />
                            </button>
                        }
                    }}
                </div>
            </div>

            <ul class="tree" role="tree" aria-label=t("Feeds and folders")>
                <For
                    each=move || rows.get()
                    key=|row| format!("{row:?}")
                    children=move |row| match row {
                        TreeRow::Group { .. } => view! { <GroupRow row=row /> }.into_any(),
                        row => view! { <TreeItem row=row dragging=dragging drop_hint=drop_hint /> }.into_any(),
                    }
                />
            </ul>
            <Show when=move || rows.with(|r| r.is_empty()) && app.tree.with(|t| t.folders.is_empty() && t.feeds.is_empty())>
                <div class="empty-hint">
                    <p>{t("No subscriptions yet.")}</p>
                    <p><kbd>"⌘K"</kbd>{t(" or ")}<button class="link" on:click=move |_| app.modal.set(Modal::AddFeed)>{t("add a feed")}</button>
                    {t(", or ")}<button class="link" on:click=move |_| app.modal.set(Modal::Data)>{t("import OPML")}</button>"."</p>
                </div>
            </Show>
            <div class="root-drop"
                class:active=move || drop_hint.get().is_none() && !dragging.with(|d| d.is_empty())
                on:dragover=move |ev| { ev.prevent_default(); drop_hint.set(None); }
                on:drop=move |ev| {
                    ev.prevent_default();
                    for k in dragging.get_untracked() {
                        match k {
                            TreeKey::Feed(id) => app.move_feed(id, None, None),
                            TreeKey::Folder(id) => app.move_folder(id, None, None),
                        }
                    }
                    dragging.set(vec![]);
                }>
                {t("Drop here to move to the top level")}
            </div>
        </nav>
    }
}

#[component]
fn CollectionItem(label: String, icon: I, source: Source, count: Signal<i64>) -> impl IntoView {
    let app = app();
    let s1 = source.clone();
    let s2 = source.clone();
    view! {
        <li>
            <button class="row collection" class:selected=move || app.source.with(|s| *s == s1)
                on:click=move |ev| { ev.stop_propagation(); app.select_source(s2.clone()); app.focus.set(Pane::List); }>
                <Icon i=icon size=16 />
                <span class="row-label">{label}</span>
                <Show when=move || { count.get() > 0 }>
                    <span class="count">{move || count.get()}</span>
                </Show>
            </button>
        </li>
    }
}

#[component]
fn TreeItem(
    row: TreeRow,
    dragging: RwSignal<Vec<TreeKey>>,
    drop_hint: RwSignal<Option<(TreeKey, Zone)>>,
) -> impl IntoView {
    let app = app();
    let key = row.key().expect("TreeItem renders feeds and folders only");
    let (depth, unread) = match &row {
        TreeRow::Folder { depth, unread, .. }
        | TreeRow::Feed { depth, unread, .. }
        | TreeRow::Group { depth, unread, .. } => (*depth, *unread),
    };
    let show_counts = move || app.ui.with(|u| u.show_unread_counts);
    let (folder_icon, folder_color) = match &row {
        TreeRow::Folder { folder, .. } => (folder.icon.clone(), folder.color.clone()),
        _ => (None, None),
    };
    let is_folder = matches!(row, TreeRow::Folder { .. });
    let (label, collapsed, has_children, error, icon_url) = match &row {
        TreeRow::Folder {
            folder,
            has_children,
            ..
        } => (
            folder.name.clone(),
            folder.collapsed,
            *has_children,
            None,
            None,
        ),
        TreeRow::Feed { feed, .. } => (
            feed.display_title().to_string(),
            false,
            false,
            feed.last_error
                .clone()
                .filter(|_| feed.error_count > 0)
                .map(|e| match feed.error_since {
                    Some(since) => tf!(
                        "Failing since {time} ago: {error}",
                        time = crate::util::relative_time(since),
                        error = e
                    ),
                    None => tf!("Last refresh failed: {error}", error = e),
                }),
            feed.site_url
                .as_deref()
                .map(|s| format!("{}/favicon.ico", s.trim_end_matches('/'))),
        ),
        TreeRow::Group { .. } => unreachable!(),
    };
    let source = match key {
        TreeKey::Folder(id) => Source::Folder(id),
        TreeKey::Feed(id) => Source::Feed(id),
    };
    let src_check = source.clone();
    let selected = Memo::new(move |_| app.source.with(|s| *s == src_check));
    let cursor = move || app.tree_cursor.get() == Some(key);
    let multi = move || app.tree_selection.with(|s| s.contains(&key));
    let hint = move || drop_hint.get().filter(|(k, _)| *k == key).map(|(_, z)| z);

    let on_click = move |ev: web_sys::MouseEvent| {
        if ev.meta_key() || ev.ctrl_key() {
            app.tree_selection.update(|s| {
                if !s.remove(&key) {
                    s.insert(key);
                }
            });
            return;
        }
        ev.stop_propagation();
        app.tree_selection.update(|s| s.clear());
        app.tree_cursor.set(Some(key));
        app.select_source(source.clone());
        // On phones, picking a feed shows its list.
        app.focus.set(Pane::List);
    };

    let on_dragstart = move |ev: web_sys::DragEvent| {
        let keys = app.tree_selection.with_untracked(|s| {
            if s.contains(&key) && s.len() > 1 {
                s.iter().copied().collect()
            } else {
                vec![key]
            }
        });
        if let Some(dt) = ev.data_transfer() {
            let _ = dt.set_data("text/plain", &label_for_drag(&keys));
            dt.set_effect_allowed("move");
        }
        dragging.set(keys);
    };

    let on_dragover = move |ev: web_sys::DragEvent| {
        if dragging.with_untracked(|d| d.is_empty() || d.contains(&key)) {
            return;
        }
        ev.prevent_default();
        let zone = zone_for(&ev, is_folder);
        if drop_hint.get_untracked() != Some((key, zone)) {
            drop_hint.set(Some((key, zone)));
        }
    };

    let on_drop = move |ev: web_sys::DragEvent| {
        ev.prevent_default();
        let zone = zone_for(&ev, is_folder);
        let items = dragging.get_untracked();
        dragging.set(vec![]);
        drop_hint.set(None);
        app.tree_selection.update(|s| s.clear());
        perform_drop(app, &items, key, zone);
    };

    let on_contextmenu = move |ev: web_sys::MouseEvent| {
        ev.prevent_default();
        app.menu.set(Some(MenuState {
            target: key,
            x: ev.client_x() as f64,
            y: ev.client_y() as f64,
        }));
    };

    let toggle = move |ev: web_sys::MouseEvent| {
        ev.stop_propagation();
        if let TreeKey::Folder(id) = key {
            app.toggle_folder(id);
        }
    };

    let label_clone = label.clone();
    view! {
        <li role="treeitem"
            aria-expanded=is_folder.then(|| (!collapsed).to_string())
            aria-selected=move || selected.get().to_string()
            class="tree-item"
            class:drop-before=move || hint() == Some(Zone::Before)
            class:drop-after=move || hint() == Some(Zone::After)
            class:drop-into=move || hint() == Some(Zone::Into)>
            <div class="row" draggable="true"
                class:selected=move || selected.get()
                class:cursor=cursor
                class:multi=multi
                class:has-unread=(unread > 0)
                class:errored=error.is_some()
                style:padding-left=format!("{}px", 10 + depth * 14)
                title=error.clone()
                on:click=on_click
                on:dblclick=move |_| app.renaming.set(Some(key))
                on:contextmenu=on_contextmenu
                on:dragstart=on_dragstart
                on:dragover=on_dragover
                on:dragleave=move |_| if drop_hint.get_untracked().is_some_and(|(k, _)| k == key) { drop_hint.set(None) }
                on:dragend=move |_| { dragging.set(vec![]); drop_hint.set(None); }
                on:drop=on_drop>
                {if is_folder {
                    view! {
                        <button class="chevron" class:open=!collapsed class:hidden=!has_children
                            aria-label=if collapsed { t("Expand") } else { t("Collapse") }
                            tabindex="-1" on:click=toggle>
                            <Icon i=I::Chevron size=14 />
                        </button>
                        {match folder_icon.clone() {
                            Some(emoji) => view! { <span class="folder-emoji" aria-hidden="true">{emoji}</span> }.into_any(),
                            None => view! {
                                <span class="folder-glyph" style:color=folder_color.clone()>
                                    <Icon i=if collapsed { I::Folder } else { I::FolderOpen } size=16 />
                                </span>
                            }.into_any(),
                        }}
                    }.into_any()
                } else {
                    view! { <FeedIcon url=icon_url /> }.into_any()
                }}
                {move || if app.renaming.get() == Some(key) {
                    view! { <RenameInput target=key initial=label_clone.clone() /> }.into_any()
                } else {
                    view! { <span class="row-label">{label_clone.clone()}</span> }.into_any()
                }}
                {error.is_some().then(|| view! { <span class="err-dot" aria-label=t("Refresh failing")></span> })}
                {move || (unread > 0 && show_counts()).then(|| view! { <span class="count">{unread}</span> })}
            </div>
        </li>
    }
    // `aria-level` has no typed attribute in Leptos.
    .add_any_attr(leptos::tachys::html::attribute::custom::custom_attribute(
        "aria-level",
        (depth + 1).to_string(),
    ))
}

/// A virtual "same website" group inside a folder (`group_by_site`).
#[component]
fn GroupRow(row: TreeRow) -> impl IntoView {
    let app = app();
    let TreeRow::Group {
        id,
        host,
        depth,
        unread,
        count,
        collapsed,
    } = row
    else {
        unreachable!()
    };
    let id2 = id.clone();
    let title = tf!("{count} feeds from {host}", count = count, host = host);
    view! {
        <li role="treeitem" class="tree-item" aria-expanded=(!collapsed).to_string()>
            <div class="row group-row" style:padding-left=format!("{}px", 10 + depth * 14)
                title=title
                on:click=move |ev| {
                    ev.stop_propagation();
                    let id = id2.clone();
                    app.collapsed_groups.update(|g| { if !g.remove(&id) { g.insert(id); } });
                }>
                <span class="chevron" class:open=!collapsed><Icon i=I::Chevron size=14 /></span>
                <Icon i=I::Layers size=15 />
                <span class="row-label">{host}</span>
                {move || (unread > 0 && app.ui.with(|u| u.show_unread_counts)).then(|| view! { <span class="count">{unread}</span> })}
            </div>
        </li>
    }
    // `aria-level` has no typed attribute in Leptos.
    .add_any_attr(leptos::tachys::html::attribute::custom::custom_attribute(
        "aria-level",
        (depth + 1).to_string(),
    ))
}

/// Site favicon with a neutral fallback glyph when it fails to load.
#[component]
fn FeedIcon(url: Option<String>) -> impl IntoView {
    let app = app();
    let failed = RwSignal::new(url.is_none());
    let src = url
        .map(|u| crate::util::proxied(&u, app.proxy_images.get_untracked()))
        .unwrap_or_default();
    view! {
        <span class="feed-icon">
            <Show when=move || !failed.get() fallback=|| view! { <Icon i=I::Rss size=14 /> }>
                <img src=src.clone() alt="" loading="lazy" width="16" height="16" on:error=move |_| failed.set(true) />
            </Show>
        </span>
    }
}

#[component]
fn RenameInput(target: TreeKey, initial: String) -> impl IntoView {
    let app = app();
    let input = NodeRef::<leptos::html::Input>::new();
    Effect::new(move |_| {
        if let Some(el) = input.get() {
            let _ = el.focus();
            el.select();
        }
    });
    let done = StoredValue::new(false);
    // Enter commits and unmounts this input; the browser then fires `blur` on
    // the detached element, so every read here must tolerate disposal.
    let commit = move || {
        if done.try_get_value() != Some(false) {
            return;
        }
        done.set_value(true);
        let value = input
            .try_get_untracked()
            .flatten()
            .map(|i| i.value())
            .unwrap_or_default()
            .trim()
            .to_string();
        app.renaming.set(None);
        spawn_local(async move {
            let result = match target {
                TreeKey::Folder(id) if !value.is_empty() => api::update_folder(
                    id,
                    &FolderPatch {
                        name: Some(value),
                        ..Default::default()
                    },
                )
                .await
                .map(|_| ()),
                TreeKey::Feed(id) => api::update_feed(
                    id,
                    // An empty name clears the custom title (back to the feed's own title).
                    &FeedPatch {
                        custom_title: Some((!value.is_empty()).then_some(value)),
                        ..Default::default()
                    },
                )
                .await
                .map(|_| ()),
                _ => Ok(()),
            };
            match result {
                Ok(()) => app.reload_tree(),
                Err(e) => app.error(tf!("Couldn't rename: {error}", error = e)),
            }
        });
    };
    view! {
        <input class="rename" node_ref=input value=initial aria-label=t("New name")
            on:click=|ev| ev.stop_propagation()
            on:keydown=move |ev| match ev.key().as_str() {
                "Enter" => commit(),
                "Escape" => { done.try_set_value(true); app.renaming.set(None); }
                _ => {}
            }
            on:blur=move |_| commit() />
    }
}

fn label_for_drag(keys: &[TreeKey]) -> String {
    keys.iter()
        .map(|k| match k {
            TreeKey::Folder(id) => format!("folder:{id}"),
            TreeKey::Feed(id) => format!("feed:{id}"),
        })
        .collect::<Vec<_>>()
        .join(",")
}

/// Top quarter → before, bottom quarter → after, middle → into (folders only).
fn zone_for(ev: &web_sys::DragEvent, is_folder: bool) -> Zone {
    use wasm_bindgen::JsCast;
    let Some(el) = ev
        .current_target()
        .and_then(|t| t.dyn_into::<web_sys::Element>().ok())
    else {
        return Zone::Into;
    };
    let r = el.get_bounding_client_rect();
    let y = (ev.client_y() as f64 - r.top()) / r.height().max(1.0);
    match (is_folder, y) {
        (true, y) if y < 0.25 => Zone::Before,
        (true, y) if y > 0.75 => Zone::After,
        (true, _) => Zone::Into,
        (false, y) if y < 0.5 => Zone::Before,
        (false, _) => Zone::After,
    }
}

/// Where a drop lands: (new parent folder, sort order).
fn perform_drop(app: App, items: &[TreeKey], target: TreeKey, zone: Zone) {
    let tree = app.tree.get_untracked();
    // Parent folder and siblings of the drop target.
    let (target_parent, target_sort) = match target {
        TreeKey::Folder(id) => {
            let f = crate::state::find_folder(&tree.folders, id).map(|n| n.folder.clone());
            (
                f.as_ref().and_then(|f| f.parent_id),
                f.map(|f| f.sort_order).unwrap_or(0.0),
            )
        }
        TreeKey::Feed(id) => {
            let f = crate::state::find_feed(&tree, id).cloned();
            (
                f.as_ref().and_then(|f| f.folder_id),
                f.map(|f| f.sort_order).unwrap_or(0.0),
            )
        }
    };
    for (i, item) in items.iter().enumerate() {
        // Slight offsets keep multi-item drops in their original order.
        let offset = i as f64 * 0.001;
        match (*item, zone, target) {
            // Into a folder.
            (TreeKey::Feed(id), Zone::Into, TreeKey::Folder(fid)) => {
                app.move_feed(id, Some(fid), None)
            }
            (TreeKey::Folder(id), Zone::Into, TreeKey::Folder(fid)) => {
                if tree_contains(&tree, id, fid) {
                    app.error(t("A folder can't be moved into itself or its sub-folders"));
                } else {
                    app.move_folder(id, Some(fid), None)
                }
            }
            // Reorder among siblings of the same kind.
            (TreeKey::Feed(id), z, TreeKey::Feed(_)) => {
                let sort = neighbour_sort(
                    &feed_siblings(&tree, target_parent),
                    target_sort,
                    z == Zone::Before,
                );
                app.move_feed(id, target_parent, Some(sort + offset));
            }
            (TreeKey::Folder(id), z, TreeKey::Folder(_)) => {
                if target_parent.is_some_and(|p| tree_contains(&tree, id, p)) {
                    app.error(t("A folder can't be moved into itself or its sub-folders"));
                    continue;
                }
                let sort = neighbour_sort(
                    &folder_siblings(&tree, target_parent),
                    target_sort,
                    z == Zone::Before,
                );
                app.move_folder(id, target_parent, Some(sort + offset));
            }
            // Mixed kinds: move into the target's parent, appended.
            (TreeKey::Feed(id), _, TreeKey::Folder(_)) => app.move_feed(id, target_parent, None),
            (TreeKey::Folder(id), _, TreeKey::Feed(_)) => {
                if target_parent.is_some_and(|p| tree_contains(&tree, id, p)) {
                    app.error(t("A folder can't be moved into itself or its sub-folders"));
                } else {
                    app.move_folder(id, target_parent, None)
                }
            }
        }
    }
}

fn tree_contains(t: &Tree, ancestor: i64, id: i64) -> bool {
    crate::state::is_within(t, ancestor, id)
}

fn feed_siblings(t: &Tree, parent: Option<i64>) -> Vec<f64> {
    let list: Vec<f64> = match parent {
        None => t.feeds.iter().map(|f| f.feed.sort_order).collect(),
        Some(p) => crate::state::find_folder(&t.folders, p)
            .map(|n| n.feeds.iter().map(|f| f.feed.sort_order).collect())
            .unwrap_or_default(),
    };
    sorted(list)
}

fn folder_siblings(t: &Tree, parent: Option<i64>) -> Vec<f64> {
    let list: Vec<f64> = match parent {
        None => t.folders.iter().map(|f| f.folder.sort_order).collect(),
        Some(p) => crate::state::find_folder(&t.folders, p)
            .map(|n| n.children.iter().map(|f| f.folder.sort_order).collect())
            .unwrap_or_default(),
    };
    sorted(list)
}

fn sorted(mut v: Vec<f64>) -> Vec<f64> {
    v.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    v
}

/// A sort value between the target and its neighbour on the chosen side.
fn neighbour_sort(siblings: &[f64], target: f64, before: bool) -> f64 {
    let pos = siblings
        .iter()
        .position(|s| (*s - target).abs() < f64::EPSILON);
    match (pos, before) {
        (Some(i), true) if i > 0 => (siblings[i - 1] + target) / 2.0,
        (Some(i), false) if i + 1 < siblings.len() => (target + siblings[i + 1]) / 2.0,
        (_, true) => target - 1.0,
        (_, false) => target + 1.0,
    }
}

#[cfg(test)]
mod tests {
    use super::neighbour_sort;

    #[test]
    fn sort_values_land_between_neighbours() {
        let s = [1.0, 2.0, 3.0];
        assert_eq!(neighbour_sort(&s, 2.0, true), 1.5);
        assert_eq!(neighbour_sort(&s, 2.0, false), 2.5);
        assert_eq!(neighbour_sort(&s, 1.0, true), 0.0);
        assert_eq!(neighbour_sort(&s, 3.0, false), 4.0);
    }
}
