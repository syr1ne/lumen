//! List items for each view: social posts, picture tiles, video cards,
//! podcast rows and compact notifications. (Articles use `EntryRow` in
//! `timeline.rs`.) Layout positions come from the timeline.

use leptos::prelude::*;
use lumen_types::*;
use wasm_bindgen::JsCast;

use crate::tf;

use crate::{
    components::media::{MediaGrid, Pic, PlayCover, VideoPoster, cover_image, stream_slides},
    i18n::t,
    icons::{I, Icon},
    media::{clock, duration_of, human_duration, image_slides, video_source},
    state::{App, EntryMenu, app},
    util::{full_date, open_in_new_tab, proxied, relative_time},
};

/// A positioned box in the virtualised list.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

impl Rect {
    pub fn style(&self) -> String {
        format!(
            "top:{:.1}px;left:{:.1}px;width:{:.1}px;height:{:.1}px",
            self.y, self.x, self.w, self.h
        )
    }
}

pub fn feed_name(app: App, feed_id: Option<i64>) -> String {
    feed_id
        .and_then(|f| app.feed(f))
        .map(|f| f.display_title().to_string())
        .unwrap_or_default()
}

pub fn open_menu(app: App, id: i64, ev: &web_sys::MouseEvent) {
    ev.prevent_default();
    app.entry_menu.set(Some(EntryMenu {
        id,
        x: ev.client_x() as f64,
        y: ev.client_y() as f64,
    }));
}

/// Star / read later / read buttons shown on hover.
#[component]
pub fn RowActions(id: i64, read: bool, starred: bool, later: bool) -> impl IntoView {
    let app = app();
    view! {
        <div class="row-actions" on:click=|ev| ev.stop_propagation()>
            <button class="icon-btn small" title=t("Star (S)") aria-label=t("Star") on:click=move |_| app.toggle_star(id)>
                <Icon i=if starred { I::StarFilled } else { I::Star } size=15 />
            </button>
            <button class="icon-btn small" title=t("Read later (B)") aria-label=t("Read later") on:click=move |_| app.toggle_read_later(id)>
                <Icon i=if later { I::BookmarkFilled } else { I::Bookmark } size=15 />
            </button>
            <button class="icon-btn small" title=if read { t("Mark unread (M)") } else { t("Mark read (M)") } aria-label=t("Toggle read") on:click=move |_| app.toggle_read(id)>
                <Icon i=if read { I::Circle } else { I::Check } size=15 />
            </button>
        </div>
    }
}

fn title_of(e: &EntrySummary) -> String {
    e.title
        .clone()
        .or_else(|| e.description.clone())
        .unwrap_or_else(|| t("Untitled"))
}

// ── Audio ───────────────────────────────────────────────────────────────────

#[component]
pub fn AudioRow(rect: Rect, entry: EntrySummary) -> impl IntoView {
    let app = app();
    let id = entry.id;
    let ts = entry.published_at.unwrap_or(entry.inserted_at);
    let duration = duration_of(&entry.media, &entry.attachments);
    let image = cover_image(app, &entry.media, entry.feed_id);
    let has_audio = entry.audio().is_some();
    let (read, starred, later) = (
        entry.read_at.is_some(),
        entry.starred_at.is_some(),
        entry.read_later_at.is_some(),
    );
    let played = entry.play_completed_at.is_some();
    let progress = match (entry.play_position, duration) {
        (Some(p), Some(d)) if d > 0 && !played => Some((p / d as f64).clamp(0.0, 1.0)),
        _ => None,
    };
    let left = match (entry.play_position, duration) {
        (Some(p), Some(d)) if !played => Some((d as f64 - p).max(0.0)),
        _ => None,
    };
    view! {
        <article role="listitem" class="entry-row audio-row" class:read=read
            class:selected=move || app.selected.get() == Some(id)
            style=format!("top:{:.1}px;height:{:.1}px", rect.y, rect.h)
            on:contextmenu=move |ev| open_menu(app, id, &ev)
            on:click=move |ev| { ev.stop_propagation(); app.activate_entry(id); }>
            <span class="unread-mark"></span>
            {if has_audio {
                view! { <PlayCover entry_id=id image=image /> }.into_any()
            } else {
                view! { <div class="play-cover">{image.map(|i| view! { <Pic src=i /> })}</div> }.into_any()
            }}
            <div class="entry-text">
                <div class="entry-meta">
                    <span class="feed-name">{feed_name(app, entry.feed_id)}</span>
                    <span class="sep">"·"</span>
                    <time title=full_date(ts)>{relative_time(ts)}</time>
                    {duration.map(|d| view! { <span class="sep">"·"</span><span>{human_duration(d)}</span> })}
                    {starred.then(|| view! { <span class="flag star" title=t("Starred")><Icon i=I::StarFilled size=12 /></span> })}
                </div>
                <h2 class="entry-title two-line"><crate::spotlight::Spot text=title_of(&entry) /></h2>
                <div class="episode-state">
                    {played.then(|| view! { <span class="played"><Icon i=I::Check size=12 />" "{t("Played")}</span> })}
                    {progress.map(|p| view! {
                        <span class="progress" aria-label=tf!("{percent}% played", percent = format!("{:.0}", p * 100.0))><span style=format!("width:{:.1}%", p * 100.0)></span></span>
                    })}
                    {left.map(|l| view! { <span class="left">{tf!("{time} left", time = clock(l))}</span> })}
                </div>
            </div>
            <RowActions id=id read=read starred=starred later=later />
        </article>
    }
}

// ── Notifications ───────────────────────────────────────────────────────────

#[component]
pub fn NotificationRow(rect: Rect, entry: EntrySummary) -> impl IntoView {
    let app = app();
    let id = entry.id;
    let ts = entry.published_at.unwrap_or(entry.inserted_at);
    let icon = entry
        .feed_id
        .and_then(|f| app.feed(f))
        .and_then(|f| f.image)
        .map(|i| proxied(&i, app.proxy_images.get_untracked()));
    let (read, starred, later) = (
        entry.read_at.is_some(),
        entry.starred_at.is_some(),
        entry.read_later_at.is_some(),
    );
    view! {
        <article role="listitem" class="entry-row notif-row" class:read=read
            class:selected=move || app.selected.get() == Some(id)
            style=format!("top:{:.1}px;height:{:.1}px", rect.y, rect.h)
            on:contextmenu=move |ev| open_menu(app, id, &ev)
            on:click=move |ev| { ev.stop_propagation(); app.activate_entry(id); }>
            <span class="unread-mark"></span>
            <span class="notif-icon">
                {match icon {
                    Some(i) => view! { <Pic src=i /> }.into_any(),
                    None => view! { <Icon i=I::Bell size=15 /> }.into_any(),
                }}
            </span>
            <div class="entry-text">
                <h2 class="entry-title"><crate::spotlight::Spot text=title_of(&entry) /></h2>
                <div class="entry-meta">
                    <span class="feed-name">{feed_name(app, entry.feed_id)}</span>
                    {starred.then(|| view! { <span class="flag star"><Icon i=I::StarFilled size=12 /></span> })}
                </div>
            </div>
            <time class="notif-time" title=full_date(ts)>{relative_time(ts)}</time>
            <RowActions id=id read=read starred=starred later=later />
        </article>
    }
}

// ── Pictures ────────────────────────────────────────────────────────────────

/// Caption height under picture tiles (px).
pub const PICTURE_CAPTION_H: f64 = 46.0;

#[component]
pub fn PictureTile(rect: Rect, entry: EntrySummary, image_only: bool) -> impl IntoView {
    let app = app();
    let id = entry.id;
    let ts = entry.published_at.unwrap_or(entry.inserted_at);
    let proxy = app.proxy_images.get_untracked();
    let images: Vec<&Media> = entry
        .media
        .iter()
        .filter(|m| m.kind == MediaKind::Image)
        .collect();
    let count = images.len();
    let first = images.first().map(|m| {
        (
            proxied(m.preview_url.as_deref().unwrap_or(&m.url), proxy),
            m.blurhash.clone(),
        )
    });
    let (read, starred) = (entry.read_at.is_some(), entry.starred_at.is_some());
    let title = title_of(&entry);
    let open = move |ev: web_sys::MouseEvent| {
        ev.stop_propagation();
        app.selected.set(Some(id));
        let (slides, start) = stream_slides(app, id, false);
        if slides.is_empty() {
            app.activate_entry(id);
        } else {
            app.open_lightbox(slides, start);
        }
    };
    view! {
        <article role="listitem" class="tile picture-tile" class:read=read
            class:selected=move || app.selected.get() == Some(id)
            style=rect.style()
            on:contextmenu=move |ev| open_menu(app, id, &ev)
            on:click=open>
            <div class="tile-media">
                {match first {
                    Some((src, hash)) => view! { <Pic src=src blurhash=hash.unwrap_or_default() /> }.into_any(),
                    None => view! { <p class="tile-text">{title.clone()}</p> }.into_any(),
                }}
                {(count > 1).then(|| view! { <span class="count-badge"><Icon i=I::Gallery size=12 />{count}</span> })}
                {(!read).then(|| view! { <span class="tile-unread" aria-label=t("Unread")></span> })}
            </div>
            {(!image_only).then(|| view! {
                <div class="tile-caption">
                    <span class="tile-title" title=title.clone()><crate::spotlight::Spot text=title.clone() /></span>
                    <span class="tile-meta">{feed_name(app, entry.feed_id)}" · "<time title=full_date(ts)>{relative_time(ts)}</time></span>
                </div>
            })}
            <div class="tile-actions" on:click=|ev| ev.stop_propagation()>
                <button class="icon-btn small" title=t("Star (S)") aria-label=t("Star") on:click=move |_| app.toggle_star(id)>
                    <Icon i=if starred { I::StarFilled } else { I::Star } size=15 />
                </button>
                <button class="icon-btn small" title=t("Quick look (P)") aria-label=t("Open entry") on:click=move |_| app.activate_entry(id)>
                    <Icon i=I::Article size=15 />
                </button>
            </div>
        </article>
    }
}

// ── Videos ──────────────────────────────────────────────────────────────────

/// Caption height under video cards (px).
pub const VIDEO_CAPTION_H: f64 = 64.0;

#[component]
pub fn VideoCard(rect: Rect, entry: EntrySummary) -> impl IntoView {
    let app = app();
    let id = entry.id;
    let ts = entry.published_at.unwrap_or(entry.inserted_at);
    let proxy = app.proxy_images.get_untracked();
    let src = video_source(
        entry.url.as_deref(),
        &entry.media,
        &entry.attachments,
        false,
        proxy,
    );
    let poster = src
        .as_ref()
        .and_then(|s| s.poster().map(String::from))
        .or_else(|| cover_image(app, &entry.media, None));
    let direct = match &src {
        Some(crate::media::VideoSrc::Direct { url, .. }) => Some(url.clone()),
        _ => None,
    };
    let duration = duration_of(&entry.media, &entry.attachments);
    let (read, starred) = (entry.read_at.is_some(), entry.starred_at.is_some());
    let title = title_of(&entry);
    let hovering = RwSignal::new(false);
    let hover_token = StoredValue::new(0u32);
    let play = move |ev: web_sys::MouseEvent| {
        ev.stop_propagation();
        app.selected.set(Some(id));
        let (slides, start) = stream_slides(app, id, true);
        if slides.is_empty() {
            app.activate_entry(id);
        } else {
            app.open_lightbox(slides, start);
        }
    };
    view! {
        <article role="listitem" class="tile video-card" class:read=read
            class:selected=move || app.selected.get() == Some(id)
            style=rect.style()
            on:contextmenu=move |ev| open_menu(app, id, &ev)
            on:click=move |ev| { ev.stop_propagation(); app.activate_entry(id); }>
            <div class="tile-media video-thumb" on:click=play
                on:mouseenter=move |_| {
                    if direct.is_none() || !app.ui.with_untracked(|u| u.autoplay_video) || !crate::util::has_hover() { return; }
                    let t = hover_token.get_value().wrapping_add(1);
                    hover_token.set_value(t);
                    set_timeout(move || if hover_token.try_get_value() == Some(t) { hovering.try_set(true); },
                        std::time::Duration::from_millis(450));
                }
                on:mouseleave=move |_| { hover_token.try_update_value(|t| *t = t.wrapping_add(1)); hovering.set(false); }>
                {poster.map(|p| view! { <Pic src=p /> })}
                {move || (hovering.get()).then(|| {
                    let u = src.as_ref().and_then(|s| match s { crate::media::VideoSrc::Direct { url, .. } => Some(url.clone()), _ => None });
                    u.map(|u| view! { <video class="hover-preview" src=u muted=true autoplay=true loop=true playsinline=true preload="auto"></video> })
                })}
                <span class="play-badge"><Icon i=I::Play size=20 /></span>
                {duration.map(|d| view! { <span class="duration">{clock(d as f64)}</span> })}
                {(!read).then(|| view! { <span class="tile-unread" aria-label=t("Unread")></span> })}
            </div>
            <div class="tile-caption">
                <span class="tile-title two-line" title=title.clone()><crate::spotlight::Spot text=title.clone() /></span>
                <span class="tile-meta">{feed_name(app, entry.feed_id)}" · "<time title=full_date(ts)>{relative_time(ts)}</time>
                    {starred.then(|| view! { <span class="flag star"><Icon i=I::StarFilled size=11 /></span> })}
                </span>
            </div>
        </article>
    }
}

// ── Social ──────────────────────────────────────────────────────────────────

/// Visible text length of an HTML fragment (rough; for "is this long?").
fn text_len(html: &str) -> (usize, usize) {
    let mut n = 0;
    let mut in_tag = false;
    for c in html.chars() {
        match c {
            '<' => in_tag = true,
            '>' => in_tag = false,
            c if !in_tag && !c.is_whitespace() => n += 1,
            _ => {}
        }
    }
    let breaks =
        html.matches("<p").count() + html.matches("<br").count() + html.matches("<li").count();
    (n, breaks)
}

/// Open links inside post content in a new tab instead of opening the entry.
fn intercept_links(ev: web_sys::MouseEvent) {
    let Some(a) = ev
        .target()
        .and_then(|t| t.dyn_into::<web_sys::Element>().ok())
        .and_then(|el| el.closest("a[href]").ok().flatten())
    else {
        return;
    };
    ev.prevent_default();
    ev.stop_propagation();
    if let Some(href) = a.get_attribute("href")
        && (href.starts_with("http://") || href.starts_with("https://"))
    {
        open_in_new_tab(&href);
    }
}

pub fn avatar_for(app: App, author_avatar: Option<&str>, feed_id: Option<i64>) -> Option<String> {
    let proxy = app.proxy_images.get_untracked();
    author_avatar
        .map(String::from)
        .or_else(|| feed_id.and_then(|f| app.feed(f)).and_then(|f| f.image))
        .map(|u| proxied(&u, proxy))
}

#[component]
pub fn SocialCard(entry: EntrySummary) -> impl IntoView {
    let app = app();
    let id = entry.id;
    let ts = entry.published_at.unwrap_or(entry.inserted_at);
    let proxy = app.proxy_images.get_untracked();
    let feed = feed_name(app, entry.feed_id);
    let author = entry.author.clone().unwrap_or_else(|| feed.clone());
    let avatar = avatar_for(app, entry.author_avatar.as_deref(), entry.feed_id);
    let initial = author
        .chars()
        .next()
        .unwrap_or('•')
        .to_uppercase()
        .to_string();
    let content = entry.content.clone().unwrap_or_else(|| {
        // No body: show the plain-text description, escaped.
        let d = entry
            .description
            .clone()
            .or(entry.title.clone())
            .unwrap_or_default();
        format!(
            "<p>{}</p>",
            d.replace('&', "&amp;")
                .replace('<', "&lt;")
                .replace('>', "&gt;")
        )
    });
    let (chars, breaks) = text_len(&content);
    let long = chars > 420 || breaks > 6;
    let expanded = RwSignal::new(app.ui.with_untracked(|u| u.auto_expand_long_social));
    let slides = image_slides(&entry.media, entry.title.clone(), Some(id), proxy);
    let video = video_source(
        entry.url.as_deref(),
        &entry.media,
        &entry.attachments,
        false,
        proxy,
    );
    let has_media = !slides.is_empty() || video.is_some();
    let (read, starred, later) = (
        entry.read_at.is_some(),
        entry.starred_at.is_some(),
        entry.read_later_at.is_some(),
    );
    let url = entry.url.clone();
    let title = entry.title.clone();
    // Highlight Spotlight matches in the post body once it's in the DOM.
    let body = NodeRef::<leptos::html::Div>::new();
    Effect::new(move |_| {
        if let Some(el) = body.get() {
            let rules = app.ui.with_untracked(|u| u.spotlights.clone());
            crate::spotlight::highlight_dom(&rules, &el);
        }
    });
    view! {
        <article role="listitem" class="social-card" class:read=read data-entry=id.to_string()
            class:selected=move || app.selected.get() == Some(id)
            on:contextmenu=move |ev| open_menu(app, id, &ev)
            on:click=move |ev| { ev.stop_propagation(); app.activate_entry(id); }>
            <span class="avatar" aria-hidden="true">
                <span class="avatar-initial">{initial}</span>
                {avatar.map(|a| view! { <Pic src=a /> })}
            </span>
            <div class="sc-body">
                <header class="sc-head">
                    <strong class="sc-author">{author.clone()}</strong>
                    {(author != feed && !feed.is_empty()).then(|| view! { <span class="sc-feed">{feed.clone()}</span> })}
                    <span class="sep">"·"</span>
                    <time title=full_date(ts)>{relative_time(ts)}</time>
                    {(!read).then(|| view! { <span class="sc-unread" aria-label=t("Unread")></span> })}
                </header>
                <div class="sc-content" node_ref=body class:clamped=move || long && !expanded.get() class:hide-media=has_media
                    class:hidden=move || !app.ai.bilingual() && app.ai.list.with(|m| m.get(&id).is_some_and(|t| t.description.is_some()))
                    inner_html=content on:click=intercept_links></div>
                {move || app.ai.list.with(|m| m.get(&id).and_then(|t| t.description.clone())).map(|t| view! {
                    <p class="sc-translation" lang=app.ai.output_language()>{t}</p>
                })}
                {long.then(|| view! {
                    <button class="link sc-more" on:click=move |ev| { ev.stop_propagation(); expanded.update(|e| *e = !*e); }>
                        {move || if expanded.get() { t("Show less") } else { t("Show more") }}
                    </button>
                })}
                {match video {
                    Some(v) if slides.is_empty() => view! { <VideoPoster src=v caption=title.clone() entry_id=id /> }.into_any(),
                    _ => view! { <MediaGrid slides=slides /> }.into_any(),
                }}
                <footer class="sc-actions" on:click=|ev| ev.stop_propagation()>
                    <button class="icon-btn small" class:on=starred title=t("Star (S)") aria-label=t("Star") on:click=move |_| app.toggle_star(id)>
                        <Icon i=if starred { I::StarFilled } else { I::Star } size=15 />
                    </button>
                    <button class="icon-btn small" class:on=later title=t("Read later (B)") aria-label=t("Read later") on:click=move |_| app.toggle_read_later(id)>
                        <Icon i=if later { I::BookmarkFilled } else { I::Bookmark } size=15 />
                    </button>
                    <button class="icon-btn small" title=if read { t("Mark unread (M)") } else { t("Mark read (M)") } aria-label=t("Toggle read") on:click=move |_| app.toggle_read(id)>
                        <Icon i=if read { I::Circle } else { I::Check } size=15 />
                    </button>
                    {url.map(|u| view! {
                        <button class="icon-btn small" title=t("Open in browser (V)") aria-label=t("Open in browser") on:click=move |_| open_in_new_tab(&u)>
                            <Icon i=I::External size=15 />
                        </button>
                    })}
                </footer>
            </div>
        </article>
    }
}
