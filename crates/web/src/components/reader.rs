//! Right pane: the article reader.

use leptos::{html, prelude::*};
use lumen_types::*;
use wasm_bindgen::JsCast;

use crate::{
    commands::{self, toggle_full_text},
    icons::{I, Icon},
    state::{App, Pane, Source, app},
    util::{copy_to_clipboard, full_date, host, open_in_new_tab, proxied},
};

/// Folder path down to the entry's feed, for the breadcrumb.
fn folder_path(app: App, folder_id: Option<i64>) -> Vec<(i64, String)> {
    let mut path = vec![];
    let mut cur = folder_id;
    let mut guard = 0;
    while let Some(id) = cur {
        let Some(f) = app.folder(id) else { break };
        path.push((f.id, f.name.clone()));
        cur = f.parent_id;
        guard += 1;
        if guard > 64 {
            break;
        }
    }
    path.reverse();
    path
}

#[component]
pub fn Reader() -> impl IntoView {
    let app = app();
    let entry = Memo::new(move |_| {
        app.selected
            .get()
            .and_then(|id| app.cache.with(|c| c.get(&id).cloned()))
    });
    let body = NodeRef::<html::Div>::new();
    let scroller = NodeRef::<html::Div>::new();

    // After the article renders: route images through the proxy, lazy-load
    // them, open links in a new tab, and drop inline styles if switched off.
    Effect::new(move |_| {
        let id = entry.with(|e| e.as_ref().map(|e| e.id));
        let proxy = app.proxy_images.get();
        let keep_styles = app.ui.with(|u| u.render_inline_styles);
        app.show_full_text.track();
        if let Some(el) = scroller.get_untracked() {
            el.set_scroll_top(0);
        }
        if id.is_none() {
            return;
        }
        request_animation_frame(move || {
            let Some(root) = body.get_untracked() else {
                return;
            };
            if let Ok(imgs) = root.query_selector_all("img") {
                for i in 0..imgs.length() {
                    let Some(img) = imgs
                        .get(i)
                        .and_then(|n| n.dyn_into::<web_sys::HtmlImageElement>().ok())
                    else {
                        continue;
                    };
                    img.set_attribute("loading", "lazy").ok();
                    img.set_attribute("decoding", "async").ok();
                    let src = img.get_attribute("src").unwrap_or_default();
                    if proxy && src.starts_with("http") {
                        img.remove_attribute("srcset").ok();
                        img.set_src(&proxied(&src, true));
                    }
                }
            }
            if let Ok(links) = root.query_selector_all("a[href]") {
                for i in 0..links.length() {
                    if let Some(a) = links
                        .get(i)
                        .and_then(|n| n.dyn_into::<web_sys::Element>().ok())
                    {
                        a.set_attribute("target", "_blank").ok();
                        a.set_attribute("rel", "noopener noreferrer nofollow").ok();
                    }
                }
            }
            if !keep_styles && let Ok(styled) = root.query_selector_all("[style]") {
                for i in 0..styled.length() {
                    if let Some(el) = styled
                        .get(i)
                        .and_then(|n| n.dyn_into::<web_sys::Element>().ok())
                    {
                        el.remove_attribute("style").ok();
                    }
                }
            }
        });
    });

    view! {
        <section class="reader" aria-label="Article" on:click=move |_| app.focus.set(Pane::Reader)>
            {move || match (app.selected.get(), entry.get()) {
                (None, _) => view! { <ReaderEmpty /> }.into_any(),
                (Some(_), None) => view! {
                    <div class="reader-skeleton" aria-busy="true"><span></span><span></span><span></span><span></span></div>
                }.into_any(),
                (Some(_), Some(e)) => {
                    let id = e.id;
                    let feed = e.feed_id.and_then(|f| app.feed(f));
                    let feed_name = feed.as_ref().map(|f| f.display_title().to_string());
                    let feed_id = e.feed_id;
                    let path = folder_path(app, feed.as_ref().and_then(|f| f.folder_id));
                    let url = e.url.clone();
                    let url_open = url.clone();
                    let url_copy = url.clone();
                    let url_frame = url.clone();
                    let ts = e.published_at.unwrap_or(e.inserted_at);
                    let full = move || app.show_full_text.with(|s| s.contains(&id));
                    let readable = e.content_readable.clone();
                    let original = e.content_html.clone();
                    let starred = e.starred_at.is_some();
                    let later = e.read_later_at.is_some();
                    let read = e.read_at.is_some();
                    let website = move || app.show_website.get() == Some(id);
                    let audio: Vec<Attachment> = e.attachments.iter()
                        .filter(|a| a.mime.as_deref().is_some_and(|m| m.starts_with("audio/")))
                        .cloned().collect();
                    let description = e.description.clone().unwrap_or_default();
                    view! {
                        <header class="reader-bar">
                            <button class="icon-btn mobile-back" aria-label="Back to list" on:click=move |ev| { ev.stop_propagation(); app.focus.set(Pane::List); }>
                                <Icon i=I::Back />
                            </button>
                            <div class="bar-group">
                                <button class="icon-btn" class:on=starred title="Star (S)" aria-pressed=starred.to_string() on:click=move |_| app.toggle_star(id)>
                                    <Icon i=if starred { I::StarFilled } else { I::Star } />
                                </button>
                                <button class="icon-btn" class:on=later title="Read later (B)" aria-pressed=later.to_string() on:click=move |_| app.toggle_read_later(id)>
                                    <Icon i=if later { I::BookmarkFilled } else { I::Bookmark } />
                                </button>
                                <button class="icon-btn" title=if read { "Mark unread (M)" } else { "Mark read (M)" } on:click=move |_| app.toggle_read(id)>
                                    <Icon i=if read { I::Circle } else { I::Check } />
                                </button>
                                <span class="bar-sep"></span>
                                <button class="icon-btn text-btn" class:on=full title="Full text from the website (F)" aria-pressed=move || full().to_string()
                                    on:click=move |_| toggle_full_text(app, id)>
                                    <Icon i=I::Article size=16 /><span>"Full text"</span>
                                </button>
                                {url_frame.is_some().then(|| view! {
                                    <button class="icon-btn" class:on=website title="View website here (W)" aria-pressed=move || website().to_string()
                                        on:click=move |_| commands::run(app, "entry.website")>
                                        <Icon i=I::Layers />
                                    </button>
                                })}
                            </div>
                            <div class="bar-group">
                                <button class="icon-btn" title="Previous entry (←)" aria-label="Previous entry" on:click=move |_| app.step_entry(-1)><Icon i=I::Back /></button>
                                <button class="icon-btn" title="Next entry (→)" aria-label="Next entry" on:click=move |_| app.step_entry(1)><span class="flip-x"><Icon i=I::Back /></span></button>
                                <span class="bar-sep"></span>
                                {url_copy.map(|u| view! {
                                    <button class="icon-btn" title="Copy link (C)" aria-label="Copy link" on:click=move |_| { copy_to_clipboard(&u); app.toast("Link copied"); }>
                                        <Icon i=I::Link />
                                    </button>
                                })}
                                <button class="icon-btn" title="Share (⌥⌘S)" aria-label="Share" on:click=move |_| commands::run(app, "entry.share")>
                                    <Icon i=I::Upload />
                                </button>
                                {url_open.map(|u| view! {
                                    <button class="icon-btn" title="Open in browser (V)" aria-label="Open in browser" on:click=move |_| open_in_new_tab(&u)>
                                        <Icon i=I::External />
                                    </button>
                                })}
                            </div>
                        </header>
                        {move || if website() {
                            let u = url.clone().unwrap_or_default();
                            view! {
                                <div class="website">
                                    <p class="website-note">"Some sites refuse to be shown inside other pages. If this stays blank, use "<button class="link" on:click={ let u = u.clone(); move |_| open_in_new_tab(&u) }>"Open in browser"</button>"."</p>
                                    <iframe src=u title="Original website" sandbox="allow-scripts allow-same-origin allow-popups allow-forms" referrerpolicy="no-referrer"></iframe>
                                </div>
                            }.into_any()
                        } else {
                            let html = if full() { readable.clone().or(original.clone()) } else { original.clone().or(readable.clone()) };
                            let author = e.author.clone();
                            let author_url = e.author_url.clone();
                            let title_text = e.title.clone().unwrap_or_else(|| "Untitled".into());
                            let title_url = e.url.clone();
                            let categories = e.categories.clone();
                            let lang = e.language.clone();
                            let path = path.clone();
                            let feed_name = feed_name.clone();
                            let audio = audio.clone();
                            let description = description.clone();
                            let url_host = url.clone();
                            view! {
                                <div class="reader-scroll" node_ref=scroller>
                                    <article class="article" lang=lang>
                                        <nav class="article-source" aria-label="Breadcrumb">
                                            {path.into_iter().map(|(fid, name)| view! {
                                                <button class="crumb" on:click=move |_| app.select_source(Source::Folder(fid))>{name}</button>
                                                <span class="crumb-sep" aria-hidden="true">"›"</span>
                                            }).collect_view()}
                                            {feed_name.map(|n| view! {
                                                <button class="crumb feed" on:click=move |_| if let Some(f) = feed_id { app.select_source(Source::Feed(f)); }>{n}</button>
                                            })}
                                            {url_host.as_deref().map(|u| view! { <span class="host">{host(u)}</span> })}
                                        </nav>
                                        <h1 class="article-title">
                                            {match title_url {
                                                Some(u) => view! { <a href=u target="_blank" rel="noopener noreferrer">{title_text}</a> }.into_any(),
                                                None => view! { <span>{title_text}</span> }.into_any(),
                                            }}
                                        </h1>
                                        <div class="article-meta">
                                            {author.map(|a| match author_url {
                                                Some(u) => view! { <a href=u target="_blank" rel="noopener noreferrer">{a}</a> }.into_any(),
                                                None => view! { <span>{a}</span> }.into_any(),
                                            })}
                                            <time>{full_date(ts)}</time>
                                            {full().then(|| view! { <span class="badge">"Full text"</span> })}
                                        </div>
                                        {(!audio.is_empty()).then(|| view! {
                                            <div class="attachments">
                                                {audio.into_iter().map(|a| view! { <audio controls preload="none" src=a.url></audio> }).collect_view()}
                                            </div>
                                        })}
                                        {match html {
                                            Some(h) => view! { <div class="prose" node_ref=body inner_html=h></div> }.into_any(),
                                            None => view! { <div class="prose" node_ref=body><p>{description}</p></div> }.into_any(),
                                        }}
                                        {(!categories.is_empty()).then(|| view! {
                                            <ul class="tags" role="list">{categories.into_iter().map(|c| view! { <li>{c}</li> }).collect_view()}</ul>
                                        })}
                                        <div class="article-end">
                                            <button class="button" on:click=move |_| app.step_entry(1)>"Next entry"<kbd>"→"</kbd></button>
                                        </div>
                                    </article>
                                </div>
                            }.into_any()
                        }}
                    }.into_any()
                }
            }}
        </section>
    }
}

#[component]
fn ReaderEmpty() -> impl IntoView {
    view! {
        <div class="reader-empty">
            <div class="mark" aria-hidden="true"></div>
            <p>"Pick something to read."</p>
            <p class="hint"><kbd>"j"</kbd>" / "<kbd>"k"</kbd>" move · "<kbd>"s"</kbd>" star · "<kbd>"⌘K"</kbd>" commands · "<kbd>"?"</kbd>" shortcuts"</p>
        </div>
    }
}
