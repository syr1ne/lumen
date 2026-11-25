//! Subscribe flow: URL → discover → preview → choose folder/view/title → follow.

use leptos::{html, prelude::*, task::spawn_local};
use lumen_types::*;

use crate::{
    api,
    components::overlays::ModalShell,
    i18n::t,
    icons::{I, Icon},
    state::{Modal, Source, app, folder_options},
    tf,
    util::{host, relative_time},
};

#[derive(Clone, PartialEq)]
enum Step {
    Input,
    Choose(Vec<Candidate>),
    Preview(Box<FeedPreview>),
}

#[component]
pub fn AddFeed() -> impl IntoView {
    let app = app();
    let step = RwSignal::new(Step::Input);
    let busy = RwSignal::new(false);
    let error: RwSignal<Option<String>> = RwSignal::new(None);
    let url = RwSignal::new(String::new());
    let input = NodeRef::<html::Input>::new();
    Effect::new(move |_| {
        if let Some(el) = input.get() {
            let _ = el.focus();
        }
    });

    // Preselect the folder that's open in the sidebar.
    let folder: RwSignal<Option<i64>> = RwSignal::new(match app.source.get_untracked() {
        Source::Folder(id) => Some(id),
        Source::Feed(id) => app.feed(id).and_then(|f| f.folder_id),
        _ => None,
    });
    let view_type = RwSignal::new(app.view.get_untracked());
    let title = RwSignal::new(String::new());
    let hide = RwSignal::new(false);

    let load_preview = move |u: String| {
        busy.set(true);
        error.set(None);
        spawn_local(async move {
            match api::preview(&u).await {
                Ok(p) => {
                    view_type.set(p.suggested_view);
                    title.set(String::new());
                    step.set(Step::Preview(Box::new(p)));
                }
                Err(e) => error.set(Some(e.message)),
            }
            busy.set(false);
        });
    };

    let find = move || {
        let u = url.get_untracked().trim().to_string();
        if u.is_empty() {
            return;
        }
        // A word without a dot or scheme is a search term: look in Discover.
        if !u.contains('.') && !u.contains("://") && !u.starts_with("localhost") {
            app.discover_query.set(u);
            app.modal.set(Modal::Discover);
            return;
        }
        busy.set(true);
        error.set(None);
        spawn_local(async move {
            match api::discover(&u).await {
                Ok(c) if c.is_empty() => {
                    busy.set(false);
                    error.set(Some(t(
                        "No feed found on that page. Try the feed's own URL.",
                    )));
                }
                Ok(c) if c.len() == 1 => load_preview(c[0].url.clone()),
                Ok(c) => {
                    busy.set(false);
                    step.set(Step::Choose(c));
                }
                Err(e) => {
                    busy.set(false);
                    error.set(Some(e.message));
                }
            }
        });
    };

    // Opened from Discover with an address: look it up right away.
    if let Some(p) = app.add_feed_prefill.get_untracked() {
        app.add_feed_prefill.set(None);
        url.set(p);
        find();
    }

    let follow = move |p: FeedPreview| {
        busy.set(true);
        error.set(None);
        let req = SubscribeRequest {
            url: p.url.clone(),
            folder_id: folder.get_untracked(),
            title: Some(title.get_untracked()).filter(|t| !t.trim().is_empty()),
            view_type: Some(view_type.get_untracked()),
            hide_from_timeline: hide.get_untracked(),
            scrape: None,
        };
        spawn_local(async move {
            match api::subscribe(&req).await {
                Ok(f) => {
                    app.modal.set(Modal::None);
                    app.reload_tree();
                    app.view.set(f.view_type);
                    app.select_source(Source::Feed(f.id));
                    app.toast(tf!("Following {feed}", feed = f.display_title()));
                }
                Err(e) => {
                    busy.set(false);
                    error.set(Some(e.message));
                }
            }
        });
    };

    view! {
        <ModalShell title=t("Add a feed")>
            <div class="modal-body">
                <form class="add-input" on:submit=move |ev| { ev.prevent_default(); step.set(Step::Input); find(); }>
                    <Icon i=I::Rss />
                    <input node_ref=input type="text" inputmode="url" placeholder=t("Site, feed URL or rsshub://route")
                        aria-label=t("Feed or site address") autocomplete="off" spellcheck="false"
                        prop:value=move || url.get() on:input=move |ev| url.set(event_target_value(&ev)) />
                    <button class="button primary" type="submit" disabled=move || busy.get() || url.with(|u| u.trim().is_empty())>
                        {move || if busy.get() && matches!(step.get(), Step::Input) { t("Looking…") } else { t("Find") }}
                    </button>
                </form>
                {move || error.get().map(|e| view! { <p class="error" role="alert">{e}</p> })}

                {move || match step.get() {
                    Step::Input => view! {
                        <p class="muted small">{t("Paste a website (Lumen finds its feed), a feed URL (RSS, Atom, JSON Feed) or an RSSHub route like ")}<code>"rsshub://github/issue/rust-lang/rust"</code>{t(". Type a word to search RSSHub.")}</p>
                        <p class="muted small">{t("No feed? ")}<button class="link" on:click=move |_| app.modal.set(Modal::Discover)>{t("Discover")}</button>{t(" can browse RSSHub routes, follow a shared list or turn a web page into a feed.")}</p>
                    }.into_any(),
                    Step::Choose(cands) => view! {
                        <p class="muted">{t("This site has several feeds:")}</p>
                        <ul class="choices" role="list">
                            {cands.into_iter().map(|c| {
                                let u = c.url.clone();
                                view! {
                                    <li><button class="choice" on:click=move |_| load_preview(u.clone())>
                                        <strong>{c.title.clone().unwrap_or_else(|| host(&c.url))}</strong>
                                        <span class="muted small">{c.url.clone()}</span>
                                    </button></li>
                                }
                            }).collect_view()}
                        </ul>
                    }.into_any(),
                    Step::Preview(p) => {
                        let p = *p;
                        let already = p.already_subscribed;
                        let p_follow = p.clone();
                        view! {
                            <div class="preview">
                                <div class="preview-head">
                                    {p.image.clone().map(|i| view! { <img class="preview-img" src=crate::util::proxied(&i, true) alt="" /> })}
                                    <div>
                                        <h3>{p.title.clone().unwrap_or_else(|| host(&p.url))}</h3>
                                        <p class="muted small">{p.site_url.clone().map(|s| host(&s)).unwrap_or_else(|| host(&p.url))}" · "{tf!("{n} entries", n = p.entry_count)}
                                            {p.updates_per_week.map(|w| tf!(" · about {n} a week", n = if w >= 10.0 { format!("{w:.0}") } else { format!("{w:.1}") }))}</p>
                                    </div>
                                </div>
                                {p.description.clone().map(|d| view! { <p class="preview-desc">{d}</p> })}
                                <ul class="preview-recent" role="list">
                                    {p.recent.iter().map(|r| view! {
                                        <li><span>{r.title.clone().unwrap_or_else(|| t("Untitled"))}</span>
                                        {r.published_at.map(|at| view! { <time class="muted">{relative_time(at)}</time> })}</li>
                                    }).collect_view()}
                                </ul>
                                {match already {
                                    Some(id) => view! {
                                        <div class="form-actions">
                                            <p class="muted">{t("You already follow this feed.")}</p>
                                            <button class="button" on:click=move |_| { app.modal.set(Modal::None); app.select_source(Source::Feed(id)); }>{t("Open it")}</button>
                                        </div>
                                    }.into_any(),
                                    None => view! {
                                        <div class="form-grid">
                                            <label>{t("Name")}<input type="text" placeholder=p.title.clone().unwrap_or_default()
                                                prop:value=move || title.get() on:input=move |ev| title.set(event_target_value(&ev)) /></label>
                                            <label>{t("Folder")}
                                                <select on:change=move |ev| folder.set(event_target_value(&ev).parse().ok())>
                                                    <option value="" selected=move || folder.get().is_none()>{t("No folder")}</option>
                                                    {move || app.tree.with(folder_options).into_iter().map(|(id, name, depth)| view! {
                                                        <option value=id.to_string() selected=move || folder.get() == Some(id)>
                                                            {format!("{}{}", "\u{2003}".repeat(depth), name)}
                                                        </option>
                                                    }).collect_view()}
                                                </select>
                                            </label>
                                            <label>{t("View")}
                                                <select on:change=move |ev| view_type.set(ViewType::from_i64(event_target_value(&ev).parse().unwrap_or(0)))>
                                                    {ViewType::ALL.into_iter().map(|v| view! {
                                                        <option value=v.as_i64().to_string() selected=move || view_type.get() == v>{t(v.label())}</option>
                                                    }).collect_view()}
                                                </select>
                                            </label>
                                        </div>
                                        <label class="setting">
                                            <span class="setting-text"><span>{t("Hide from the All timeline")}</span><small>{t("Still shown when you open the feed.")}</small></span>
                                            <input type="checkbox" class="switch" prop:checked=move || hide.get() on:change=move |ev| hide.set(event_target_checked(&ev)) />
                                        </label>
                                        <div class="form-actions">
                                            <button class="button primary" disabled=move || busy.get() on:click=move |_| follow(p_follow.clone())>
                                                {move || if busy.get() { t("Following…") } else { t("Follow") }}
                                            </button>
                                        </div>
                                    }.into_any(),
                                }}
                            </div>
                        }.into_any()
                    }
                }}
            </div>
        </ModalShell>
    }
}
