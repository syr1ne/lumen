//! Context menus, toasts, the shortcut sheet and the data (OPML) panel.

use std::collections::HashSet;

use leptos::{prelude::*, task::spawn_local};
use lumen_types::*;
use wasm_bindgen::JsCast;

use crate::{
    api,
    components::settings::ShortcutList,
    i18n::t,
    icons::{I, Icon},
    state::{App, Modal, Source, TreeKey, app},
    tf,
    util::{copy_to_clipboard, open_in_new_tab},
};

fn menu_pos(x: f64, y: f64, h: f64) -> (f64, f64) {
    let (vw, vh) = crate::util::viewport();
    (x.min(vw - 250.0).max(8.0), y.min(vh - h).max(8.0))
}

#[component]
fn MenuItem(
    icon: I,
    label: String,
    #[prop(optional, into)] keys: String,
    #[prop(optional)] danger: bool,
    on: Callback<()>,
) -> impl IntoView {
    view! {
        <button role="menuitem" class="menu-item" class:danger=danger on:click=move |_| on.run(())>
            <Icon i=icon size=16 /><span class="menu-label">{label}</span>
            {(!keys.is_empty()).then(|| view! { <kbd class="menu-kbd">{keys.clone()}</kbd> })}
        </button>
    }
}

// ── Sidebar context menu ────────────────────────────────────────────────────

/// A menu action on a tree item that closes the menu first.
fn act(app: App, k: TreeKey, f: fn(App, TreeKey)) -> Callback<()> {
    Callback::new(move |_| {
        app.menu.set(None);
        f(app, k);
    })
}

#[component]
pub fn ContextMenu() -> impl IntoView {
    let app = app();
    let confirm: RwSignal<Option<&'static str>> = RwSignal::new(None);
    Effect::new(move |_| {
        app.menu.track();
        confirm.set(None);
    });
    let close = move || app.menu.set(None);

    view! {
        <Show when=move || app.menu.with(|m| m.is_some())>
            <div class="menu-backdrop" on:click=move |_| close() on:contextmenu=move |ev| { ev.prevent_default(); close(); }></div>
            {move || app.menu.get().map(|m| {
                let target = m.target;
                // Feed menus grow with the number of lists.
                let lists = app.collections.with_untracked(|c| c.lists.len()) as f64;
                let (x, y) = menu_pos(m.x, m.y, 520.0 + 32.0 * lists);
                let selection: Vec<TreeKey> = app.tree_selection.with(|s| {
                    if s.len() > 1 && s.contains(&target) { s.iter().copied().collect() } else { vec![] }
                });
                let items = if !selection.is_empty() {
                    // Several items selected: bulk actions.
                    let n = selection.len();
                    let sel_move = selection.clone();
                    let sel_read = selection.clone();
                    let feeds: Vec<i64> = selection.iter().filter_map(|k| if let TreeKey::Feed(id) = k { Some(*id) } else { None }).collect();
                    let nf = feeds.len();
                    view! {
                        <div class="menu-title">{tf!("{n} selected", n = n)}</div>
                        <MenuItem icon=I::FolderOpen label=t("Move to…") on=Callback::new(move |_| { app.menu.set(None); app.ask_move(sel_move.clone()); }) />
                        <MenuItem icon=I::Check label=t("Mark all as read") on=Callback::new(move |_| {
                            app.menu.set(None);
                            for k in sel_read.clone() { app.mark_folder_or_feed_read(k); }
                        }) />
                        {(nf > 0).then(|| view! {
                            <div class="menu-sep"></div>
                            <MenuItem icon=I::Trash label=if nf == 1 { t("Unsubscribe from 1 feed") } else { tf!("Unsubscribe from {n} feeds", n = nf) } danger=true on=Callback::new(move |_| {
                                app.menu.set(None);
                                app.tree_selection.update(|s| s.clear());
                                for id in feeds.clone() { app.unsubscribe(id); }
                            }) />
                        })}
                    }.into_any()
                } else {
                    match target {
                        TreeKey::Folder(id) => view! {
                            <MenuItem icon=I::Check label=t("Mark all as read") on=act(app, target, |a, k| a.mark_folder_or_feed_read(k)) />
                            <MenuItem icon=I::Refresh label=t("Refresh") on=act(app, target, |a, k| if let TreeKey::Folder(id) = k { a.refresh(None, Some(id)) }) />
                            <MenuItem icon=I::Edit label=t("Edit folder…") keys="E" on=act(app, target, |a, k| if let TreeKey::Folder(id) = k { a.modal.set(Modal::EditFolder(id)) }) />
                            <MenuItem icon=I::Edit label=t("Rename") on=act(app, target, |a, k| a.renaming.set(Some(k))) />
                            <MenuItem icon=I::Folder label=t("New sub-folder") on=Callback::new(move |_| {
                                app.menu.set(None);
                                spawn_local(async move {
                                    match api::create_folder(&NewFolder { name: t("New folder"), parent_id: Some(id), ..Default::default() }).await {
                                        Ok(f) => {
                                            if app.folder(id).is_some_and(|p| p.collapsed) { app.toggle_folder(id); }
                                            app.reload_tree();
                                            app.renaming.set(Some(TreeKey::Folder(f.id)));
                                        }
                                        Err(e) => app.error(tf!("Couldn't create folder: {error}", error = e)),
                                    }
                                });
                            }) />
                            <MenuItem icon=I::FolderOpen label=t("Move to…") on=act(app, target, |a, k| a.ask_move(vec![k])) />
                            <MenuItem icon=I::Download label=t("Export as OPML") on=act(app, target, |_, k| if let TreeKey::Folder(id) = k { open_in_new_tab(&format!("/api/folders/{id}/opml")) }) />
                            <div class="menu-sep"></div>
                            <Show when=move || confirm.get() != Some("delete")
                                fallback=move || view! {
                                    <div class="menu-confirm">
                                        <p>{t("Delete this folder?")}</p>
                                        <MenuItem icon=I::FolderOpen label=t("Keep its feeds (move them up)") on=Callback::new(move |_| { app.menu.set(None); app.delete_folder(id, DeleteMode::MoveChildrenUp); }) />
                                        <MenuItem icon=I::Trash label=t("Unsubscribe from its feeds too") danger=true on=Callback::new(move |_| { app.menu.set(None); app.delete_folder(id, DeleteMode::DeleteFeeds); }) />
                                    </div>
                                }>
                                <MenuItem icon=I::Trash label=t("Delete folder…") danger=true on=Callback::new(move |_| confirm.set(Some("delete"))) />
                            </Show>
                        }.into_any(),
                        TreeKey::Feed(id) => {
                            let feed = app.feed(id);
                            let site = feed.as_ref().and_then(|f| f.site_url.clone());
                            let url = feed.as_ref().map(|f| f.url.clone()).unwrap_or_default();
                            let url_open = url.clone();
                            view! {
                                <MenuItem icon=I::Check label=t("Mark all as read") on=act(app, target, |a, k| a.mark_folder_or_feed_read(k)) />
                                <MenuItem icon=I::Refresh label=t("Refresh") on=act(app, target, |a, k| if let TreeKey::Feed(id) = k { a.refresh(Some(id), None) }) />
                                <MenuItem icon=I::Refresh label=t("Re-fetch (ignore cache)") on=act(app, target, |a, k| if let TreeKey::Feed(id) = k { a.refetch(id) }) />
                                <MenuItem icon=I::Edit label=t("Edit feed…") keys="E" on=act(app, target, |a, k| if let TreeKey::Feed(id) = k { a.modal.set(Modal::EditFeed(id)) }) />
                                <MenuItem icon=I::Edit label=t("Rename") on=act(app, target, |a, k| a.renaming.set(Some(k))) />
                                <MenuItem icon=I::FolderOpen label=t("Move to…") on=act(app, target, |a, k| a.ask_move(vec![k])) />
                                {site.map(|s| view! { <MenuItem icon=I::External label=t("Open website") keys="⌘O" on=Callback::new(move |_| { app.menu.set(None); open_in_new_tab(&s); }) /> })}
                                <MenuItem icon=I::Rss label=t("Open feed in browser") keys="O" on=Callback::new(move |_| { app.menu.set(None); open_in_new_tab(&url_open); }) />
                                <MenuItem icon=I::Link label=t("Copy feed URL") on=Callback::new(move |_| { app.menu.set(None); copy_to_clipboard(&url); app.toast(t("Feed URL copied")); }) />
                                <MenuItem icon=I::Link label=t("Copy feed ID") on=Callback::new(move |_| { app.menu.set(None); copy_to_clipboard(&id.to_string()); app.toast(t("Feed ID copied")); }) />
                                <div class="menu-sep"></div>
                                <div class="menu-title">{t("Lists")}</div>
                                {app.collections.with_untracked(|c| c.lists.clone()).into_iter().map(|l| {
                                    let (lid, inside) = (l.id, l.feed_ids.contains(&id));
                                    view! { <MenuItem icon=if inside { I::Check } else { I::Plus } label=l.title.clone()
                                        on=Callback::new(move |_| { app.menu.set(None); crate::components::collections::toggle_feed_in_list(app, lid, id, !inside); }) /> }
                                }).collect_view()}
                                <MenuItem icon=I::Plus label=t("New list with this feed…") on=Callback::new(move |_| {
                                    app.menu.set(None);
                                    leptos::task::spawn_local(async move {
                                        let title = app.feed(id).map(|f| f.display_title().to_string()).unwrap_or_else(|| t("New list"));
                                        match crate::api::create_list(&ListInput { title, feed_ids: vec![id], ..Default::default() }).await {
                                            Ok(l) => {
                                                // Known locally before the dialog opens (it reads from here).
                                                let lid = l.id;
                                                app.collections.update(|c| c.lists.push(l));
                                                app.modal.set(Modal::EditList(Some(lid)));
                                            }
                                            Err(e) => app.error(e.message),
                                        }
                                    });
                                }) />
                                <div class="menu-sep"></div>
                                <MenuItem icon=I::Trash label=t("Unsubscribe") keys="⌘⌫" danger=true on=Callback::new(move |_| { app.menu.set(None); app.unsubscribe(id); }) />
                            }.into_any()
                        }
                    }
                };
                view! { <div class="menu" role="menu" style:left=format!("{x}px") style:top=format!("{y}px")>{items}</div> }
            })}
        </Show>
    }
}

// ── Entry context menu ──────────────────────────────────────────────────────

#[component]
pub fn EntryMenu() -> impl IntoView {
    let app = app();
    let close = move || app.entry_menu.set(None);
    view! {
        <Show when=move || app.entry_menu.with(|m| m.is_some())>
            <div class="menu-backdrop" on:click=move |_| close() on:contextmenu=move |ev| { ev.prevent_default(); close(); }></div>
            {move || app.entry_menu.get().map(|m| {
                let id = m.id;
                let (x, y) = menu_pos(m.x, m.y, 420.0);
                let e = app.entries.with(|l| l.iter().find(|e| e.id == id).cloned());
                let (read, starred, later) = e.as_ref()
                    .map(|e| (e.read_at.is_some(), e.starred_at.is_some(), e.read_later_at.is_some()))
                    .unwrap_or_default();
                let url = e.as_ref().and_then(|e| e.url.clone());
                let title = e.as_ref().and_then(|e| e.title.clone());
                let feed_id = e.as_ref().and_then(|e| e.feed_id);
                let has_audio = e.as_ref().is_some_and(|e| e.audio().is_some());
                let inbox_entry = e.as_ref().is_some_and(|e| e.inbox_id.is_some());
                let has_images = e.as_ref().is_some_and(|e| e.media.iter().any(|m| m.kind == MediaKind::Image));
                let run = move |f: fn(App, i64)| Callback::new(move |_| { app.entry_menu.set(None); f(app, id); });
                view! {
                    <div class="menu" role="menu" style:left=format!("{x}px") style:top=format!("{y}px")>
                        <MenuItem icon=I::Article label=t("Open") keys="Enter" on=run(|a, id| a.activate_entry(id)) />
                        <MenuItem icon=I::Eye label=t("Quick look") keys="P" on=run(|a, id| { a.open_entry(id); a.modal.set(Modal::Peek); }) />
                        {has_audio.then(|| view! {
                            <MenuItem icon=I::Play label=if app.player.is_current(id) && app.player.playing.get_untracked() { t("Pause") } else { t("Play episode") } keys="Space" on=run(|a, id| a.player.play(a, id, None)) />
                        })}
                        {has_images.then(|| view! {
                            <MenuItem icon=I::Gallery label=t("View images") keys="I" on=run(|a, id| {
                                let slides = a.entries.with_untracked(|l| l.iter().find(|e| e.id == id).map(|e| crate::media::image_slides(&e.media, e.title.clone(), Some(id), a.proxy_images.get_untracked()))).unwrap_or_default();
                                a.open_lightbox(slides, 0);
                            }) />
                        })}
                        <MenuItem icon=if starred { I::StarFilled } else { I::Star } label=if starred { t("Unstar") } else { t("Star") } keys="S" on=run(|a, id| a.toggle_star(id)) />
                        <MenuItem icon=I::Bookmark label=if later { t("Remove from Read later") } else { t("Read later") } keys="B" on=run(|a, id| a.toggle_read_later(id)) />
                        <MenuItem icon=if read { I::Circle } else { I::Check } label=if read { t("Mark unread") } else { t("Mark read") } keys="M" on=run(|a, id| a.toggle_read(id)) />
                        <MenuItem icon=I::Upload label=t("Save to…") keys="⇧S" on=Callback::new(move |_| {
                            let (mx, my) = (m.x, m.y);
                            app.entry_menu.set(None);
                            app.save_menu.set(Some((id, mx, my)));
                        }) />
                        {app.ai.ready(lumen_types::AiTask::Chat).then(|| {
                            let shortcuts: Vec<lumen_types::AiShortcut> = app.ai.settings.with_untracked(|s| s.shortcuts.iter().filter(|x| x.enabled && x.targets.entry).cloned().collect());
                            view! {
                                <div class="menu-sep"></div>
                                <MenuItem icon=I::Sparkle label=t("Summarize with AI") on=run(|a, id| { a.activate_entry(id); a.ai.summarize(a, id, false, false); }) />
                                <MenuItem icon=I::Translate label=t("Translate with AI") keys="⇧T" on=run(|a, id| { a.activate_entry(id); a.ai.toggle_translation(a, id); }) />
                                {shortcuts.into_iter().map(|sc| {
                                    let label = format!("{} {}", sc.icon, sc.name);
                                    view! { <MenuItem icon=I::Sparkle label=label keys=sc.hotkey.clone() on=Callback::new(move |_| { app.entry_menu.set(None); crate::components::chat::run_shortcut(app, &sc, Some(id)); }) /> }
                                }).collect_view()}
                            }
                        })}
                        <div class="menu-sep"></div>
                        <MenuItem icon=I::CheckAll label=t("Mark above as read") on=run(|a, id| a.mark_relative(id, true)) />
                        <MenuItem icon=I::CheckAll label=t("Mark below as read") on=run(|a, id| a.mark_relative(id, false)) />
                        <div class="menu-sep"></div>
                        {url.map(|u| {
                            let u2 = u.clone();
                            view! {
                                <MenuItem icon=I::External label=t("Open in browser") keys="V" on=Callback::new(move |_| { app.entry_menu.set(None); open_in_new_tab(&u); }) />
                                <MenuItem icon=I::Link label=t("Copy link") keys="C" on=Callback::new(move |_| { app.entry_menu.set(None); copy_to_clipboard(&u2); app.toast(t("Link copied")); }) />
                            }
                        })}
                        {title.map(|title| view! {
                            <MenuItem icon=I::Edit label=t("Copy title") keys="⇧⌘B" on=Callback::new(move |_| { app.entry_menu.set(None); copy_to_clipboard(&title); app.toast(t("Title copied")); }) />
                        })}
                        {feed_id.map(|f| view! {
                            <MenuItem icon=I::Rss label=t("Go to feed") on=Callback::new(move |_| { app.entry_menu.set(None); app.select_source(Source::Feed(f)); }) />
                        })}
                        {inbox_entry.then(|| view! {
                            <div class="menu-sep"></div>
                            <MenuItem icon=I::Trash label=t("Delete entry") danger=true on=Callback::new(move |_| {
                                app.entry_menu.set(None);
                                leptos::task::spawn_local(async move {
                                    match crate::api::delete_entry(id).await {
                                        Ok(()) => {
                                            app.entries.update(|l| l.retain(|e| e.id != id));
                                            if app.selected.get_untracked() == Some(id) { app.selected.set(None); }
                                            app.reload_collections();
                                            app.toast(t("Entry deleted"));
                                        }
                                        Err(e) => app.error(e.message),
                                    }
                                });
                            }) />
                        })}
                    </div>
                }
            })}
        </Show>
    }
}

// ── Toasts ──────────────────────────────────────────────────────────────────

#[component]
pub fn Toasts() -> impl IntoView {
    let app = app();
    view! {
        <div class="toasts" role="status" aria-live="polite">
            <For each=move || app.toasts.get() key=|toast| toast.id children=move |toast| {
                let id = toast.id;
                view! {
                    <div class="toast" class:error=toast.error>
                        <span>{toast.text.clone()}</span>
                        {toast.action.clone().map(|(label, cb)| view! {
                            <button class="toast-action" on:click=move |_| { cb(); app.dismiss_toast(id); }>{label}</button>
                        })}
                        <button class="icon-btn small" aria-label=t("Dismiss") on:click=move |_| app.dismiss_toast(id)><Icon i=I::X size=14 /></button>
                    </div>
                }
            } />
        </div>
    }
}

// ── Modal shell ─────────────────────────────────────────────────────────────

#[component]
pub fn ModalShell(
    #[prop(into)] title: String,
    #[prop(optional)] wide: bool,
    children: Children,
) -> impl IntoView {
    let app = app();
    let label = title.clone();
    view! {
        <div class="modal-backdrop" on:click=move |ev| {
            if ev.target() == ev.current_target() { app.modal.set(Modal::None); }
        }>
            <div class="modal" class:wide=wide role="dialog" aria-modal="true" aria-label=label>
                <header class="modal-head">
                    <h2>{title}</h2>
                    <button class="icon-btn" aria-label=t("Close") on:click=move |_| app.modal.set(Modal::None)><Icon i=I::X /></button>
                </header>
                {children()}
            </div>
        </div>
    }
}

#[component]
pub fn HelpDialog() -> impl IntoView {
    view! {
        <ModalShell title=t("Keyboard shortcuts") wide=true>
            <div class="modal-body"><ShortcutList /></div>
        </ModalShell>
    }
}

// ── Data: OPML import (with preview) and export ─────────────────────────────

#[component]
pub fn DataDialog() -> impl IntoView {
    view! { <ModalShell title=t("Import & export") wide=true><div class="modal-body"><DataPanel /></div></ModalShell> }
}

const GUIDES: &[(&str, &str)] = &[
    (
        "Feedly",
        "Organize (the gear) → OPML → Export OPML. Feedly categories become Lumen folders.",
    ),
    (
        "Inoreader",
        "Preferences → Import/Export → Export → OPML. Inoreader exports one folder level; re-nest folders here by dragging.",
    ),
    (
        "Folo",
        "Settings → Data control → Export subscriptions (OPML). Categories become folders; rsshub:// routes keep working.",
    ),
    (
        "NetNewsWire",
        "File → Export Subscriptions… (one file per account). Folders map one-to-one.",
    ),
    (
        "Miniflux",
        "Settings → Import → Export subscriptions (or GET /v1/export). Categories become folders.",
    ),
    (
        "FreshRSS",
        "Subscription management → Import / export → Export OPML. Categories become folders.",
    ),
];

#[derive(Clone)]
struct Loaded {
    xml: String,
    preview: OpmlPreview,
}

#[component]
pub fn DataPanel() -> impl IntoView {
    let app = app();
    let busy = RwSignal::new(false);
    let loaded: RwSignal<Option<Loaded>> = RwSignal::new(None);
    let selected: RwSignal<HashSet<String>> = RwSignal::new(HashSet::new());
    let filter = RwSignal::new(String::new());
    let file_input = NodeRef::<leptos::html::Input>::new();
    let layout = RwSignal::new("folders".to_string());
    let resolve = RwSignal::new(false);

    let on_file = move |_| {
        let Some(input) = file_input.get_untracked() else {
            return;
        };
        let Some(file) = input.files().and_then(|f| f.get(0)) else {
            return;
        };
        busy.set(true);
        spawn_local(async move {
            let text = wasm_bindgen_futures::JsFuture::from(file.text())
                .await
                .ok()
                .and_then(|t| t.as_string());
            let Some(xml) = text else {
                busy.set(false);
                app.error(t("Couldn't read that file"));
                return;
            };
            match api::opml_preview(xml.clone()).await {
                Ok(preview) => {
                    let mut all = HashSet::new();
                    collect_new(&preview.nodes, &mut all);
                    selected.set(all);
                    filter.set(String::new());
                    loaded.set(Some(Loaded { xml, preview }));
                }
                Err(e) => app.error(tf!("That doesn't look like OPML: {error}", error = e)),
            }
            busy.set(false);
        });
    };

    let import = move |_| {
        let Some(l) = loaded.get_untracked() else {
            return;
        };
        let include: Vec<String> = selected.get_untracked().into_iter().collect();
        busy.set(true);
        spawn_local(async move {
            match api::opml_import(&OpmlImportRequest {
                xml: l.xml,
                include: Some(include),
                folder_id: None,
            })
            .await
            {
                Ok(r) => {
                    app.toast(tf!(
                        "Imported {feeds} feeds ({folders} new folders); refreshing in the background",
                        feeds = r.feeds_added,
                        folders = r.folders_created
                    ));
                    loaded.set(None);
                    app.reload_tree();
                    app.refresh(None, None);
                }
                Err(e) => app.error(tf!("Import failed: {error}", error = e)),
            }
            busy.set(false);
        });
    };

    let export_href = move || {
        format!(
            "/api/opml?layout={}&resolve_rsshub={}",
            layout.get(),
            resolve.get()
        )
    };

    view! {
        <section class="settings-section">
            <h3><Icon i=I::Upload size=16 />{t("Import OPML")}</h3>
            <Show when=move || loaded.with(|l| l.is_none())>
                <p class="muted small">{t("Choose an export from another reader. You'll see its feeds and folders before anything is added; feeds you already follow are skipped.")}</p>
                <label class="button primary" class:disabled=move || busy.get()>
                    {move || if busy.get() { t("Reading…") } else { t("Choose file…") }}
                    <input type="file" accept=".opml,.xml,text/xml,application/xml,text/x-opml" class="visually-hidden"
                        node_ref=file_input on:change=on_file disabled=move || busy.get() />
                </label>
                <details class="guides">
                    <summary>{t("How to export from another reader")}</summary>
                    <dl>{GUIDES.iter().map(|(n, g)| view! { <dt>{*n}</dt><dd>{t(g)}</dd> }).collect_view()}</dl>
                </details>
            </Show>
            {move || loaded.get().map(|l| {
                let total_new = { let mut s = HashSet::new(); collect_new(&l.preview.nodes, &mut s); s.len() };
                let nodes = l.preview.nodes.clone();
                let nodes2 = nodes.clone();
                let nodes3 = nodes.clone();
                view! {
                    <div class="import-head">
                        <strong>{l.preview.title.clone().unwrap_or_else(|| t("OPML file"))}</strong>
                        <span class="muted small">{tf!("{count} feeds, {new} new", count = l.preview.feed_count, new = total_new)}</span>
                    </div>
                    <div class="import-tools">
                        <input class="filter" type="search" placeholder=t("Filter feeds") prop:value=move || filter.get() on:input=move |ev| filter.set(event_target_value(&ev)) />
                        <button class="button" on:click=move |_| { let mut s = HashSet::new(); collect_new(&nodes, &mut s); selected.set(s); }>{t("All")}</button>
                        <button class="button" on:click=move |_| selected.set(HashSet::new())>{t("None")}</button>
                        <button class="button" title=t("Add the feeds matching the filter") on:click=move |_| {
                            let q = filter.get_untracked().to_lowercase();
                            let mut s = selected.get_untracked();
                            collect_matching(&nodes2, &q, &mut s);
                            selected.set(s);
                        }>{t("Matching")}</button>
                    </div>
                    <ul class="import-tree">
                        {move || render_nodes(nodes3.clone(), 0, filter.get().to_lowercase(), selected)}
                    </ul>
                    <div class="form-actions">
                        <button class="button" on:click=move |_| loaded.set(None)>{t("Cancel")}</button>
                        <button class="button primary" disabled=move || busy.get() || selected.with(|s| s.is_empty()) on:click=import>
                            {move || match selected.with(|s| s.len()) { 1 => t("Import 1 feed"), n => tf!("Import {n} feeds", n = n) }}
                        </button>
                    </div>
                }
            })}
        </section>
        <section class="settings-section">
            <h3><Icon i=I::Download size=16 />{t("Export OPML")}</h3>
            <div class="radio-row" role="radiogroup" aria-label=t("Structure")>
                {[("folders", t("Nested folders")), ("views", t("One folder per view")), ("flat", t("No folders"))].into_iter().map(|(v, l)| view! {
                    <label class="radio"><input type="radio" name="opml-layout" value=v prop:checked=move || layout.get() == v on:change=move |_| layout.set(v.into()) />{l}</label>
                }).collect_view()}
            </div>
            <label class="setting">
                <span class="setting-text"><span>{t("Write RSSHub routes as full URLs")}</span><small>{t("For readers that don't understand rsshub:// links.")}</small></span>
                <input type="checkbox" class="switch" prop:checked=move || resolve.get() on:change=move |ev| resolve.set(event_target_checked(&ev)) />
            </label>
            <a class="button" href=export_href download="lumen-subscriptions.opml">{t("Download")}</a>
            <p class="muted small">{t("Right-click a folder to export just that folder.")}</p>
        </section>
    }
}

fn collect_new(nodes: &[OpmlPreviewNode], out: &mut HashSet<String>) {
    for n in nodes {
        match n {
            OpmlPreviewNode::Folder { children, .. } => collect_new(children, out),
            OpmlPreviewNode::Feed {
                url,
                subscribed: false,
                ..
            } => {
                out.insert(url.clone());
            }
            _ => {}
        }
    }
}

fn feed_matches(q: &str, url: &str, title: &Option<String>) -> bool {
    q.is_empty()
        || url.to_lowercase().contains(q)
        || title
            .as_deref()
            .is_some_and(|t| t.to_lowercase().contains(q))
}

fn collect_matching(nodes: &[OpmlPreviewNode], q: &str, out: &mut HashSet<String>) {
    for n in nodes {
        match n {
            OpmlPreviewNode::Folder { children, .. } => collect_matching(children, q, out),
            OpmlPreviewNode::Feed {
                url,
                title,
                subscribed: false,
                ..
            } if feed_matches(q, url, title) => {
                out.insert(url.clone());
            }
            _ => {}
        }
    }
}

fn any_match(nodes: &[OpmlPreviewNode], q: &str) -> bool {
    nodes.iter().any(|n| match n {
        OpmlPreviewNode::Folder { name, children } => {
            name.to_lowercase().contains(q) || any_match(children, q)
        }
        OpmlPreviewNode::Feed { url, title, .. } => feed_matches(q, url, title),
    })
}

fn render_nodes(
    nodes: Vec<OpmlPreviewNode>,
    depth: usize,
    q: String,
    selected: RwSignal<HashSet<String>>,
) -> AnyView {
    nodes
        .into_iter()
        .filter(|n| q.is_empty() || any_match(std::slice::from_ref(n), &q))
        .map(|n| match n {
            OpmlPreviewNode::Folder { name, children } => view! {
                <li class="import-folder" style:padding-left=format!("{}px", depth * 16)>
                    <Icon i=I::Folder size=15 /><span>{name}</span>
                </li>
                {render_nodes(children, depth + 1, q.clone(), selected)}
            }
            .into_any(),
            OpmlPreviewNode::Feed { url, title, subscribed, .. } => {
                let u = url.clone();
                let u2 = url.clone();
                view! {
                    <li class="import-feed" style:padding-left=format!("{}px", depth * 16)>
                        <label class:muted=subscribed>
                            <input type="checkbox" disabled=subscribed
                                prop:checked=move || !subscribed && selected.with(|s| s.contains(&u))
                                on:change=move |ev| {
                                    let on = event_target_checked(&ev);
                                    selected.update(|s| { if on { s.insert(u2.clone()); } else { s.remove(&u2); } });
                                } />
                            <span class="import-title">{title.unwrap_or_else(|| url.clone())}</span>
                            {subscribed.then(|| view! { <small>{t("already following")}</small> })}
                        </label>
                    </li>
                }
                .into_any()
            }
        })
        .collect_view()
        .into_any()
}

/// Is a keyboard event coming from a text field?
pub fn is_typing(ev: &web_sys::KeyboardEvent) -> bool {
    ev.target()
        .and_then(|t| t.dyn_into::<web_sys::Element>().ok())
        .map(|el| {
            let tag = el.tag_name().to_ascii_lowercase();
            tag == "input"
                || tag == "textarea"
                || tag == "select"
                || el.has_attribute("contenteditable")
        })
        .unwrap_or(false)
}
