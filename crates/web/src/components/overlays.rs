//! Context menu, toasts, the shortcut sheet and the data (OPML) dialog.

use leptos::{prelude::*, task::spawn_local};
use lumen_types::*;
use wasm_bindgen::JsCast;

use crate::{
    api,
    icons::{I, Icon},
    keys::SHORTCUTS,
    state::{Modal, TreeKey, app},
    util::{copy_to_clipboard, open_in_new_tab},
};

// ── Context menu ────────────────────────────────────────────────────────────

#[component]
pub fn ContextMenu() -> impl IntoView {
    let app = app();
    // Two-step confirmations for destructive actions.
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
                // Keep the menu on screen.
                let (vw, vh) = crate::util::viewport();
                let x = m.x.min(vw - 240.0).max(8.0);
                let y = m.y.min(vh - 320.0).max(8.0);
                let item = move |icon: I, label: &'static str, f: Box<dyn Fn() + Send + Sync>| view! {
                    <button role="menuitem" class="menu-item" on:click=move |_| { f(); }>
                        <Icon i=icon size=16 />{label}
                    </button>
                };
                let items = match target {
                    TreeKey::Folder(id) => view! {
                        {item(I::Check, "Mark all as read", Box::new(move || { app.mark_folder_or_feed_read(target); app.menu.set(None); }))}
                        {item(I::Refresh, "Refresh", Box::new(move || { app.refresh(None, Some(id)); app.menu.set(None); }))}
                        {item(I::Edit, "Rename", Box::new(move || { app.renaming.set(Some(target)); app.menu.set(None); }))}
                        {item(I::Folder, "New sub-folder", Box::new(move || {
                            app.menu.set(None);
                            spawn_local(async move {
                                match api::create_folder(&NewFolder { name: "New folder".into(), parent_id: Some(id), ..Default::default() }).await {
                                    Ok(f) => {
                                        // Make sure the parent is open so the new folder is visible.
                                        if app.folder(id).is_some_and(|p| p.collapsed) { app.toggle_folder(id); }
                                        app.reload_tree();
                                        app.renaming.set(Some(TreeKey::Folder(f.id)));
                                    }
                                    Err(e) => app.error(format!("Couldn't create folder: {e}")),
                                }
                            });
                        }))}
                        {item(I::Download, "Export as OPML", Box::new(move || { open_in_new_tab(&format!("/api/folders/{id}/opml")); app.menu.set(None); }))}
                        <div class="menu-sep"></div>
                        <Show when=move || confirm.get() != Some("delete")
                            fallback=move || view! {
                                <div class="menu-confirm">
                                    <p>"Delete this folder?"</p>
                                    <button class="menu-item" on:click=move |_| delete_folder(id, DeleteMode::MoveChildrenUp)>"Keep its feeds (move them up)"</button>
                                    <button class="menu-item danger" on:click=move |_| delete_folder(id, DeleteMode::DeleteFeeds)>"Unsubscribe from its feeds too"</button>
                                </div>
                            }>
                            <button role="menuitem" class="menu-item danger" on:click=move |_| confirm.set(Some("delete"))>
                                <Icon i=I::Trash size=16 />"Delete folder…"
                            </button>
                        </Show>
                    }.into_any(),
                    TreeKey::Feed(id) => {
                        let feed = app.feed(id);
                        let site = feed.as_ref().and_then(|f| f.site_url.clone());
                        let url = feed.as_ref().map(|f| f.url.clone()).unwrap_or_default();
                        view! {
                            {item(I::Check, "Mark all as read", Box::new(move || { app.mark_folder_or_feed_read(target); app.menu.set(None); }))}
                            {item(I::Refresh, "Refresh", Box::new(move || { app.refresh(Some(id), None); app.menu.set(None); }))}
                            {item(I::Edit, "Rename", Box::new(move || { app.renaming.set(Some(target)); app.menu.set(None); }))}
                            {site.map(|s| item(I::External, "Open website", Box::new(move || { open_in_new_tab(&s); app.menu.set(None); })))}
                            {item(I::Link, "Copy feed URL", Box::new(move || { copy_to_clipboard(&url); app.toast("Feed URL copied"); app.menu.set(None); }))}
                            <div class="menu-sep"></div>
                            <Show when=move || confirm.get() != Some("unsub")
                                fallback=move || view! {
                                    <div class="menu-confirm">
                                        <p>"Unsubscribe? Starred and saved entries are kept."</p>
                                        <button class="menu-item danger" on:click=move |_| unsubscribe(id)>"Unsubscribe"</button>
                                    </div>
                                }>
                                <button role="menuitem" class="menu-item danger" on:click=move |_| confirm.set(Some("unsub"))>
                                    <Icon i=I::Trash size=16 />"Unsubscribe…"
                                </button>
                            </Show>
                        }.into_any()
                    }
                };
                view! {
                    <div class="menu" role="menu" style:left=format!("{x}px") style:top=format!("{y}px")>{items}</div>
                }
            })}
        </Show>
    }
}

fn delete_folder(id: i64, mode: DeleteMode) {
    let app = app();
    app.menu.set(None);
    spawn_local(async move {
        match api::delete_folder(id, mode).await {
            Ok(()) => {
                if app.source.get_untracked() == crate::state::Source::Folder(id) {
                    app.select_source(crate::state::Source::All);
                }
                app.reload_tree();
                app.toast("Folder deleted");
            }
            Err(e) => app.error(format!("Couldn't delete folder: {e}")),
        }
    });
}

fn unsubscribe(id: i64) {
    let app = app();
    app.menu.set(None);
    spawn_local(async move {
        match api::unsubscribe(id).await {
            Ok(()) => {
                if app.source.get_untracked() == crate::state::Source::Feed(id) {
                    app.select_source(crate::state::Source::All);
                }
                app.reload_tree();
                app.toast("Unsubscribed");
            }
            Err(e) => app.error(format!("Couldn't unsubscribe: {e}")),
        }
    });
}

// ── Toasts ──────────────────────────────────────────────────────────────────

#[component]
pub fn Toasts() -> impl IntoView {
    let app = app();
    view! {
        <div class="toasts" role="status" aria-live="polite">
            <For each=move || app.toasts.get() key=|t| t.id children=move |t| {
                let id = t.id;
                view! {
                    <div class="toast" class:error=t.error>
                        <span>{t.text.clone()}</span>
                        {t.action.clone().map(|(label, cb)| view! {
                            <button class="toast-action" on:click=move |_| { cb.run(()); app.dismiss_toast(id); }>{label}</button>
                        })}
                        <button class="icon-btn small" aria-label="Dismiss" on:click=move |_| app.dismiss_toast(id)><Icon i=I::X size=14 /></button>
                    </div>
                }
            } />
        </div>
    }
}

// ── Modal shell ─────────────────────────────────────────────────────────────

#[component]
pub fn ModalShell(
    title: &'static str,
    #[prop(optional)] wide: bool,
    children: Children,
) -> impl IntoView {
    let app = app();
    view! {
        <div class="modal-backdrop" on:click=move |ev| {
            // Only clicks on the backdrop itself close the dialog.
            if ev.target() == ev.current_target() { app.modal.set(Modal::None); }
        }>
            <div class="modal" class:wide=wide role="dialog" aria-modal="true" aria-label=title>
                <header class="modal-head">
                    <h2>{title}</h2>
                    <button class="icon-btn" aria-label="Close" on:click=move |_| app.modal.set(Modal::None)><Icon i=I::X /></button>
                </header>
                {children()}
            </div>
        </div>
    }
}

// ── Shortcut sheet ──────────────────────────────────────────────────────────

#[component]
pub fn HelpDialog() -> impl IntoView {
    view! {
        <ModalShell title="Keyboard shortcuts" wide=true>
            <div class="shortcuts">
                {SHORTCUTS.iter().map(|(section, items)| view! {
                    <section>
                        <h3>{*section}</h3>
                        <dl>
                            {items.iter().map(|(keys, what)| view! {
                                <div class="shortcut"><dt>{keys.split(' ').map(|k| view! { <kbd>{k}</kbd> }).collect_view()}</dt><dd>{*what}</dd></div>
                            }).collect_view()}
                        </dl>
                    </section>
                }).collect_view()}
            </div>
        </ModalShell>
    }
}

// ── Data: OPML import / export ──────────────────────────────────────────────

#[component]
pub fn DataDialog() -> impl IntoView {
    let app = app();
    let busy = RwSignal::new(false);
    let result: RwSignal<Option<String>> = RwSignal::new(None);
    let file_input = NodeRef::<leptos::html::Input>::new();

    let on_file = move |_| {
        let Some(input) = file_input.get_untracked() else {
            return;
        };
        let Some(file) = input.files().and_then(|f| f.get(0)) else {
            return;
        };
        busy.set(true);
        result.set(None);
        spawn_local(async move {
            let text = wasm_bindgen_futures::JsFuture::from(file.text())
                .await
                .ok()
                .and_then(|t| t.as_string());
            let Some(xml) = text else {
                busy.set(false);
                app.error("Couldn't read that file");
                return;
            };
            match api::import_opml(xml).await {
                Ok(r) => {
                    result.set(Some(format!(
                        "Imported {} feeds into {} new folders{}. They'll refresh in the background.",
                        r.feeds_added,
                        r.folders_created,
                        if r.feeds_skipped > 0 { format!(" ({} already subscribed)", r.feeds_skipped) } else { String::new() }
                    )));
                    app.reload_tree();
                    app.refresh(None, None);
                }
                Err(e) => app.error(format!("Import failed: {e}")),
            }
            busy.set(false);
        });
    };

    view! {
        <ModalShell title="Import & export">
            <div class="modal-body">
                <section class="data-block">
                    <h3><Icon i=I::Upload size=16 />"Import OPML"</h3>
                    <p class="muted">"From Feedly, Inoreader, NetNewsWire, Miniflux, FreshRSS, Folo or any reader. Nested folders are kept; feeds you already follow are skipped."</p>
                    <label class="button primary" class:disabled=move || busy.get()>
                        {move || if busy.get() { "Importing…" } else { "Choose file…" }}
                        <input type="file" accept=".opml,.xml,text/xml,application/xml,text/x-opml" class="visually-hidden"
                            node_ref=file_input on:change=on_file disabled=move || busy.get() />
                    </label>
                    {move || result.get().map(|r| view! { <p class="success">{r}</p> })}
                </section>
                <section class="data-block">
                    <h3><Icon i=I::Download size=16 />"Export OPML"</h3>
                    <p class="muted">"All subscriptions with their folder structure. Right-click a folder to export just that folder."</p>
                    <a class="button" href="/api/opml" download="lumen-subscriptions.opml">"Download"</a>
                </section>
            </div>
        </ModalShell>
    }
}

/// Swallow keyboard events inside text fields (used by inputs in dialogs).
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
