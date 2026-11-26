//! Right pane (or the quick-look window): the entry reader. The layout
//! follows the entry's view: articles get the long-form layout, social posts
//! an author header and media grid, pictures a gallery, videos a player and
//! podcasts an episode card with show notes and transcript.

use leptos::{html, prelude::*};
use lumen_types::*;
use wasm_bindgen::JsCast;

use crate::tf;

use crate::{
    ai::Pending,
    commands::{self, toggle_full_text},
    components::{
        media::{Attachments, MediaGrid, PlayCover, TranscriptView, cover_image},
        views::avatar_for,
    },
    i18n::t,
    icons::{I, Icon},
    media::{
        Slide, SlideKind, VideoSrc, clock, duration_of, human_duration, image_slides, video_source,
    },
    state::{App, Modal, Pane, Source, app},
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

/// Every image of the open entry: the ones in the article body (in order),
/// then media items that aren't in the body.
pub fn gallery_slides(app: App) -> Vec<Slide> {
    let Some(id) = app.selected.get_untracked() else {
        return vec![];
    };
    let mut slides: Vec<Slide> = vec![];
    if let Ok(imgs) = document().query_selector_all(".reader-scroll .prose img") {
        for i in 0..imgs.length() {
            let Some(img) = imgs
                .get(i)
                .and_then(|n| n.dyn_into::<web_sys::HtmlImageElement>().ok())
            else {
                continue;
            };
            // Skip tracking pixels and icons.
            if img.natural_width() > 0 && img.natural_width() < 48 {
                continue;
            }
            let src = img.current_src();
            let original = img
                .get_attribute("data-original")
                .unwrap_or_else(|| src.clone());
            if src.is_empty() || slides.iter().any(|s| s.original == original) {
                continue;
            }
            slides.push(Slide {
                kind: SlideKind::Image,
                src,
                original,
                preview: None,
                width: (img.natural_width() > 0).then(|| img.natural_width()),
                height: (img.natural_height() > 0).then(|| img.natural_height()),
                blurhash: None,
                caption: img.get_attribute("alt").filter(|a| !a.trim().is_empty()),
                entry_id: Some(id),
            });
        }
    }
    let media = app
        .cache
        .with_untracked(|c| c.get(&id).map(|e| (e.media.clone(), e.title.clone())));
    if let Some((media, title)) = media {
        for s in image_slides(&media, title, Some(id), app.proxy_images.get_untracked()) {
            if !slides.iter().any(|x| x.original == s.original) {
                slides.push(s);
            }
        }
    }
    slides
}

pub fn open_gallery(app: App, at_original: Option<String>) {
    let slides = gallery_slides(app);
    if slides.is_empty() {
        app.toast(t("No images in this entry"));
        return;
    }
    let i = at_original
        .and_then(|o| slides.iter().position(|s| s.original == o || s.src == o))
        .unwrap_or(0);
    // Viewing the gallery shouldn't re-mark anything; slides carry the id.
    app.lightbox
        .set(Some(crate::state::Lightbox { slides, index: i }));
}

#[component]
pub fn Reader(#[prop(optional)] peek: bool) -> impl IntoView {
    let app = app();
    let entry = Memo::new(move |_| {
        app.selected
            .get()
            .and_then(|id| app.cache.with(|c| c.get(&id).cloned()))
    });
    let body = NodeRef::<html::Div>::new();
    let toc: RwSignal<Vec<crate::reader_extras::Heading>> = RwSignal::new(vec![]);
    let header_hidden = RwSignal::new(false);
    let last_scroll = StoredValue::new(0);
    let scroller = NodeRef::<html::Div>::new();
    let tab = RwSignal::new(0u8); // podcasts: 0 = notes, 1 = transcript

    // Summary and auto-translation when an entry opens, once the AI settings
    // are known too: a saved copy of the entry can arrive before them.
    Effect::new(move |prev: Option<Option<i64>>| {
        let id = entry.with(|e| e.as_ref().map(|e| e.id));
        if !app.ai.loaded.get() {
            return None;
        }
        if let Some(id) = id
            && prev.flatten() != Some(id)
        {
            untrack(|| app.ai.on_open(app, id));
        }
        id
    });

    // After the article renders: route images through the proxy, lazy-load
    // them, open links in a new tab, and drop inline styles if switched off.
    Effect::new(move |prev: Option<Option<i64>>| {
        let id = entry.with(|e| e.as_ref().map(|e| e.id));
        let proxy = app.proxy_images.get();
        let keep_styles = app.ui.with(|u| u.render_inline_styles);
        let spotlights = app.ui.with(|u| u.spotlights.clone());
        let code_hl = app.ui.with(|u| u.code_highlight);
        app.show_full_text.track();
        tab.track();
        // The translated body replaces the original: process it too.
        if let Some(id) = id {
            app.ai.translated.with(|t| t.contains(&id));
            app.ai
                .articles
                .with(|a| matches!(a.get(&id), Some(Pending::Ready(_))));
        }
        if prev.flatten() != id
            && let Some(el) = scroller.get_untracked()
        {
            el.set_scroll_top(0);
        }
        if id.is_none() {
            return id;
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
                    if src.starts_with("http") {
                        img.set_attribute("data-original", &src).ok();
                        if proxy {
                            img.remove_attribute("srcset").ok();
                            img.set_src(&proxied(&src, true));
                        }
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
            crate::spotlight::highlight_dom(&spotlights, &root);
            if code_hl {
                crate::reader_extras::highlight_code(&root);
            }
            toc.set(crate::reader_extras::headings(&root));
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
        id
    });

    // Highlights of the open entry: load them, and mark them whenever the
    // article (or its translation, or the list) changes.
    Effect::new(move |prev: Option<Option<i64>>| {
        let id = entry.with(|e| e.as_ref().map(|e| e.id));
        if prev.flatten() != id {
            app.highlights.set(vec![]);
            if let Some(id) = id {
                leptos::task::spawn_local(async move {
                    if let Ok(list) = crate::api::highlights(id).await
                        && app.selected.get_untracked() == Some(id)
                    {
                        app.highlights.set(list);
                    }
                });
            }
        }
        id
    });
    Effect::new(move |_| {
        let list = app.highlights.get();
        app.show_full_text.track();
        app.ai.translated.track();
        app.ai.articles.track();
        tab.track();
        request_animation_frame(move || {
            if let Some(root) = body.get_untracked() {
                crate::highlights::apply(&root, &list);
            }
        });
    });

    // Click an image in the article to open it in the gallery.
    let on_prose_click = move |ev: web_sys::MouseEvent| {
        // Links to other sites: ask first when the warning is on.
        if let Some(href) = ev
            .target()
            .and_then(|t| t.dyn_into::<web_sys::Element>().ok())
            .and_then(|t| t.closest("a[href]").ok().flatten())
            .and_then(|a| a.dyn_into::<web_sys::HtmlAnchorElement>().ok())
            .map(|a| a.href())
            && crate::reader_extras::needs_confirmation(app, &href)
        {
            ev.prevent_default();
            crate::reader_extras::confirm_open(app, href);
            return;
        }
        // A highlight: go to its note.
        if let Some(id) = ev
            .target()
            .and_then(|t| t.dyn_into::<web_sys::Element>().ok())
            .and_then(|t| t.closest("mark.hl").ok().flatten())
            .and_then(|m| m.get_attribute("data-hl"))
        {
            if let Some(note) = document()
                .get_element_by_id(&format!("hl-note-{id}"))
                .and_then(|e| e.dyn_into::<web_sys::HtmlElement>().ok())
            {
                note.scroll_into_view();
                let _ = note.focus();
            }
            return;
        }
        let Some(img) = ev
            .target()
            .and_then(|t| t.dyn_into::<web_sys::HtmlImageElement>().ok())
        else {
            return;
        };
        if img.closest("a[href]").ok().flatten().is_some() {
            return;
        }
        ev.prevent_default();
        open_gallery(
            app,
            img.get_attribute("data-original")
                .or(Some(img.current_src())),
        );
    };

    view! {
        <section class="reader" class:in-peek=peek aria-label=t("Article") on:click=move |_| if !peek { app.focus.set(Pane::Reader) }>
            {move || match (app.selected.get(), entry.get()) {
                (None, _) => view! { <ReaderEmpty /> }.into_any(),
                (Some(_), None) => view! {
                    <div class="reader-skeleton" aria-busy="true"><span></span><span></span><span></span><span></span></div>
                }.into_any(),
                (Some(_), Some(e)) => {
                    let id = e.id;
                    let feed = e.feed_id.and_then(|f| app.feed(f));
                    let view_type = feed.as_ref().map(|f| f.view_type).unwrap_or_else(|| app.view.get_untracked());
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
                    let has_images = e.media.iter().any(|m| m.kind == MediaKind::Image)
                        || original.as_deref().is_some_and(|h| h.contains("<img"));
                    let description = e.description.clone().unwrap_or_default();
                    view! {
                        <header class="reader-bar" class:bar-hidden=move || header_hidden.get() && app.ui.with(|u| u.auto_hide_reader_header)>
                            {if peek {
                                view! {
                                    <button class="icon-btn" aria-label=t("Close (Esc)") title=t("Close (Esc)") on:click=move |ev| { ev.stop_propagation(); app.modal.set(Modal::None); }>
                                        <Icon i=I::X />
                                    </button>
                                }.into_any()
                            } else {
                                view! {
                                    <button class="icon-btn mobile-back" aria-label=t("Back to list") on:click=move |ev| { ev.stop_propagation(); app.focus.set(Pane::List); }>
                                        <Icon i=I::Back />
                                    </button>
                                }.into_any()
                            }}
                            <div class="bar-group">
                                <button data-action="star" class="icon-btn" class:on=starred title=t("Star (S)") aria-pressed=starred.to_string() on:click=move |_| app.toggle_star(id)>
                                    <Icon i=if starred { I::StarFilled } else { I::Star } />
                                </button>
                                <button data-action="later" class="icon-btn" class:on=later title=t("Read later (B)") aria-pressed=later.to_string() on:click=move |_| app.toggle_read_later(id)>
                                    <Icon i=if later { I::BookmarkFilled } else { I::Bookmark } />
                                </button>
                                <button data-action="read" class="icon-btn" title=if read { t("Mark unread (M)") } else { t("Mark read (M)") } on:click=move |_| app.toggle_read(id)>
                                    <Icon i=if read { I::Circle } else { I::Check } />
                                </button>
                                <span class="bar-sep"></span>
                                <button data-action="full_text" class="icon-btn text-btn" class:on=full title=t("Full text from the website (F)") aria-pressed=move || full().to_string()
                                    on:click=move |_| toggle_full_text(app, id)>
                                    <Icon i=I::Article size=16 /><span>{t("Full text")}</span>
                                </button>
                                {url_frame.is_some().then(|| view! {
                                    <button data-action="website" class="icon-btn" class:on=website title=t("View website here (W)") aria-pressed=move || website().to_string()
                                        on:click=move |_| commands::run(app, "entry.website")>
                                        <Icon i=I::Layers />
                                    </button>
                                })}
                                {has_images.then(|| view! {
                                    <button data-action="gallery" class="icon-btn" title=t("Image gallery (I)") aria-label=t("Image gallery") on:click=move |_| open_gallery(app, None)>
                                        <Icon i=I::Gallery />
                                    </button>
                                })}
                                <Show when=move || app.ai.ready(AiTask::Chat)>
                                    <span class="bar-sep"></span>
                                    <button data-action="summary" class="icon-btn" title=t("Summarize with AI") aria-label=t("Summarize with AI")
                                        on:click=move |_| app.ai.summarize(app, id, app.ai.summaries.with_untracked(|s| matches!(s.get(&id), Some(Pending::Ready(_)))), false)>
                                        <Icon i=I::Sparkle />
                                    </button>
                                </Show>
                                <button data-action="read_aloud" class="icon-btn" title=t("Read aloud (⇧⌘V)") aria-label=t("Read aloud") on:click=move |_| app.ai.read_aloud(app, id)>
                                    <Icon i=I::Speak />
                                </button>
                                <Show when=move || app.ai.ready(AiTask::Chat)>
                                    <button data-action="translate" class="icon-btn" class:on=move || app.ai.translated.with(|t| t.contains(&id)) title=t("Translate (Shift+T)") aria-label=t("Translate")
                                        aria-pressed=move || app.ai.translated.with(|t| t.contains(&id)).to_string()
                                        on:click=move |_| app.ai.toggle_translation(app, id)>
                                        <Icon i=I::Translate />
                                    </button>
                                </Show>
                            </div>
                            <div class="bar-group">
                                <button data-action="prev" class="icon-btn" title=t("Previous entry (←)") aria-label=t("Previous entry") on:click=move |_| app.step_entry(-1)><Icon i=I::Back /></button>
                                <button data-action="next" class="icon-btn" title=t("Next entry (→)") aria-label=t("Next entry") on:click=move |_| app.step_entry(1)><span class="flip-x"><Icon i=I::Back /></span></button>
                                <span class="bar-sep"></span>
                                {url_copy.map(|u| view! {
                                    <button data-action="copy_link" class="icon-btn" title=t("Copy link (C)") aria-label=t("Copy link") on:click=move |_| { copy_to_clipboard(&u); app.toast(t("Link copied")); }>
                                        <Icon i=I::Link />
                                    </button>
                                })}
                                <button data-action="save" class="icon-btn" title=t("Save to… (Shift+S)") aria-label=t("Save to") on:click=move |ev: web_sys::MouseEvent| {
                                    app.save_menu.set(Some((id, ev.client_x() as f64 - 200.0, ev.client_y() as f64 + 16.0)));
                                }>
                                    <Icon i=I::Bookmark />
                                </button>
                                <button data-action="share" class="icon-btn" title=t("Share (⌥⌘S)") aria-label=t("Share") on:click=move |_| commands::run(app, "entry.share")>
                                    <Icon i=I::Upload />
                                </button>
                                {url_open.map(|u| view! {
                                    <button data-action="open" class="icon-btn" title=t("Open in browser (V)") aria-label=t("Open in browser") on:click=move |_| open_in_new_tab(&u)>
                                        <Icon i=I::External />
                                    </button>
                                })}
                            </div>
                        </header>
                        {move || if website() {
                            let u = url.clone().unwrap_or_default();
                            // One sentence with the button in the middle.
                            let note = t("Some sites refuse to be shown inside other pages. If this stays blank, use {link}.");
                            let (before, after) = note.split_once("{link}").map(|(b, a)| (b.to_string(), a.to_string())).unwrap_or((note.clone(), String::new()));
                            view! {
                                <div class="website">
                                    <p class="website-note">{before}<button class="link" on:click={ let u = u.clone(); move |_| open_in_new_tab(&u) }>{t("Open in browser")}</button>{after}</p>
                                    <iframe src=u title=t("Original website") sandbox="allow-scripts allow-same-origin allow-popups allow-forms" referrerpolicy="no-referrer"></iframe>
                                </div>
                            }.into_any()
                        } else {
                            let html = if full() { readable.clone().or(original.clone()) } else { original.clone().or(readable.clone()) };
                            let e = e.clone();
                            let author = e.author.clone();
                            let author_url = e.author_url.clone();
                            let title_text = e.title.clone().unwrap_or_else(|| t("Untitled"));
                            let title_url = e.url.clone();
                            let categories = e.categories.clone();
                            let lang = e.language.clone();
                            let path = path.clone();
                            let feed_name = feed_name.clone();
                            let description = description.clone();
                            let url_host = url.clone();
                            let proxy = app.proxy_images.get_untracked();
                            let social = view_type == ViewType::Social;
                            let pictures = view_type == ViewType::Pictures;
                            let audio_view = e.audio().is_some();
                            let video = (view_type == ViewType::Videos || (!audio_view && view_type != ViewType::Pictures))
                                .then(|| video_source(e.url.as_deref(), &e.media, &e.attachments, app.ui.with_untracked(|u| u.autoplay_video), proxy))
                                .flatten()
                                .filter(|_| view_type == ViewType::Videos || html.as_deref().is_none_or(|h| !h.contains("<iframe") && !h.contains("<video")));
                            let gallery = if pictures {
                                image_slides(&e.media, e.title.clone(), Some(id), proxy)
                            } else if social {
                                // Images that the post body doesn't already show.
                                image_slides(&e.media, e.title.clone(), Some(id), proxy)
                                    .into_iter()
                                    .filter(|s| html.as_deref().is_none_or(|h| !h.contains(s.original.as_str())))
                                    .collect()
                            } else {
                                vec![]
                            };
                            let hide_body_media = pictures && !gallery.is_empty();
                            let wide_media = pictures || video.is_some();
                            // A transcript from the feed, or one made by speech-to-text.
                            let feed_transcript = e.transcript().is_some();
                            let ai_transcript = RwSignal::new(false);
                            let transcribing = RwSignal::new(false);
                            if audio_view && !feed_transcript && app.ai.ready(AiTask::Transcription) {
                                leptos::task::spawn_local(async move {
                                    if crate::api::transcript(id).await.is_ok() { ai_transcript.try_set(true); }
                                });
                            }
                            let has_transcript = move || feed_transcript || ai_transcript.get();
                            let transcribe = move |_| {
                                transcribing.set(true);
                                leptos::task::spawn_local(async move {
                                    match crate::api::transcribe(id).await {
                                        Ok(_) => { ai_transcript.try_set(true); tab.set(1); }
                                        Err(e) => app.error(tf!("Couldn't transcribe: {error}", error = e.message)),
                                    }
                                    transcribing.try_set(false);
                                });
                            };
                            let translation = move || {
                                if !app.ai.translated.with(|t| t.contains(&id)) {
                                    return None;
                                }
                                app.ai.articles.with(|a| a.get(&id).cloned())
                            };
                            let tr_title = move || match translation() {
                                Some(Pending::Ready(t)) => t.title,
                                _ => None,
                            };
                            let body_view = move || {
                                let translated = match translation() {
                                    Some(Pending::Ready(t)) => if app.ai.bilingual() { t.bilingual.or(t.content) } else { t.content },
                                    _ => None,
                                };
                                let status = match translation() {
                                    Some(Pending::Loading) => Some(view! { <p class="ai-status" aria-live="polite"><Icon i=I::Translate size=14 />{t("Translating…")}</p> }.into_any()),
                                    Some(Pending::Failed(e)) => Some(view! { <p class="ai-status error" role="alert">{tf!("Translation failed: {error}", error = e)}</p> }.into_any()),
                                    _ => None,
                                };
                                let content = match translated.or(html.clone()) {
                                    Some(h) => view! { <div class="prose" class:hide-media=hide_body_media node_ref=body inner_html=h on:click=on_prose_click></div> }.into_any(),
                                    None => view! { <div class="prose" node_ref=body><p>{description.clone()}</p></div> }.into_any(),
                                };
                                view! { {status}{content} }
                            };
                            view! {
                                <div class="reader-scroll" node_ref=scroller on:scroll=move |_| {
                                    if let Some(el) = scroller.get_untracked() {
                                        let top = el.scroll_top();
                                        let prev = last_scroll.get_value();
                                        if (top - prev).abs() > 8 {
                                            header_hidden.set(top > prev && top > 80);
                                            last_scroll.set_value(top);
                                        }
                                    }
                                }>
                                    <article class="article" class:social-layout=social class:wide-media=wide_media lang=lang>
                                        <nav class="article-source" aria-label=t("Breadcrumb")>
                                            {path.into_iter().map(|(fid, name)| view! {
                                                <button class="crumb" on:click=move |_| { app.modal.set(Modal::None); app.select_source(Source::Folder(fid)); }>{name}</button>
                                                <span class="crumb-sep" aria-hidden="true">"›"</span>
                                            }).collect_view()}
                                            {feed_name.clone().map(|n| view! {
                                                <button class="crumb feed" on:click=move |_| if let Some(f) = feed_id { app.modal.set(Modal::None); app.select_source(Source::Feed(f)); }>{n}</button>
                                            })}
                                            {url_host.as_deref().map(|u| view! { <span class="host">{host(u)}</span> })}
                                            {feed.as_ref().is_some_and(|f| f.is_rsshub).then(|| view! { <span class="chip rsshub" title=t("This feed is generated by RSSHub")>{t("via RSSHub")}</span> })}
                                        </nav>
                                        {video.map(|v| view! { <VideoHero src=v /> })}
                                        {(pictures && !gallery.is_empty()).then(|| view! { <div class="hero-gallery"><MediaGrid slides=gallery.clone() /></div> })}
                                        {if audio_view {
                                            view! { <EpisodeCard entry=e.clone() /> }.into_any()
                                        } else if social {
                                            let avatar = avatar_for(app, e.author_avatar.as_deref(), e.feed_id);
                                            let who = author.clone().or(feed_name.clone()).unwrap_or_default();
                                            view! {
                                                <header class="social-head">
                                                    <span class="avatar large" aria-hidden="true">
                                                        <span class="avatar-initial">{who.chars().next().unwrap_or('•').to_uppercase().to_string()}</span>
                                                        {avatar.map(|a| view! { <img src=a alt="" /> })}
                                                    </span>
                                                    <div>
                                                        {match author_url.clone() {
                                                            Some(u) => view! { <a class="sc-author" href=u target="_blank" rel="noopener noreferrer">{who}</a> }.into_any(),
                                                            None => view! { <strong class="sc-author">{who}</strong> }.into_any(),
                                                        }}
                                                        <div class="article-meta meta-inline"><time>{full_date(ts)}</time>
                                                            {title_url.clone().map(|u| view! { <a href=u target="_blank" rel="noopener noreferrer">{t("Original post")}</a> })}
                                                        </div>
                                                    </div>
                                                </header>
                                            }.into_any()
                                        } else {
                                            view! {
                                                <h1 class="article-title" class:translated-only=move || tr_title().is_some() && !app.ai.bilingual()>
                                                    {match title_url {
                                                        Some(u) => view! { <a href=u target="_blank" rel="noopener noreferrer"><crate::spotlight::Spot text=title_text /></a> }.into_any(),
                                                        None => view! { <span><crate::spotlight::Spot text=title_text /></span> }.into_any(),
                                                    }}
                                                    {move || tr_title().map(|t| view! { <span class="title-tr">{t}</span> })}
                                                </h1>
                                                <div class="article-meta">
                                                    {author.map(|a| match author_url {
                                                        Some(u) => view! { <a href=u target="_blank" rel="noopener noreferrer">{a}</a> }.into_any(),
                                                        None => view! { <span>{a}</span> }.into_any(),
                                                    })}
                                                    <time>{full_date(ts)}</time>
                                                    {full().then(|| view! { <span class="badge">{t("Full text")}</span> })}
                                                </div>
                                            }.into_any()
                                        }}
                                        <AiSummaryCard id=id />
                                        {move || (audio_view && has_transcript()).then(|| view! {
                                            <div class="tabs" role="tablist" aria-label=t("Episode")>
                                                <button role="tab" class:on=move || tab.get() == 0 aria-selected=move || (tab.get() == 0).to_string() on:click=move |_| tab.set(0)>{t("Show notes")}</button>
                                                <button role="tab" class:on=move || tab.get() == 1 aria-selected=move || (tab.get() == 1).to_string() on:click=move |_| tab.set(1)>{t("Transcript")}</button>
                                            </div>
                                        })}
                                        {move || (audio_view && !has_transcript() && app.ai.ready(AiTask::Transcription)).then(|| view! {
                                            <p class="transcribe-row">
                                                <button class="button" disabled=move || transcribing.get() on:click=transcribe>
                                                    <Icon i=I::Sparkle size=15 />{move || if transcribing.get() { t("Transcribing… (this can take a few minutes)") } else { t("Transcribe with AI") }}
                                                </button>
                                            </p>
                                        })}
                                        {move || if audio_view && has_transcript() && tab.get() == 1 {
                                            view! { <TranscriptView entry_id=id /> }.into_any()
                                        } else {
                                            ().into_any()
                                        }}
                                        <div class:hidden=move || audio_view && has_transcript() && tab.get() == 1>
                                            <crate::reader_extras::Toc headings=toc />
                                            {body_view}
                                            {(social && !gallery.is_empty()).then(|| view! { <MediaGrid slides=gallery /> })}
                                        </div>
                                        <Attachments entry=e.clone() />
                                        {(!categories.is_empty()).then(|| view! {
                                            <ul class="tags" role="list">{categories.into_iter().map(|c| view! { <li>{c}</li> }).collect_view()}</ul>
                                        })}
                                        <HighlightList />
                                        <RelatedEntries id=id />
                                        <div class="article-end">
                                            <button class="button" on:click=move |_| app.step_entry(1)>{t("Next entry")}<kbd>"→"</kbd></button>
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

/// Name and label of a highlight colour (`HIGHLIGHT_COLORS` ids).
fn color_label(c: &str) -> (String, String) {
    match c {
        "yellow" => (t("Yellow"), t("Yellow highlight")),
        "green" => (t("Green"), t("Green highlight")),
        "blue" => (t("Blue"), t("Blue highlight")),
        "pink" => (t("Pink"), t("Pink highlight")),
        "purple" => (t("Purple"), t("Purple highlight")),
        other => (other.to_string(), tf!("{color} highlight", color = other)),
    }
}

/// The open entry's highlights, with notes.
#[component]
fn HighlightList() -> impl IntoView {
    let app = app();
    let set_note = move |id: i64, note: String| {
        leptos::task::spawn_local(async move {
            let p = HighlightPatch {
                note: Some(note),
                color: None,
            };
            match crate::api::update_highlight(id, &p).await {
                Ok(h) => app.highlights.update(|l| {
                    if let Some(x) = l.iter_mut().find(|x| x.id == id) {
                        *x = h;
                    }
                }),
                Err(e) => app.error(e.message),
            }
        });
    };
    let set_color = move |id: i64, color: &'static str| {
        leptos::task::spawn_local(async move {
            let p = HighlightPatch {
                note: None,
                color: Some(color.into()),
            };
            if let Ok(h) = crate::api::update_highlight(id, &p).await {
                app.highlights.update(|l| {
                    if let Some(x) = l.iter_mut().find(|x| x.id == id) {
                        *x = h;
                    }
                });
            }
        });
    };
    move || {
        (!app.highlights.with(|h| h.is_empty())).then(|| view! {
            <aside class="highlights" aria-label=t("Highlights")>
                <h3>{t("Highlights")}</h3>
                <ul role="list">
                    {app.highlights.get().into_iter().map(|h| {
                        let id = h.id;
                        view! {
                            <li class=format!("hl-item hl-{}", h.color)>
                                <button class="hl-quote" title=t("Show in the article") on:click=move |_| {
                                    if let Some(m) = document().query_selector(&format!("mark[data-hl=\"{id}\"]")).ok().flatten() {
                                        m.scroll_into_view();
                                    }
                                }>{h.text.clone()}</button>
                                <textarea id=format!("hl-note-{id}") rows="1" placeholder=t("Add a note…") aria-label=t("Note")
                                    prop:value=h.note.clone() on:change=move |ev| set_note(id, event_target_value(&ev))></textarea>
                                <div class="hl-actions">
                                    {HIGHLIGHT_COLORS.iter().map(|c| {
                                        let c = *c;
                                        view! { <button class=format!("hl-dot hl-{c}") class:on=h.color == c aria-label=color_label(c).1 title=color_label(c).0
                                            on:click=move |_| set_color(id, c)></button> }
                                    }).collect_view()}
                                    <button class="icon-btn small" aria-label=t("Delete highlight") title=t("Delete") on:click=move |_| {
                                        leptos::task::spawn_local(async move {
                                            if crate::api::delete_highlight(id).await.is_ok() {
                                                app.highlights.update(|l| l.retain(|x| x.id != id));
                                            }
                                        });
                                    }><Icon i=I::Trash size=13 /></button>
                                </div>
                            </li>
                        }
                    }).collect_view()}
                </ul>
            </aside>
        })
    }
}

/// Similar entries (semantic search), below the article.
#[component]
fn RelatedEntries(id: i64) -> impl IntoView {
    let app = app();
    let items = RwSignal::new(Vec::<SemanticHit>::new());
    if app.ai.semantic_ready() {
        leptos::task::spawn_local(async move {
            if let Ok(r) = crate::api::related(id).await {
                items.set(r.into_iter().filter(|h| h.score > 0.3).collect());
            }
        });
    }
    move || {
        (!items.with(|i| i.is_empty())).then(|| view! {
            <aside class="related" aria-label=t("Related entries")>
                <h3>{t("Related")}</h3>
                <ul role="list">
                    {items.get().into_iter().map(|h| {
                        let eid = h.entry.id;
                        let feed = h.entry.feed_id.and_then(|f| app.feed(f)).map(|f| f.display_title().to_string()).unwrap_or_default();
                        view! {
                            <li><button class="link" on:click=move |_| { app.ensure_cached(eid); app.activate_entry(eid); }>
                                {h.entry.title.clone().unwrap_or_else(|| t("Untitled"))}</button>
                                <small class="muted">{feed}</small></li>
                        }
                    }).collect_view()}
                </ul>
            </aside>
        })
    }
}

/// The AI summary at the top of an entry.
#[component]
fn AiSummaryCard(id: i64) -> impl IntoView {
    let app = app();
    let state = move || app.ai.summaries.with(|s| s.get(&id).cloned());
    move || {
        state().map(|st| {
            let body = match st {
                Pending::Loading => view! {
                    <div class="ai-summary-body loading" aria-busy="true"><span></span><span></span><span></span></div>
                }
                .into_any(),
                Pending::Ready(s) => view! {
                    <div class="ai-summary-body prose" inner_html=s.html></div>
                    <footer class="ai-summary-foot"><span>{s.model}</span>
                        <button class="link" on:click=move |_| app.ai.summarize(app, id, true, false)>{t("Regenerate")}</button></footer>
                }
                .into_any(),
                Pending::Failed(e) => view! {
                    <p class="error" role="alert">{e}</p>
                    <footer class="ai-summary-foot"><button class="link" on:click=move |_| app.ai.summarize(app, id, false, false)>{t("Try again")}</button></footer>
                }
                .into_any(),
            };
            view! {
                <aside class="ai-summary" aria-label=t("AI summary")>
                    <header><Icon i=I::Sparkle size=14 /><span>{t("AI summary")}</span>
                        <button class="icon-btn small" aria-label=t("Hide summary") title=t("Hide") on:click=move |_| app.ai.summaries.update(|s| { s.remove(&id); })><Icon i=I::X size=13 /></button>
                    </header>
                    {body}
                </aside>
            }
        })
    }
}

/// Inline player at the top of a video entry.
#[component]
fn VideoHero(src: VideoSrc) -> impl IntoView {
    let autoplay = app().ui.with_untracked(|u| u.autoplay_video);
    view! {
        <div class="video-hero">
            {match src {
                VideoSrc::Embed { url, .. } => view! {
                    <iframe src=url title=t("Video player")
                        allow="autoplay; fullscreen; picture-in-picture; encrypted-media"
                        sandbox="allow-scripts allow-same-origin allow-presentation allow-popups"
                        referrerpolicy="strict-origin-when-cross-origin" allowfullscreen=true></iframe>
                }.into_any(),
                VideoSrc::Direct { url, poster } => view! {
                    <video src=url controls playsinline preload="metadata" autoplay=autoplay poster=poster.unwrap_or_default()></video>
                }.into_any(),
            }}
        </div>
    }
}

/// Podcast episode header: artwork, play / resume and progress.
#[component]
fn EpisodeCard(entry: Entry) -> impl IntoView {
    let app = app();
    let id = entry.id;
    let p = app.player;
    let image = cover_image(app, &entry.media, entry.feed_id);
    let duration = duration_of(&entry.media, &entry.attachments);
    let resume = entry
        .play_position
        .filter(|_| entry.play_completed_at.is_none());
    let played = entry.play_completed_at.is_some();
    let ts = entry.published_at.unwrap_or(entry.inserted_at);
    let feed = entry
        .feed_id
        .and_then(|f| app.feed(f))
        .map(|f| f.display_title().to_string());
    view! {
        <header class="episode">
            <PlayCover entry_id=id image=image large=true />
            <div class="episode-text">
                <h1 class="article-title small">{entry.title.clone().unwrap_or_else(|| t("Untitled episode"))}</h1>
                <div class="article-meta meta-inline">
                    {feed.map(|f| view! { <span>{f}</span> })}
                    <time>{full_date(ts)}</time>
                    {duration.map(|d| view! { <span>{human_duration(d)}</span> })}
                    {played.then(|| view! { <span class="badge">{t("Played")}</span> })}
                </div>
                <button class="button primary" on:click=move |_| p.play(app, id, None)>
                    {move || {
                        let current = p.is_current(id);
                        let playing = current && p.playing.get();
                        let label = if playing {
                            t("Pause")
                        } else if current {
                            t("Resume")
                        } else {
                            match resume {
                                Some(r) if r > 1.0 => tf!("Resume from {time}", time = clock(r)),
                                _ => t("Play episode"),
                            }
                        };
                        view! { <Icon i=if playing { I::Pause } else { I::Play } size=15 /><span>{label}</span> }
                    }}
                </button>
            </div>
        </header>
    }
}

#[component]
fn ReaderEmpty() -> impl IntoView {
    let app = app();
    let ready = move || app.ai.ready(AiTask::Chat);
    view! {
        <div class="reader-empty">
            <div class="mark" aria-hidden="true"></div>
            <p>{t("Pick something to read.")}</p>
            <p class="hint"><kbd>"j"</kbd>" / "<kbd>"k"</kbd>" "{t("move")}" · "<kbd>"s"</kbd>" "{t("star")}" · "<kbd>"⌘K"</kbd>" "{t("commands")}" · "<kbd>"?"</kbd>" "{t("shortcuts")}</p>
            <div class="ai-actions">
                <Show when=ready fallback=move || view! {
                    <button class="starter" on:click=move |_| app.modal.set(Modal::Settings(crate::state::SettingsTab::Ai))><Icon i=I::Sparkle size=15 />{t("Set up AI (your own key or a local model)")}</button>
                }>
                    <button class="starter" on:click=move |_| commands::run(app, "ai.summarize_timeline")><Icon i=I::Sparkle size=15 />{t("Summarize this timeline")}</button>
                    <button class="starter" on:click=move |_| commands::run(app, "timeline.ai_rank")><Icon i=I::Sparkle size=15 />{t("Sort by importance")}</button>
                    <button class="starter" on:click=move |_| crate::components::chat::ask(app, "Look at what I follow and recommend a few new feeds I'd likely enjoy. Explain each pick in one line and offer to subscribe.".into(), None, true)><Icon i=I::Plus size=15 />{t("Suggest feeds")}</button>
                    <button class="starter" on:click=move |_| app.modal.set(Modal::Settings(crate::state::SettingsTab::Ai))><Icon i=I::Edit size=15 />{t("Personalize AI")}</button>
                </Show>
            </div>
        </div>
    }
}

/// The toolbar shown over a text selection in the reader.
#[component]
pub fn SelectionBar() -> impl IntoView {
    let app = app();
    let pos = RwSignal::new(None::<(f64, f64, String)>);
    let _ = window_event_listener(leptos::ev::mouseup, move |ev| {
        let in_prose = ev
            .target()
            .and_then(|t| t.dyn_into::<web_sys::Element>().ok())
            .and_then(|t| t.closest(".reader .prose, .peek .prose").ok().flatten())
            .is_some();
        let on_bar = ev
            .target()
            .and_then(|t| t.dyn_into::<web_sys::Element>().ok())
            .and_then(|t| t.closest(".selection-bar").ok().flatten())
            .is_some();
        if on_bar {
            return;
        }
        let sel = window().get_selection().ok().flatten();
        let text = sel
            .as_ref()
            .and_then(|s| s.to_string().as_string())
            .unwrap_or_default();
        if !in_prose || text.trim().chars().count() < 2 {
            pos.set(None);
            return;
        }
        let rect = sel
            .and_then(|s| s.get_range_at(0).ok())
            .map(|r| r.get_bounding_client_rect());
        if let Some(r) = rect {
            pos.set(Some((
                r.left() + r.width() / 2.0,
                r.top(),
                text.trim().to_string(),
            )));
        }
    });
    move || {
        pos.get().map(|(x, y, text)| {
            let t1 = text.clone();
            let t2 = text.clone();
            let top = (y - 44.0).max(8.0);
            view! {
                <div class="selection-bar" role="toolbar" aria-label=t("Selection") style:left=format!("{x}px") style:top=format!("{top}px")>
                    <button on:click=move |_| { copy_to_clipboard(&t1); app.toast(t("Copied")); pos.set(None); }><Icon i=I::Link size=14 />{t("Copy")}</button>
                    <button on:mousedown=|ev| ev.prevent_default() on:click={
                        let quote = text.clone();
                        move |_| {
                            let source = app.selected.get_untracked()
                                .and_then(|id| app.cache.with_untracked(|c| c.get(&id).and_then(|e| e.title.clone())))
                                .unwrap_or_else(|| "Lumen".into());
                            crate::reader_extras::quote_card(app, quote.clone(), source);
                            pos.set(None);
                        }
                    }><Icon i=I::Upload size=14 />{t("Quote card")}</button>
                    {app.selected.get_untracked().map(|id| view! {
                        <button on:mousedown=|ev| ev.prevent_default() on:click=move |_| {
                            let sel = window().get_selection().ok().flatten();
                            let range = sel.as_ref().and_then(|s| s.get_range_at(0).ok());
                            let root = range.as_ref().and_then(|r| r.common_ancestor_container().ok())
                                .and_then(|n| if n.node_type() == web_sys::Node::ELEMENT_NODE { n.dyn_into::<web_sys::Element>().ok() } else { n.parent_element() })
                                .and_then(|e| e.closest(".prose").ok().flatten());
                            let (Some(range), Some(root)) = (range, root) else { return };
                            let (text, prefix, suffix) = crate::highlights::capture(&root, &range);
                            pos.set(None);
                            if let Some(s) = sel { let _ = s.remove_all_ranges(); }
                            leptos::task::spawn_local(async move {
                                let input = HighlightInput { text, prefix, suffix, ..Default::default() };
                                match crate::api::create_highlight(id, &input).await {
                                    Ok(h) => app.highlights.update(|l| l.push(h)),
                                    Err(e) => app.error(e.message),
                                }
                            });
                        }><Icon i=I::Edit size=14 />{t("Highlight")}</button>
                    })}
                    <button on:click=move |_| {
                        let quoted: String = t2.lines().map(|l| format!("> {l}\n")).collect();
                        let ctx = app.selected.get_untracked().map(|id| ChatContext { entry_id: Some(id), ..Default::default() });
                        crate::components::chat::ask(app, format!("{quoted}\n"), ctx, false);
                        pos.set(None);
                    }><Icon i=I::Sparkle size=14 />{t("Ask AI")}</button>
                    {app.selected.get_untracked().map(|id| view! {
                        <button on:mousedown=|ev| ev.prevent_default() on:click=move |_| {
                            app.save_menu.set(Some((id, (x - 100.0).max(8.0), top + 40.0)));
                            pos.set(None);
                        }><Icon i=I::Bookmark size=14 />{t("Save to…")}</button>
                    })}
                    {app.selected.get_untracked().map(|id| {
                        let t3 = text.clone();
                        view! {
                            <button on:click=move |_| {
                                if let Some(u) = app.cache.with_untracked(|c| c.get(&id).and_then(|e| e.url.clone())) {
                                    let link = format!("{u}#:~:text={}", js_sys::encode_uri_component(&t3.chars().take(80).collect::<String>()));
                                    copy_to_clipboard(&link);
                                    app.toast(t("Link to this passage copied"));
                                }
                                pos.set(None);
                            }><Icon i=I::Upload size=14 />{t("Share")}</button>
                        }
                    })}
                </div>
            }
        })
    }
}
