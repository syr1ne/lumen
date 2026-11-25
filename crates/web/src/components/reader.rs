//! Right pane: the article reader.

use leptos::{html, prelude::*};
use lumen_types::*;
use wasm_bindgen::JsCast;

use crate::{
    icons::{I, Icon},
    state::{Pane, Source, app},
    util::{copy_to_clipboard, full_date, host, open_in_new_tab, proxied},
};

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
    // them, and open links in a new tab.
    Effect::new(move |_| {
        let id = entry.with(|e| e.as_ref().map(|e| e.id));
        let proxy = app.proxy_images.get();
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
        });
    });

    view! {
        <section class="reader" aria-label="Article">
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
                    let url = e.url.clone();
                    let url_open = url.clone();
                    let url_copy = url.clone();
                    let ts = e.published_at.unwrap_or(e.inserted_at);
                    let html = e.content_readable.clone().or(e.content_html.clone());
                    let starred = e.starred_at.is_some();
                    let later = e.read_later_at.is_some();
                    let read = e.read_at.is_some();
                    let audio: Vec<Attachment> = e.attachments.iter().filter(|a| a.mime.as_deref().is_some_and(|m| m.starts_with("audio/"))).cloned().collect();
                    view! {
                        <header class="reader-bar">
                            <button class="icon-btn mobile-only" aria-label="Back to list" on:click=move |_| app.focus.set(Pane::List)>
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
                            </div>
                            <div class="bar-group">
                                {url_copy.map(|u| view! {
                                    <button class="icon-btn" title="Copy link" aria-label="Copy link" on:click=move |_| { copy_to_clipboard(&u); app.toast("Link copied"); }>
                                        <Icon i=I::Link />
                                    </button>
                                })}
                                {url_open.map(|u| view! {
                                    <button class="icon-btn" title="Open original (V)" aria-label="Open original" on:click=move |_| open_in_new_tab(&u)>
                                        <Icon i=I::External />
                                    </button>
                                })}
                            </div>
                        </header>
                        <div class="reader-scroll" node_ref=scroller>
                            <article class="article" lang=e.language.clone()>
                                <div class="article-source">
                                    {feed_name.map(|n| view! {
                                        <button class="link" on:click=move |_| if let Some(f) = feed_id { app.select_source(Source::Feed(f)); }>{n}</button>
                                    })}
                                    {url.as_deref().map(|u| view! { <span class="host">{host(u)}</span> })}
                                </div>
                                <h1 class="article-title">
                                    {match e.url.clone() {
                                        Some(u) => view! { <a href=u target="_blank" rel="noopener noreferrer">{e.title.clone().unwrap_or_else(|| "Untitled".into())}</a> }.into_any(),
                                        None => view! { <span>{e.title.clone().unwrap_or_else(|| "Untitled".into())}</span> }.into_any(),
                                    }}
                                </h1>
                                <div class="article-meta">
                                    {e.author.clone().map(|a| match e.author_url.clone() {
                                        Some(u) => view! { <a href=u target="_blank" rel="noopener noreferrer">{a}</a> }.into_any(),
                                        None => view! { <span>{a}</span> }.into_any(),
                                    })}
                                    <time>{full_date(ts)}</time>
                                </div>
                                {(!audio.is_empty()).then(|| view! {
                                    <div class="attachments">
                                        {audio.into_iter().map(|a| view! { <audio controls preload="none" src=a.url></audio> }).collect_view()}
                                    </div>
                                })}
                                {match html {
                                    Some(h) => view! { <div class="prose" node_ref=body inner_html=h></div> }.into_any(),
                                    None => view! {
                                        <div class="prose" node_ref=body>
                                            <p>{e.description.clone().unwrap_or_default()}</p>
                                        </div>
                                    }.into_any(),
                                }}
                                {(!e.categories.is_empty()).then(|| view! {
                                    <ul class="tags" role="list">{e.categories.iter().map(|c| view! { <li>{c.clone()}</li> }).collect_view()}</ul>
                                })}
                            </article>
                        </div>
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
            <p class="hint"><kbd>"J"</kbd>" / "<kbd>"K"</kbd>" move · "<kbd>"S"</kbd>" star · "<kbd>"⌘K"</kbd>" commands · "<kbd>"?"</kbd>" shortcuts"</p>
        </div>
    }
}
