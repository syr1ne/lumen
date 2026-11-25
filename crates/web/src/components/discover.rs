//! Discover: browse and search the RSSHub route catalogue (with a form for
//! route parameters), follow a public Lumen list, create inboxes and turn a
//! web page into a feed.

use leptos::{prelude::*, task::spawn_local};
use lumen_types::*;

use crate::{
    api,
    components::overlays::ModalShell,
    i18n::t,
    icons::{I, Icon},
    state::{Modal, app},
    tf,
    util::open_in_new_tab,
};

#[derive(Debug, Clone, Copy, PartialEq)]
enum Tab {
    Rsshub,
    List,
    Scrape,
    Inbox,
}

const LANGS: [(&str, &str); 6] = [
    ("all", "All languages"),
    ("en", "English"),
    ("zh", "Chinese"),
    ("ja", "Japanese"),
    ("fr", "French"),
    ("de", "German"),
];

/// Fill a route path with parameter values; `None` if a required one is missing.
pub fn fill_route(path: &str, values: &[(String, String)]) -> Option<String> {
    let mut out = vec![];
    for seg in path.trim_start_matches('/').split('/') {
        match seg.strip_prefix(':') {
            Some(p) => {
                let optional = p.ends_with('?');
                let name: String = p
                    .chars()
                    .take_while(|c| c.is_alphanumeric() || *c == '_')
                    .collect();
                let v = values
                    .iter()
                    .find(|(k, _)| *k == name)
                    .map(|(_, v)| v.trim().to_string())
                    .unwrap_or_default();
                if v.is_empty() {
                    if optional {
                        // Later optional parameters can't be given without this one.
                        break;
                    }
                    return None;
                }
                out.push(v);
            }
            None => out.push(seg.to_string()),
        }
    }
    Some(format!("rsshub://{}", out.join("/")))
}

#[component]
pub fn DiscoverDialog() -> impl IntoView {
    let app = app();
    let tab = RwSignal::new(Tab::Rsshub);
    view! {
        <ModalShell title=t("Discover") wide=true>
            <div class="modal-body discover">
                <nav class="segmented discover-tabs" role="tablist" aria-label=t("Discover")>
                    {[(Tab::Rsshub, t("RSSHub routes")), (Tab::List, t("Follow a list")), (Tab::Scrape, t("Page to feed")), (Tab::Inbox, t("Inboxes"))].into_iter().map(|(tb, l)| view! {
                        <button role="tab" class:on=move || tab.get() == tb aria-selected=move || (tab.get() == tb).to_string() on:click=move |_| tab.set(tb)>{l}</button>
                    }).collect_view()}
                </nav>
                {move || match tab.get() {
                    Tab::Rsshub => view! { <RsshubBrowser /> }.into_any(),
                    Tab::List => view! { <FollowList /> }.into_any(),
                    Tab::Scrape => view! { <crate::components::scrape::ScrapeTool /> }.into_any(),
                    Tab::Inbox => view! {
                        <div class="discover-pane">
                            <p class="muted">{t("Inboxes collect entries that other services push to Lumen by webhook: newsletters through an email-to-webhook service, automations, scripts.")}</p>
                            <ul class="channel-list">
                                {app.collections.with_untracked(|c| c.inboxes.clone()).into_iter().map(|i| { let id = i.id; view! {
                                    <li class="channel"><div class="channel-text"><span>{i.title.clone()}</span><small>{i.handle.clone()}</small></div>
                                        <button class="button" on:click=move |_| app.modal.set(Modal::EditInbox(Some(id)))>{t("Manage")}</button></li>
                                }}).collect_view()}
                            </ul>
                            <button class="button primary" on:click=move |_| app.modal.set(Modal::EditInbox(None))><Icon i=I::Plus size=15 />{t("New inbox")}</button>
                        </div>
                    }.into_any(),
                }}
            </div>
        </ModalShell>
    }
}

#[component]
fn RsshubBrowser() -> impl IntoView {
    let app = app();
    let q = RwSignal::new(app.discover_query.get_untracked());
    let category = RwSignal::new(String::new());
    let lang = RwSignal::new(app.ui.with_untracked(|u| u.discover_language.clone()));
    let result = RwSignal::new(None::<Result<RouteSearch, String>>);
    let picked = RwSignal::new(None::<RsshubRoute>);
    let generation = StoredValue::new(0u32);
    let search = move || {
        let n = generation.get_value() + 1;
        generation.set_value(n);
        let (qq, c, l) = (
            q.get_untracked(),
            category.get_untracked(),
            lang.get_untracked(),
        );
        spawn_local(async move {
            // Small pause so typing doesn't fire a request per key.
            gloo_timers::future::TimeoutFuture::new(220).await;
            if generation.try_get_value() != Some(n) {
                return;
            }
            let r = api::rsshub_routes(&qq, &c, &l).await.map_err(|e| e.message);
            if generation.try_get_value() == Some(n) {
                result.set(Some(r));
            }
        });
    };
    search();
    view! {
        <div class="discover-pane">
            <div class="import-tools">
                <input class="filter" type="search" placeholder=t("Search sites and routes: github, youtube, bilibili…") aria-label=t("Search RSSHub routes")
                    prop:value=move || q.get() on:input=move |ev| { q.set(event_target_value(&ev)); picked.set(None); search(); } />
                <select class="filter fm-status" aria-label=t("Language") on:change=move |ev| {
                    let v = event_target_value(&ev);
                    lang.set(v.clone());
                    app.update_ui(|u| u.discover_language = v);
                    search();
                }>
                    {LANGS.into_iter().map(|(v, l)| view! { <option value=v selected=move || lang.get() == v>{t(l)}</option> }).collect_view()}
                </select>
            </div>
            {move || match result.get() {
                None => view! { <p class="muted">{t("Loading the route list from your RSSHub instance…")}</p> }.into_any(),
                Some(Err(e)) => view! { <p class="error">{e}</p><p class="muted">{t("Check the RSSHub address in Settings › Feeds. You can still subscribe to any route as rsshub://namespace/route.")}</p> }.into_any(),
                Some(Ok(r)) => view! {
                    <div class="chips" role="group" aria-label=t("Categories")>
                        <button class="chip" class:on=move || category.get().is_empty() on:click=move |_| { category.set(String::new()); search(); }>{t("All")}</button>
                        {r.categories.iter().take(24).map(|(c, n)| {
                            let c2 = c.clone();
                            let c3 = c.clone();
                            view! { <button class="chip" class:on=move || category.get() == c2 on:click=move |_| { category.set(c3.clone()); search(); }>{format!("{c} {n}")}</button> }
                        }).collect_view()}
                    </div>
                    <p class="muted small-print">{match (r.total == 1, r.total > r.routes.len()) {
                        (true, false) => t("1 route"),
                        (true, true) => tf!("1 route, showing {shown}", shown = r.routes.len()),
                        (false, false) => tf!("{n} routes", n = r.total),
                        (false, true) => tf!("{n} routes, showing {shown}", n = r.total, shown = r.routes.len()),
                    }}</p>
                    <ul class="route-list" role="list">
                        {r.routes.into_iter().map(|route| {
                            let rt = route.clone();
                            view! {
                                <li><button class="route-item" class:on=move || picked.with(|p| p.as_ref().is_some_and(|p| p.path == rt.path)) on:click=move |_| picked.set(Some(route.clone()))>
                                    <span class="route-name">{route.namespace_name.clone()}" · "{route.name.clone()}</span>
                                    <code>{route.path.clone()}</code>
                                </button></li>
                            }
                        }).collect_view()}
                    </ul>
                }.into_any(),
            }}
            {move || picked.get().map(|r| view! { <RouteForm route=r /> })}
        </div>
    }
}

#[component]
fn RouteForm(route: RsshubRoute) -> impl IntoView {
    let app = app();
    let values = RwSignal::new(
        route
            .params
            .iter()
            .map(|p| (p.name.clone(), p.default.clone().unwrap_or_default()))
            .collect::<Vec<_>>(),
    );
    let path = route.path.clone();
    let built = Memo::new(move |_| values.with(|v| fill_route(&path, v)));
    let docs = route
        .categories
        .first()
        .map(|c| format!("https://docs.rsshub.app/routes/{c}"))
        .unwrap_or_else(|| "https://docs.rsshub.app/".into());
    view! {
        <div class="route-form">
            <h3>{route.namespace_name.clone()}" · "{route.name.clone()}</h3>
            {route.description.clone().map(|d| view! { <p class="muted">{d}</p> })}
            <div class="form-grid">
                {route.params.iter().enumerate().map(|(i, p)| {
                    let label = format!("{}{}", p.name, if p.required { " *" } else { "" });
                    let options = p.options.clone();
                    view! {
                        <label>{label}
                            {if options.is_empty() {
                                view! { <input type="text" placeholder=p.default.clone().unwrap_or_default()
                                    prop:value=move || values.with(|v| v[i].1.clone())
                                    on:input=move |ev| { let x = event_target_value(&ev); values.update(|v| v[i].1 = x); } /> }.into_any()
                            } else {
                                view! { <select on:change=move |ev| { let x = event_target_value(&ev); values.update(|v| v[i].1 = x); }>
                                    <option value="">{t("(default)")}</option>
                                    {options.into_iter().map(|(v, l)| { let v2 = v.clone(); view! { <option value=v selected=move || values.with(|x| x[i].1 == v2)>{l}</option> } }).collect_view()}
                                </select> }.into_any()
                            }}
                            {(!p.description.is_empty()).then(|| view! { <small class="muted">{p.description.clone()}</small> })}
                        </label>
                    }
                }).collect_view()}
            </div>
            {route.example.clone().map(|e| view! { <p class="muted small-print">{t("Example: ")}<code>{e}</code></p> })}
            <p class="route-preview"><code>{move || built.get().unwrap_or_else(|| t("fill in the required fields"))}</code></p>
            <div class="form-actions spread">
                <span class="muted small-print">
                    {(!route.maintainers.is_empty()).then(|| tf!("Route by {names} · ", names = route.maintainers.join(", ")))}
                    <button class="link" on:click=move |_| open_in_new_tab(&docs)>{t("RSSHub docs")}</button>
                </span>
                <button class="button primary" disabled=move || built.get().is_none() on:click=move |_| {
                    if let Some(u) = built.get_untracked() {
                        app.add_feed_prefill.set(Some(u));
                        app.modal.set(Modal::AddFeed);
                    }
                }>{t("Preview and follow")}</button>
            </div>
        </div>
    }
}

#[component]
fn FollowList() -> impl IntoView {
    let app = app();
    let url = RwSignal::new(String::new());
    let busy = RwSignal::new(false);
    let error = RwSignal::new(None::<String>);
    let import = move |_| {
        let u = url.get_untracked();
        busy.set(true);
        error.set(None);
        spawn_local(async move {
            let r = async {
                let xml = api::fetch_opml(&u).await.map_err(|e| e.message)?;
                api::opml_import(&OpmlImportRequest {
                    xml,
                    include: None,
                    folder_id: None,
                })
                .await
                .map_err(|e| e.message)
            }
            .await;
            busy.set(false);
            match r {
                Ok(rep) => {
                    app.toast(if rep.feeds_added == 1 {
                        t("Imported 1 feed")
                    } else {
                        tf!("Imported {n} feeds", n = rep.feeds_added)
                    });
                    app.reload_tree();
                    app.modal.set(Modal::None);
                }
                Err(e) => error.set(Some(e)),
            }
        });
    };
    let follow_rss = move |_| {
        let u = url.get_untracked();
        let u = u
            .trim()
            .trim_end_matches(".opml")
            .trim_end_matches(".json")
            .trim_end_matches(".rss")
            .to_string();
        app.add_feed_prefill.set(Some(format!("{u}.rss")));
        app.modal.set(Modal::AddFeed);
    };
    view! {
        <div class="discover-pane">
            <p class="muted">{t("Paste the address of a public Lumen list (…/public/lists/name), or any OPML file.")}</p>
            <div class="add-input">
                <Icon i=I::Layers />
                <input type="url" placeholder="https://reader.example.com/public/lists/rust" aria-label=t("List address")
                    prop:value=move || url.get() on:input=move |ev| url.set(event_target_value(&ev)) />
            </div>
            {move || error.get().map(|e| view! { <p class="error" role="alert">{e}</p> })}
            <div class="form-actions">
                <button class="button" disabled=move || busy.get() || !url.with(|u| u.contains("/public/lists/")) on:click=follow_rss
                    title=t("One feed with the list's latest entries")>{t("Follow as one feed")}</button>
                <button class="button primary" disabled=move || busy.get() || url.with(|u| u.trim().is_empty()) on:click=import
                    title=t("Subscribe to every feed in it")>{t("Import its feeds")}</button>
            </div>
        </div>
    }
}

#[cfg(test)]
mod tests {
    use super::fill_route;

    #[test]
    fn fills_routes() {
        let v = |pairs: &[(&str, &str)]| {
            pairs
                .iter()
                .map(|(a, b)| (a.to_string(), b.to_string()))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            fill_route(
                "/github/issue/:user/:repo/:state?",
                &v(&[("user", "a"), ("repo", "b")])
            )
            .as_deref(),
            Some("rsshub://github/issue/a/b")
        );
        assert_eq!(
            fill_route(
                "/github/issue/:user/:repo/:state?",
                &v(&[("user", "a"), ("repo", "b"), ("state", "closed")])
            )
            .as_deref(),
            Some("rsshub://github/issue/a/b/closed")
        );
        assert_eq!(
            fill_route("/github/issue/:user/:repo", &v(&[("user", "a")])),
            None
        );
        assert_eq!(
            fill_route("/x/:id{.+}?", &v(&[("id", "a/b")])).as_deref(),
            Some("rsshub://x/a/b")
        );
    }
}
