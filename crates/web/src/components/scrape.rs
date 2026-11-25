//! "Page to feed": turn a web page into a feed with CSS selectors, with a
//! live preview before subscribing.

use leptos::{prelude::*, task::spawn_local};
use lumen_types::*;

use crate::{
    api,
    i18n::t,
    state::{Modal, Source, app},
    tf,
    util::relative_time,
};

#[component]
pub fn ScrapeTool() -> impl IntoView {
    let app = app();
    let url = RwSignal::new(String::new());
    let cfg = RwSignal::new(ScrapeConfig {
        item: "article".into(),
        title: "h2".into(),
        link: "a".into(),
        ..Default::default()
    });
    let preview = RwSignal::new(None::<Result<ScrapePreview, String>>);
    let busy = RwSignal::new(false);
    let field = move |label: String,
                      placeholder: String,
                      get: fn(&ScrapeConfig) -> String,
                      set: fn(&mut ScrapeConfig, String)| {
        view! {
            <label>{label}<input type="text" placeholder=placeholder prop:value=move || cfg.with(get)
                on:input=move |ev| { let v = event_target_value(&ev); cfg.update(|c| set(c, v)); } /></label>
        }
    };
    let run_preview = move |_| {
        busy.set(true);
        let (u, c) = (url.get_untracked(), cfg.get_untracked());
        spawn_local(async move {
            preview.set(Some(
                api::scrape_preview(&u, &c).await.map_err(|e| e.message),
            ));
            busy.set(false);
        });
    };
    let follow = move |_| {
        busy.set(true);
        let req = SubscribeRequest {
            url: url.get_untracked(),
            folder_id: None,
            title: preview.with_untracked(|p| {
                p.as_ref()
                    .and_then(|p| p.as_ref().ok())
                    .and_then(|p| p.title.clone())
            }),
            view_type: Some(ViewType::Articles),
            hide_from_timeline: false,
            scrape: Some(cfg.get_untracked()),
        };
        spawn_local(async move {
            busy.set(false);
            match api::subscribe(&req).await {
                Ok(f) => {
                    app.toast(t("Following the page"));
                    app.reload_tree();
                    app.modal.set(Modal::None);
                    app.select_source(Source::Feed(f.id));
                }
                Err(e) => app.error(e.message),
            }
        });
    };
    view! {
        <div class="discover-pane">
            <p class="muted">{t("For sites without a feed: Lumen fetches the page on its usual schedule and turns each matching element into an entry. Use your browser's “Inspect” to find the selectors.")}</p>
            <div class="add-input">
                <input type="url" placeholder="https://example.com/news" aria-label=t("Page address")
                    prop:value=move || url.get() on:input=move |ev| url.set(event_target_value(&ev)) />
            </div>
            <div class="form-grid scrape-grid">
                {field(t("Each item (required)"), "article, li.post, .card".into(), |c| c.item.clone(), |c, v| c.item = v)}
                {field(t("Title"), t("h2 (empty: the item's text)"), |c| c.title.clone(), |c, v| c.title = v)}
                {field(t("Title attribute"), t("e.g. title"), |c| c.title_attr.clone(), |c, v| c.title_attr = v)}
                {field(t("Link"), t("a (empty: the item)"), |c| c.link.clone(), |c, v| c.link = v)}
                {field(t("Link attribute"), "href".into(), |c| c.link_attr.clone(), |c, v| c.link_attr = v)}
                {field(t("Description"), "p.summary".into(), |c| c.description.clone(), |c, v| c.description = v)}
                {field(t("Date"), "time".into(), |c| c.date.clone(), |c, v| c.date = v)}
                {field(t("Date attribute"), "datetime".into(), |c| c.date_attr.clone(), |c, v| c.date_attr = v)}
                {field(t("Body (HTML)"), ".content".into(), |c| c.content.clone(), |c, v| c.content = v)}
                {field(t("Encoding"), t("detect"), |c| c.encoding.clone(), |c, v| c.encoding = v)}
            </div>
            {move || preview.get().map(|p| match p {
                Ok(p) => view! {
                    <div class="test-result">
                        <p>{match (p.items.len(), p.title.as_ref()) {
                            (1, Some(page)) => tf!("Found 1 item on “{page}”", page = page),
                            (1, None) => t("Found 1 item"),
                            (n, Some(page)) => tf!("Found {n} items on “{page}”", n = n, page = page),
                            (n, None) => tf!("Found {n} items", n = n),
                        }}</p>
                        <ul>{p.items.into_iter().map(|i| view! {
                            <li>{i.title.unwrap_or_else(|| t("(no title)"))}
                                <small class="muted">{i.url.map(|u| format!(" · {u}")).unwrap_or_default()}{i.published_at.map(|at| format!(" · {}", relative_time(at))).unwrap_or_default()}</small></li>
                        }).collect_view()}</ul>
                    </div>
                }.into_any(),
                Err(e) => view! { <p class="error" role="alert">{e}</p> }.into_any(),
            })}
            <div class="form-actions">
                <button class="button" disabled=move || busy.get() || url.with(|u| u.trim().is_empty()) on:click=run_preview>{t("Preview")}</button>
                <button class="button primary" disabled=move || busy.get() || !preview.with(|p| matches!(p, Some(Ok(x)) if !x.items.is_empty())) on:click=follow>{t("Follow this page")}</button>
            </div>
        </div>
    }
}
