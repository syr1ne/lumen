//! Lists, inboxes and smart folders: the Settings › Collections tab and their dialogs.

use leptos::{prelude::*, task::spawn_local};
use lumen_types::*;

use crate::{
    api,
    components::{
        overlays::ModalShell,
        rules::{CondEdit, ConditionsEditor},
    },
    i18n::t,
    icons::{I, Icon, view_icon},
    state::{App, Modal, Source, app, folder_options},
    tf,
    util::{copy_to_clipboard, open_in_new_tab},
};

fn origin() -> String {
    window().location().origin().unwrap_or_default()
}

pub fn webhook_url(handle: &str) -> String {
    format!("{}/api/inboxes/{handle}/webhook", origin())
}

pub fn public_url(slug: &str) -> String {
    format!("{}/public/lists/{slug}", origin())
}

/// Every subscribed feed, sorted by name (for pickers).
fn all_feeds(app: App) -> Vec<Feed> {
    let mut out = vec![];
    app.tree.with_untracked(|t| {
        fn walk(nodes: &[FolderNode], out: &mut Vec<Feed>) {
            for n in nodes {
                out.extend(n.feeds.iter().map(|f| f.feed.clone()));
                walk(&n.children, out);
            }
        }
        out.extend(t.feeds.iter().map(|f| f.feed.clone()));
        walk(&t.folders, &mut out);
    });
    out.sort_by_key(|f| f.display_title().to_lowercase());
    out
}

/// Feed ids inside a folder subtree.
fn feeds_in_folder(app: App, folder: i64) -> Vec<i64> {
    app.tree.with_untracked(|t| {
        fn find(nodes: &[FolderNode], id: i64) -> Option<&FolderNode> {
            nodes.iter().find_map(|n| {
                if n.folder.id == id {
                    Some(n)
                } else {
                    find(&n.children, id)
                }
            })
        }
        fn collect(n: &FolderNode, out: &mut Vec<i64>) {
            out.extend(n.feeds.iter().map(|f| f.feed.id));
            n.children.iter().for_each(|c| collect(c, out));
        }
        let mut out = vec![];
        if let Some(n) = find(&t.folders, folder) {
            collect(n, &mut out);
        }
        out
    })
}

// ── Sidebar ─────────────────────────────────────────────────────────────────

#[component]
fn Section(
    title: String,
    key: &'static str,
    add_label: String,
    on_add: Callback<()>,
    children: Children,
) -> impl IntoView {
    let collapsed =
        RwSignal::new(crate::util::load_pref(&format!("collapsed_{key}")).as_deref() == Some("1"));
    view! {
        <div class="section-head collection-head">
            <button class="section-toggle" aria-expanded=move || (!collapsed.get()).to_string()
                on:click=move |_| {
                    collapsed.update(|c| *c = !*c);
                    crate::util::save_pref(&format!("collapsed_{key}"), if collapsed.get_untracked() { "1" } else { "0" });
                }>
                <span class="chevron" class:open=move || !collapsed.get()><Icon i=I::Chevron size=12 /></span>
                <span>{title}</span>
            </button>
            <div class="head-actions">
                <button class="icon-btn small" title=add_label.clone() aria-label=add_label on:click=move |_| on_add.run(())><Icon i=I::Plus size=15 /></button>
            </div>
        </div>
        <ul class="collections collection-items" role="list" class:hidden=move || collapsed.get()>{children()}</ul>
    }
}

#[component]
fn Item(
    source: Source,
    icon: I,
    label: String,
    count: i64,
    on_menu: Callback<(f64, f64)>,
) -> impl IntoView {
    let app = app();
    let src = source.clone();
    let unread = count > 0;
    view! {
        <li>
            <div class="collection-line">
                <button class="row collection-row" class:selected=move || app.source.get() == source class:has-unread=unread
                    on:click=move |_| { app.modal.set(Modal::None); app.select_source(src.clone()); app.focus.set(crate::state::Pane::List); }
                    on:contextmenu=move |ev| { ev.prevent_default(); on_menu.run((ev.client_x() as f64, ev.client_y() as f64)); }>
                    <span class="feed-icon"><Icon i=icon size=15 /></span>
                    <span class="row-label">{label.clone()}</span>
                    {(unread && app.ui.with_untracked(|u| u.show_unread_counts)).then(|| view! { <span class="count">{count}</span> })}
                </button>
                <button class="icon-btn small" title=t("More actions") aria-label=tf!("More actions for {name}", name = label)
                    on:click=move |ev: web_sys::MouseEvent| on_menu.run((ev.client_x() as f64 - 220.0, ev.client_y() as f64 + 12.0))>
                    <Icon i=I::Edit size=15 />
                </button>
            </div>
        </li>
    }
}

/// A small menu anchored at the pointer.
#[derive(Debug, Clone, PartialEq)]
enum CollectionMenu {
    List(FeedList, f64, f64),
    Inbox(Inbox, f64, f64),
    Smart(SmartFolder, f64, f64),
}

/// Settings › Collections. Lists, inboxes and smart folders used to sit
/// under the subscriptions; they live here now (and in the command palette).
#[component]
pub fn CollectionsTab() -> impl IntoView {
    let app = app();
    app.reload_collections();
    view! {
        <p class="muted small">{t("Lists gather feeds from any folder, inboxes receive email and webhooks, and smart folders are saved searches. Pick one to read it; ⌘K finds them too.")}</p>
        <div class="collections-panel"><Collections /></div>
    }
}

#[component]
fn Collections() -> impl IntoView {
    let app = app();
    let menu = RwSignal::new(None::<CollectionMenu>);
    view! {
        <Section title=t("Lists") key="lists" add_label=t("New list") on_add=Callback::new(move |_| app.modal.set(Modal::EditList(None)))>
            {move || app.collections.with(|c| c.lists.clone()).into_iter().map(|l| {
                let l2 = l.clone();
                view! { <Item source=Source::List(l.id) icon=view_icon(l.view_type) label=l.title.clone() count=l.unread
                    on_menu=Callback::new(move |(x, y)| menu.set(Some(CollectionMenu::List(l2.clone(), x, y)))) /> }
            }).collect_view()}
        </Section>
        <Section title=t("Inboxes") key="inboxes" add_label=t("New inbox") on_add=Callback::new(move |_| app.modal.set(Modal::EditInbox(None)))>
            {move || app.collections.with(|c| c.inboxes.clone()).into_iter().map(|i| {
                let i2 = i.clone();
                view! { <Item source=Source::Inbox(i.id) icon=I::Inbox label=i.title.clone() count=i.unread
                    on_menu=Callback::new(move |(x, y)| menu.set(Some(CollectionMenu::Inbox(i2.clone(), x, y)))) /> }
            }).collect_view()}
        </Section>
        <Section title=t("Smart folders") key="smart" add_label=t("New smart folder") on_add=Callback::new(move |_| app.modal.set(Modal::EditSmart(None)))>
            {move || app.collections.with(|c| c.smart.clone()).into_iter().map(|f| {
                let f2 = f.clone();
                view! { <Item source=Source::Smart(f.id) icon=I::Search label=f.name.clone() count=0
                    on_menu=Callback::new(move |(x, y)| menu.set(Some(CollectionMenu::Smart(f2.clone(), x, y)))) /> }
            }).collect_view()}
        </Section>
        {move || menu.get().map(|m| {
            let close = move || menu.set(None);
            let (x, y) = match &m { CollectionMenu::List(_, x, y) | CollectionMenu::Inbox(_, x, y) | CollectionMenu::Smart(_, x, y) => (*x, *y) };
            let items = match m {
                CollectionMenu::List(l, ..) => {
                    let (id, slug, public) = (l.id, l.slug.clone().unwrap_or_default(), l.is_public);
                    let slug2 = slug.clone();
                    view! {
                        <button class="menu-item" on:click=move |_| { close(); app.modal.set(Modal::EditList(Some(id))); }><Icon i=I::Edit size=16 /><span class="menu-label">{t("Edit list…")}</span></button>
                        <button class="menu-item" on:click=move |_| { close(); copy_to_clipboard(&id.to_string()); app.toast(t("List ID copied")); }><Icon i=I::Link size=16 /><span class="menu-label">{t("Copy list ID")}</span></button>
                        {public.then(|| view! {
                            <button class="menu-item" on:click=move |_| { close(); copy_to_clipboard(&public_url(&slug)); app.toast(t("Public link copied")); }><Icon i=I::Link size=16 /><span class="menu-label">{t("Copy public link")}</span></button>
                            <button class="menu-item" on:click=move |_| { close(); open_in_new_tab(&public_url(&slug2)); }><Icon i=I::External size=16 /><span class="menu-label">{t("Open public page")}</span></button>
                        })}
                        <div class="menu-sep"></div>
                        <button class="menu-item danger" on:click=move |_| { close(); delete_list(app, id); }><Icon i=I::Trash size=16 /><span class="menu-label">{t("Delete list")}</span></button>
                    }.into_any()
                }
                CollectionMenu::Inbox(i, ..) => {
                    let (id, url) = (i.id, webhook_url(&i.handle));
                    view! {
                        <button class="menu-item" on:click=move |_| { close(); app.modal.set(Modal::EditInbox(Some(id))); }><Icon i=I::Edit size=16 /><span class="menu-label">{t("Edit inbox…")}</span></button>
                        <button class="menu-item" on:click=move |_| { close(); copy_to_clipboard(&url); app.toast(t("Webhook address copied")); }><Icon i=I::Link size=16 /><span class="menu-label">{t("Copy webhook address")}</span></button>
                        <div class="menu-sep"></div>
                        <button class="menu-item danger" on:click=move |_| { close(); delete_inbox(app, id); }><Icon i=I::Trash size=16 /><span class="menu-label">{t("Delete inbox…")}</span></button>
                    }.into_any()
                }
                CollectionMenu::Smart(f, ..) => {
                    let id = f.id;
                    view! {
                        <button class="menu-item" on:click=move |_| { close(); app.modal.set(Modal::EditSmart(Some(id))); }><Icon i=I::Edit size=16 /><span class="menu-label">{t("Edit smart folder…")}</span></button>
                        <div class="menu-sep"></div>
                        <button class="menu-item danger" on:click=move |_| { close(); delete_smart(app, id); }><Icon i=I::Trash size=16 /><span class="menu-label">{t("Delete smart folder")}</span></button>
                    }.into_any()
                }
            };
            let (vw, vh) = crate::util::viewport();
            view! {
                <div class="menu-backdrop" on:click=move |_| close() on:contextmenu=move |ev| { ev.prevent_default(); close(); }></div>
                <div class="menu" role="menu" style:left=format!("{}px", x.min(vw - 250.0)) style:top=format!("{}px", y.min(vh - 200.0))>{items}</div>
            }
        })}
    }
}

fn delete_list(app: App, id: i64) {
    if !window()
        .confirm_with_message(&t("Delete this list? Its feeds stay subscribed."))
        .unwrap_or(false)
    {
        return;
    }
    spawn_local(async move {
        match api::delete_list(id).await {
            Ok(()) => {
                if app.source.get_untracked() == Source::List(id) {
                    app.select_source(Source::All);
                }
                app.reload_collections();
                app.toast(t("List deleted"));
            }
            Err(e) => app.error(e.message),
        }
    });
}

fn delete_inbox(app: App, id: i64) {
    if !window()
        .confirm_with_message(&t(
            "Delete this inbox and every entry in it, starred ones included? This can't be undone.",
        ))
        .unwrap_or(false)
    {
        return;
    }
    spawn_local(async move {
        match api::delete_inbox(id).await {
            Ok(()) => {
                if app.source.get_untracked() == Source::Inbox(id) {
                    app.select_source(Source::All);
                }
                app.reload_collections();
                app.toast(t("Inbox deleted"));
            }
            Err(e) => app.error(e.message),
        }
    });
}

fn delete_smart(app: App, id: i64) {
    spawn_local(async move {
        match api::delete_smart(id).await {
            Ok(()) => {
                if app.source.get_untracked() == Source::Smart(id) {
                    app.select_source(Source::All);
                }
                app.reload_collections();
                app.toast(t("Smart folder deleted"));
            }
            Err(e) => app.error(e.message),
        }
    });
}

/// Add a feed to a list (or remove it), from the feed's context menu.
pub fn toggle_feed_in_list(app: App, list_id: i64, feed_id: i64, add: bool) {
    spawn_local(async move {
        let patch = if add {
            ListFeedsPatch {
                add: vec![feed_id],
                remove: vec![],
            }
        } else {
            ListFeedsPatch {
                add: vec![],
                remove: vec![feed_id],
            }
        };
        match api::patch_list_feeds(list_id, &patch).await {
            Ok(l) => {
                app.reload_collections();
                app.toast(if add {
                    tf!("Added to “{list}”", list = l.title)
                } else {
                    tf!("Removed from “{list}”", list = l.title)
                });
                if app.source.get_untracked() == Source::List(list_id) {
                    app.reload_entries();
                }
            }
            Err(e) => app.error(e.message),
        }
    });
}

// ── Dialogs ─────────────────────────────────────────────────────────────────

fn view_select(value: RwSignal<ViewType>) -> impl IntoView {
    view! {
        <select on:change=move |ev| value.set(view_from_str(&event_target_value(&ev)).unwrap_or_default())>
            {ViewType::ALL.into_iter().map(|v| view! { <option value=v.as_str() selected=move || value.get() == v>{t(v.label())}</option> }).collect_view()}
        </select>
    }
}

/// Create or edit a list: details, public page, and its feeds.
#[component]
pub fn ListDialog(id: Option<i64>) -> impl IntoView {
    let app = app();
    let existing = id.and_then(|i| app.list_by_id(i));
    let title = RwSignal::new(
        existing
            .as_ref()
            .map(|l| l.title.clone())
            .unwrap_or_default(),
    );
    let description = RwSignal::new(
        existing
            .as_ref()
            .and_then(|l| l.description.clone())
            .unwrap_or_default(),
    );
    let image = RwSignal::new(
        existing
            .as_ref()
            .and_then(|l| l.image.clone())
            .unwrap_or_default(),
    );
    let view = RwSignal::new(existing.as_ref().map(|l| l.view_type).unwrap_or_default());
    let public = RwSignal::new(existing.as_ref().is_some_and(|l| l.is_public));
    let slug = RwSignal::new(
        existing
            .as_ref()
            .and_then(|l| l.slug.clone())
            .unwrap_or_default(),
    );
    let feeds = RwSignal::new(
        existing
            .as_ref()
            .map(|l| l.feed_ids.clone())
            .unwrap_or_default(),
    );
    let filter = RwSignal::new(String::new());
    let busy = RwSignal::new(false);
    let error = RwSignal::new(None::<String>);
    let candidates = all_feeds(app);

    let save = move |_| {
        let input = ListInput {
            title: title.get_untracked(),
            description: Some(description.get_untracked()),
            image: Some(image.get_untracked()),
            view_type: view.get_untracked(),
            is_public: public.get_untracked(),
            slug: Some(slug.get_untracked()),
            feed_ids: feeds.get_untracked(),
        };
        busy.set(true);
        spawn_local(async move {
            let r = match id {
                Some(id) => api::update_list(id, &input).await,
                None => api::create_list(&input).await,
            };
            busy.set(false);
            match r {
                Ok(l) => {
                    app.modal.set(Modal::None);
                    app.reload_collections();
                    app.toast(if id.is_some() {
                        t("List saved")
                    } else {
                        t("List created")
                    });
                    app.select_source(Source::List(l.id));
                }
                Err(e) => error.set(Some(e.message)),
            }
        });
    };

    view! {
        <ModalShell title=if id.is_some() { t("Edit list") } else { t("New list") } wide=true>
            <div class="modal-body">
                <div class="form-grid">
                    <label>{t("Title")}<input type="text" prop:value=move || title.get() on:input=move |ev| title.set(event_target_value(&ev)) /></label>
                    <label>{t("Description")}<input type="text" prop:value=move || description.get() on:input=move |ev| description.set(event_target_value(&ev)) /></label>
                    <label>{t("Layout")}{view_select(view)}</label>
                    <label>{t("Image URL (optional)")}<input type="text" placeholder="https://…" prop:value=move || image.get() on:input=move |ev| image.set(event_target_value(&ev)) /></label>
                </div>
                <label class="setting">
                    <span class="setting-text"><span>{t("Public page")}</span>
                        <small>{t("Anyone who can reach this server can read the list at its address, with RSS, JSON Feed and OPML versions. Read-only.")}</small></span>
                    <input type="checkbox" class="switch" role="switch" prop:checked=move || public.get() on:change=move |ev| public.set(event_target_checked(&ev)) />
                </label>
                <Show when=move || public.get()>
                    <label class="setting">
                        <span class="setting-text"><span>{t("Address")}</span>
                            <small>{move || public_url(&{ let s = slug.get(); if s.trim().is_empty() { slugify(&title.get()) } else { slugify(&s) } })}</small></span>
                        <input type="text" placeholder=t("from the title") prop:value=move || slug.get() on:input=move |ev| slug.set(event_target_value(&ev)) />
                    </label>
                </Show>
                <h4 class="subhead">{move || tf!("Feeds ({count})", count = feeds.with(|f| f.len()))}</h4>
                <div class="import-tools">
                    <input class="filter" type="search" placeholder=t("Filter feeds") prop:value=move || filter.get() on:input=move |ev| filter.set(event_target_value(&ev)) />
                    <select class="filter" aria-label=t("Add a whole folder") on:change=move |ev| {
                        if let Ok(fid) = event_target_value(&ev).parse::<i64>() {
                            let add = feeds_in_folder(app, fid);
                            feeds.update(|f| for id in add { if !f.contains(&id) { f.push(id); } });
                        }
                    }>
                        <option value="">{t("Add a whole folder…")}</option>
                        {app.tree.with_untracked(folder_options).into_iter().map(|(id, name, depth)| view! {
                            <option value=id.to_string()>{format!("{}{}", "\u{2003}".repeat(depth), name)}</option>
                        }).collect_view()}
                    </select>
                </div>
                <div class="import-tree">
                    {candidates.into_iter().map(|f| {
                        let fid = f.id;
                        let name = f.display_title().to_string();
                        let lower = name.to_lowercase();
                        view! {
                            <div class="import-feed" class:hidden=move || { let q = filter.get().to_lowercase(); !q.is_empty() && !lower.contains(&q) }>
                                <label><input type="checkbox" prop:checked=move || feeds.with(|l| l.contains(&fid))
                                    on:change=move |ev| { let on = event_target_checked(&ev); feeds.update(|l| { l.retain(|x| *x != fid); if on { l.push(fid); } }); } />
                                    <span class="import-title">{name}</span></label>
                            </div>
                        }
                    }).collect_view()}
                </div>
                {move || error.get().map(|e| view! { <p class="error" role="alert">{e}</p> })}
                <div class="form-actions">
                    <button class="button primary" disabled=move || busy.get() || title.with(|t| t.trim().is_empty()) on:click=save>
                        {if id.is_some() { t("Save") } else { t("Create list") }}
                    </button>
                </div>
            </div>
        </ModalShell>
    }
}

/// Create an inbox, or show / edit one (webhook address, secret, example).
#[component]
pub fn InboxDialog(id: Option<i64>) -> impl IntoView {
    let app = app();
    let existing = RwSignal::new(id.and_then(|i| app.inbox_by_id(i)));
    let handle = RwSignal::new(String::new());
    let title = RwSignal::new(
        existing
            .get_untracked()
            .map(|i| i.title)
            .unwrap_or_default(),
    );
    let view = RwSignal::new(
        existing
            .get_untracked()
            .map(|i| i.view_type)
            .unwrap_or_default(),
    );
    let reveal = RwSignal::new(id.is_none());
    let error = RwSignal::new(None::<String>);
    let busy = RwSignal::new(false);

    let save = move |_| {
        busy.set(true);
        error.set(None);
        spawn_local(async move {
            let r = match existing.get_untracked() {
                Some(i) => {
                    api::update_inbox(
                        i.id,
                        &InboxPatch {
                            title: Some(title.get_untracked()),
                            view_type: Some(view.get_untracked()),
                        },
                    )
                    .await
                }
                None => {
                    api::create_inbox(&NewInbox {
                        handle: handle.get_untracked(),
                        title: title.get_untracked(),
                        view_type: view.get_untracked(),
                    })
                    .await
                }
            };
            busy.set(false);
            match r {
                Ok(i) => {
                    let created = existing.get_untracked().is_none();
                    existing.set(Some(i));
                    app.reload_collections();
                    app.toast(if created {
                        t("Inbox created: copy its webhook address below")
                    } else {
                        t("Inbox saved")
                    });
                }
                Err(e) => error.set(Some(e.message)),
            }
        });
    };
    let rotate = move |_| {
        let Some(i) = existing.get_untracked() else {
            return;
        };
        if !window()
            .confirm_with_message(&t(
                "Make a new secret? Anything using the old one stops working.",
            ))
            .unwrap_or(false)
        {
            return;
        }
        spawn_local(async move {
            match api::rotate_inbox_secret(i.id).await {
                Ok(i) => {
                    existing.set(Some(i));
                    reveal.set(true);
                    app.toast(t("New secret created"));
                }
                Err(e) => app.error(e.message),
            }
        });
    };

    view! {
        <ModalShell title=if id.is_some() { t("Inbox") } else { t("New inbox") } wide=true>
            <div class="modal-body">
                <p class="muted">{t("An inbox collects entries that other services push to Lumen: newsletters via an email-to-webhook service, automations (n8n, Zapier, shortcuts), scripts.")}</p>
                <div class="form-grid">
                    {move || existing.get().is_none().then(|| view! {
                        <label>{t("Handle")}<input type="text" placeholder=t("newsletters") maxlength="32" prop:value=move || handle.get()
                            on:input=move |ev| handle.set(event_target_value(&ev).to_lowercase()) />
                            <small class="muted">{t("3–32 lowercase letters, digits, - or _. Part of the webhook address; can't be changed later.")}</small></label>
                    })}
                    <label>{t("Title")}<input type="text" prop:value=move || title.get() on:input=move |ev| title.set(event_target_value(&ev)) /></label>
                    <label>{t("Layout")}{view_select(view)}</label>
                </div>
                {move || error.get().map(|e| view! { <p class="error" role="alert">{e}</p> })}
                <div class="form-actions">
                    <button class="button primary" disabled=move || busy.get() on:click=save>
                        {move || if existing.with(|e| e.is_some()) { t("Save") } else { t("Create inbox") }}
                    </button>
                </div>
                {move || existing.get().map(|i| {
                    let url = webhook_url(&i.handle);
                    let secret = i.webhook_secret.clone();
                    let (u1, s1) = (url.clone(), secret.clone());
                    let example = format!(
                        "curl -X POST {url} \\\n  -H 'Content-Type: application/json' \\\n  -H 'X-Lumen-Secret: {}' \\\n  -d '{{\"title\": \"Hello\", \"url\": \"https://example.com\", \"content\": \"<p>Hi!</p>\"}}'",
                        if reveal.get() { secret.clone() } else { "YOUR_SECRET".into() }
                    );
                    view! {
                        <div class="data-block">
                            <h3><Icon i=I::Link size=16 />{t("Webhook")}</h3>
                            <div class="copy-row"><code>{url.clone()}</code><button class="button" on:click=move |_| { copy_to_clipboard(&u1); app.toast(t("Address copied")); }>{t("Copy")}</button></div>
                            <div class="copy-row">
                                <code>{move || if reveal.get() { secret.clone() } else { "•".repeat(24) }}</code>
                                <button class="button" on:click=move |_| reveal.update(|r| *r = !*r)>{move || if reveal.get() { t("Hide") } else { t("Show") }}</button>
                                <button class="button" on:click=move |_| { copy_to_clipboard(&s1); app.toast(t("Secret copied")); }>{t("Copy secret")}</button>
                                <button class="button danger" on:click=rotate>{t("New secret")}</button>
                            </div>
                            <p class="muted">{t("POST JSON (one item or an array) with the secret in the ")}<code>"X-Lumen-Secret"</code>{t(" header. Fields: guid, title, url, content (HTML), author, publishedAt, media. Expose only this path if Lumen sits behind a proxy; see the README.")}</p>
                            <pre class="example">{example}</pre>
                        </div>
                        <MailboxForm inbox=i.clone() on_saved=Callback::new(move |i: Inbox| existing.set(Some(i))) />
                    }
                })}
            </div>
        </ModalShell>
    }
}

/// Create or edit a smart folder.
#[component]
pub fn SmartDialog(id: Option<i64>) -> impl IntoView {
    let app = app();
    let existing = id.and_then(|i| app.smart_by_id(i));
    let name = RwSignal::new(
        existing
            .as_ref()
            .map(|s| s.name.clone())
            .unwrap_or_default(),
    );
    let q = RwSignal::new(
        existing
            .as_ref()
            .map(|s| s.query.clone())
            .unwrap_or(SmartQuery {
                unread_only: true,
                ..Default::default()
            }),
    );
    let regen = RwSignal::new(0u64);
    let error = RwSignal::new(None::<String>);
    let busy = RwSignal::new(false);
    let edit = move |f: CondEdit| q.update(|q| f(&mut q.conditions));
    let edit_s = move |f: CondEdit| {
        q.update(|q| f(&mut q.conditions));
        regen.update(|g| *g += 1);
    };
    let save = move |_| {
        let input = SmartFolderInput {
            name: name.get_untracked(),
            icon: None,
            query: q.get_untracked(),
        };
        busy.set(true);
        spawn_local(async move {
            let r = match id {
                Some(id) => api::update_smart(id, &input).await,
                None => api::create_smart(&input).await,
            };
            busy.set(false);
            match r {
                Ok(f) => {
                    app.modal.set(Modal::None);
                    app.reload_collections();
                    app.select_source(Source::Smart(f.id));
                }
                Err(e) => error.set(Some(e.message)),
            }
        });
    };
    view! {
        <ModalShell title=if id.is_some() { t("Edit smart folder") } else { t("New smart folder") } wide=true>
            <div class="modal-body rule-form">
                <div class="form-grid">
                    <label>{t("Name")}<input type="text" placeholder=t("Unread Rust this week") prop:value=move || name.get() on:input=move |ev| name.set(event_target_value(&ev)) /></label>
                    <label>{t("Search words (optional)")}<input type="text" prop:value=q.get_untracked().search.unwrap_or_default()
                        on:input=move |ev| { let v = event_target_value(&ev); q.update(|q| q.search = (!v.trim().is_empty()).then_some(v)); } /></label>
                    <label>{t("From the last … days")}<input type="number" min="1" placeholder=t("any time") prop:value=q.get_untracked().max_age_days.map(|d| d.to_string()).unwrap_or_default()
                        on:input=move |ev| { let v = event_target_value(&ev); q.update(|q| q.max_age_days = v.parse().ok()); } /></label>
                    <label>{t("View")}<select on:change=move |ev| { let v = view_from_str(&event_target_value(&ev)); q.update(|q| q.view = v); }>
                        <option value="" selected=q.get_untracked().view.is_none()>{t("Any view")}</option>
                        {ViewType::ALL.into_iter().map(|v| view! { <option value=v.as_str() selected=q.get_untracked().view == Some(v)>{t(v.label())}</option> }).collect_view()}
                    </select></label>
                    <label>{t("In folder")}<select on:change=move |ev| { let v = event_target_value(&ev).parse().ok(); q.update(|q| q.folder_id = v); }>
                        <option value="" selected=q.get_untracked().folder_id.is_none()>{t("Anywhere")}</option>
                        {app.tree.with_untracked(folder_options).into_iter().map(|(fid, n, depth)| view! {
                            <option value=fid.to_string() selected=q.get_untracked().folder_id == Some(fid)>{format!("{}{}", "\u{2003}".repeat(depth), n)}</option>
                        }).collect_view()}
                    </select></label>
                </div>
                <label class="op"><input type="checkbox" prop:checked=q.get_untracked().unread_only
                    on:change=move |ev| { let v = event_target_checked(&ev); q.update(|q| q.unread_only = v); } />{t("Unread only")}</label>
                <h3 class="subhead">{t("And matching")}</h3>
                {move || { regen.get(); view! { <ConditionsEditor groups=q.get_untracked().conditions.any edit=edit edit_s=edit_s /> } }}
                {move || error.get().map(|e| view! { <p class="error" role="alert">{e}</p> })}
                <div class="form-actions">
                    <button class="button primary" disabled=move || busy.get() || name.with(|n| n.trim().is_empty()) on:click=save>
                        {if id.is_some() { t("Save") } else { t("Create smart folder") }}
                    </button>
                </div>
            </div>
        </ModalShell>
    }
}

/// Read newsletters from a mailbox over IMAP.
#[component]
fn MailboxForm(inbox: Inbox, on_saved: Callback<Inbox>) -> impl IntoView {
    let app = app();
    let id = inbox.id;
    let cfg = RwSignal::new(inbox.imap.clone().unwrap_or_default());
    let password = RwSignal::new(String::new());
    let status = inbox.imap_status.clone();
    let has = inbox.imap.is_some();
    let busy = RwSignal::new(false);
    let text = move |label: String,
                     placeholder: &'static str,
                     get: fn(&ImapConfig) -> String,
                     set: fn(&mut ImapConfig, String)| {
        view! {
            <label>{label}<input type="text" placeholder=placeholder prop:value=move || cfg.with(get)
                on:input=move |ev| { let v = event_target_value(&ev); cfg.update(|c| set(c, v)); } /></label>
        }
    };
    let save = move |remove: bool| {
        busy.set(true);
        let input = ImapInput {
            imap: (!remove).then(|| cfg.get_untracked()),
            password: Some(password.get_untracked()).filter(|p| !p.is_empty()),
        };
        spawn_local(async move {
            busy.set(false);
            match api::set_inbox_imap(id, &input).await {
                Ok(i) => {
                    app.toast(if remove {
                        t("Mailbox removed")
                    } else {
                        t("Mailbox saved; it's checked every 5 minutes")
                    });
                    password.set(String::new());
                    on_saved.run(i);
                    app.reload_collections();
                }
                Err(e) => app.error(e.message),
            }
        });
    };
    let check = move |_| {
        busy.set(true);
        spawn_local(async move {
            busy.set(false);
            match api::check_inbox_mail(id).await {
                Ok(v) => {
                    let n = v.get("added").and_then(|n| n.as_u64()).unwrap_or(0);
                    app.toast(if n == 1 {
                        t("1 new message")
                    } else {
                        tf!("{n} new messages", n = n)
                    });
                    app.reload_collections();
                }
                Err(e) => app.error(tf!("Mailbox check failed: {error}", error = e.message)),
            }
        });
    };
    view! {
        <details class="data-block mailbox" open=has>
            <summary><h3>{t("Email (IMAP)")}</h3></summary>
            <p class="muted">{t("Point newsletters at a mailbox (or a folder of one) and Lumen reads new messages into this inbox. A dedicated address or folder is best.")}</p>
            {status.map(|s| view! {
                <p class="muted small-print">
                    {s.last_checked_at.map(|at| tf!("Last checked {time}. ", time = crate::util::relative_time(at))).unwrap_or_else(|| t("Not checked yet. "))}
                    {s.last_error.map(|e| view! { <span class="error">{e}</span> })}
                </p>
            })}
            {inbox.imap.as_ref().and_then(|c| c.address.clone()).map(|a| {
                let a2 = a.clone();
                view! { <div class="copy-row"><code>{a}</code><button class="button" on:click=move |_| { copy_to_clipboard(&a2); app.toast(t("Address copied")); }>{t("Copy email address")}</button></div> }
            })}
            <div class="form-grid scrape-grid">
                {text(t("Mail server"), "imap.example.com", |c| c.host.clone(), |c, v| c.host = v.trim().to_string())}
                <label>{t("Port")}<input type="number" prop:value=move || cfg.with(|c| c.port.to_string())
                    on:input=move |ev| { if let Ok(p) = event_target_value(&ev).parse() { cfg.update(|c| c.port = p); } } /></label>
                {text(t("Username"), "you@example.com", |c| c.username.clone(), |c, v| c.username = v)}
                <label>{t("Password")}<input type="password" autocomplete="off"
                    placeholder=if inbox.imap_status.as_ref().is_some_and(|s| s.has_password) { t("saved (type to replace)") } else { t("app password") }
                    prop:value=move || password.get() on:input=move |ev| password.set(event_target_value(&ev)) /></label>
                {text(t("Folder"), "INBOX", |c| c.folder.clone(), |c, v| c.folder = v)}
                {text(t("Address (to copy)"), "newsletters@example.com", |c| c.address.clone().unwrap_or_default(), |c, v| c.address = (!v.trim().is_empty()).then(|| v.trim().to_string()))}
            </div>
            <label class="op"><input type="checkbox" prop:checked=move || cfg.with(|c| c.tls) on:change=move |ev| { let v = event_target_checked(&ev); cfg.update(|c| c.tls = v); } />{t("TLS (port 993)")}</label>
            <label class="op"><input type="checkbox" prop:checked=move || cfg.with(|c| c.mark_seen) on:change=move |ev| { let v = event_target_checked(&ev); cfg.update(|c| c.mark_seen = v); } />{t("Mark messages as read in the mailbox")}</label>
            <div class="form-actions">
                {has.then(|| view! {
                    <button class="button danger" disabled=move || busy.get() on:click=move |_| save(true)>{t("Remove")}</button>
                    <button class="button" disabled=move || busy.get() on:click=check>{t("Check now")}</button>
                })}
                <button class="button primary" disabled=move || busy.get() on:click=move |_| save(false)>{t("Save mailbox")}</button>
            </div>
        </details>
    }
}
