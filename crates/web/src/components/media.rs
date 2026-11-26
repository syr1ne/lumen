//! Media UI: the lightbox (images, videos, embeds), multi-image grids,
//! attachments, transcripts and the audio player (corner + full screen).

use leptos::{html, prelude::*, task::spawn_local};
use lumen_types::*;
use wasm_bindgen::JsCast;

use crate::tf;

use crate::{
    api,
    i18n::t,
    icons::{I, Icon},
    media::{
        Slide, SlideKind, VideoSrc, clock, human_duration, image_slides, placeholder_style,
        video_slide, video_source,
    },
    player::RATES,
    state::{App, Modal, Source, app},
    util::{copy_to_clipboard, open_in_new_tab, proxied},
};

// ── Slides for the current list ─────────────────────────────────────────────

/// Every image of every loaded entry (Pictures), or every entry's video
/// (Videos), so the lightbox can browse the whole stream. Returns the slides
/// and the index of `entry_id`'s first slide.
pub fn stream_slides(app: App, entry_id: i64, videos: bool) -> (Vec<Slide>, usize) {
    let proxy = app.proxy_images.get_untracked();
    let autoplay = app.ui.with_untracked(|u| u.autoplay_video);
    let mut start = 0;
    let slides = app.entries.with_untracked(|l| {
        let mut out = vec![];
        for e in l {
            if e.id == entry_id {
                start = out.len();
            }
            let caption = e.title.clone().or_else(|| e.description.clone());
            if videos
                && let Some(src) =
                    video_source(e.url.as_deref(), &e.media, &e.attachments, autoplay, proxy)
            {
                out.push(video_slide(&src, caption, Some(e.id)));
                continue;
            }
            out.extend(image_slides(&e.media, caption, Some(e.id), proxy));
        }
        out
    });
    (slides, start)
}

/// Download link for an image (through the proxy, same origin, so the
/// browser honours `Content-Disposition: attachment`).
fn download_url(original: &str) -> String {
    format!(
        "/api/proxy/image?url={}&download=1",
        encode_component(original)
    )
}

// ── Lightbox ────────────────────────────────────────────────────────────────

#[component]
pub fn Lightbox() -> impl IntoView {
    let app = app();
    let touch_x = StoredValue::new(None::<f64>);
    // Every image opens fitted to the screen.
    Effect::new(move |_| {
        app.lightbox.with(|l| l.as_ref().map(|l| l.index));
        app.lb_zoom.set(Default::default());
    });
    let zoom = move || app.lb_zoom.get();
    view! {
        <Show when=move || app.lightbox.with(|l| l.is_some())>
            {move || app.lightbox.get().map(|lb| {
                let n = lb.slides.len();
                let i = lb.index;
                let slide = lb.slides[i].clone();
                let original = slide.original.clone();
                let entry_id = slide.entry_id;
                let is_image = slide.kind == SlideKind::Image;
                let caption = slide.caption.clone();
                let o_open = original.clone();
                let o_copy = original.clone();
                let o_share = original.clone();
                view! {
                    <div class="lightbox" role="dialog" aria-modal="true" aria-label=t("Media viewer")
                        on:click=move |ev| { if ev.target() == ev.current_target() { app.lightbox.set(None); } }
                        on:pointerdown=move |ev| touch_x.set_value(Some(ev.client_x() as f64))
                        on:pointerup=move |ev| {
                            if let Some(x0) = touch_x.get_value() {
                                let dx = ev.client_x() as f64 - x0;
                                // A zoomed image pans instead of changing slides.
                                if ev.pointer_type() != "mouse" && dx.abs() > 60.0 && app.lb_zoom.get_untracked().is_fit() {
                                    app.step_lightbox(if dx < 0.0 { 1 } else { -1 });
                                }
                            }
                            touch_x.set_value(None);
                        }>
                        <header class="lb-bar">
                            <span class="lb-count">{if n > 1 { format!("{} / {n}", i + 1) } else { String::new() }}</span>
                            <span class="lb-caption">{caption.unwrap_or_default()}</span>
                            <div class="lb-actions">
                                {is_image.then(|| view! {
                                    <div class="lb-zoom" role="group" aria-label=t("Zoom")>
                                        <button class="icon-btn" title=t("Zoom out (−)") aria-label=t("Zoom out")
                                            disabled=move || zoom().is_fit() on:click=move |_| zoom_lightbox(app, -1)>
                                            <Icon i=I::ZoomOut />
                                        </button>
                                        <span class="lb-zoom-level" aria-live="polite">{move || format!("{}%", (zoom().scale * 100.0).round())}</span>
                                        <button class="icon-btn" title=t("Zoom in (+)") aria-label=t("Zoom in")
                                            disabled=move || { zoom().scale >= crate::media::ZOOM_MAX } on:click=move |_| zoom_lightbox(app, 1)>
                                            <Icon i=I::ZoomIn />
                                        </button>
                                        <button class="icon-btn" title=t("Fit to screen (0)") aria-label=t("Fit to screen")
                                            disabled=move || zoom().is_fit() on:click=move |_| zoom_lightbox(app, 0)>
                                            <Icon i=I::Fit />
                                        </button>
                                    </div>
                                })}
                                {entry_id.map(|id| view! {
                                    <button class="icon-btn" title=t("Open entry") aria-label=t("Open entry")
                                        on:click=move |_| { app.lightbox.set(None); app.selected.set(Some(id)); app.ensure_cached(id); app.modal.set(Modal::Peek); }>
                                        <Icon i=I::Article />
                                    </button>
                                })}
                                <button class="icon-btn" title=t("Open original") aria-label=t("Open original") on:click=move |_| open_in_new_tab(&o_open)>
                                    <Icon i=I::External />
                                </button>
                                {is_image.then(|| view! {
                                    <a class="icon-btn" title=t("Download image") aria-label=t("Download image") href=download_url(&original) download="">
                                        <Icon i=I::Download />
                                    </a>
                                })}
                                <button class="icon-btn" title=t("Copy link") aria-label=t("Copy link")
                                    on:click=move |_| { copy_to_clipboard(&o_copy); app.toast(t("Link copied")); }>
                                    <Icon i=I::Link />
                                </button>
                                <button class="icon-btn" title=t("Share") aria-label=t("Share") on:click=move |_| share_url(app, &o_share, None)>
                                    <Icon i=I::Upload />
                                </button>
                                <button class="icon-btn" title=t("Close (Esc)") aria-label=t("Close") on:click=move |_| app.lightbox.set(None)>
                                    <Icon i=I::X />
                                </button>
                            </div>
                        </header>
                        {(i > 0).then(|| view! {
                            <button class="lb-nav prev" aria-label=t("Previous (←)") on:click=move |_| app.step_lightbox(-1)><Icon i=I::Back size=22 /></button>
                        })}
                        {(i + 1 < n).then(|| view! {
                            <button class="lb-nav next" aria-label=t("Next (→)") on:click=move |_| app.step_lightbox(1)><span class="flip-x"><Icon i=I::Back size=22 /></span></button>
                        })}
                        <SlideView slide=slide />
                    </div>
                }
            })}
        </Show>
    }
}

#[component]
fn SlideView(slide: Slide) -> impl IntoView {
    let app = app();
    let autoplay = app.ui.with_untracked(|u| u.autoplay_video);
    match slide.kind {
        SlideKind::Image => {
            let loaded = RwSignal::new(false);
            let failed = RwSignal::new(false);
            let attempt = RwSignal::new(0u32);
            let bg = placeholder_style(slide.blurhash.as_deref());
            let preview = slide.preview.clone();
            let src = slide.src.clone();
            let ratio = match (slide.width, slide.height) {
                (Some(w), Some(h)) if w > 0 && h > 0 => format!("aspect-ratio:{w}/{h}"),
                _ => String::new(),
            };
            let stage = NodeRef::<html::Figure>::new();
            // Wheel and trackpad pinch (a wheel event with Ctrl) zoom at the
            // pointer. Added by hand: the listener must not be passive.
            let wheel = StoredValue::new_local(None::<wasm_bindgen::closure::Closure<dyn FnMut(web_sys::WheelEvent)>>);
            stage.on_load(move |el| {
                let cb = wasm_bindgen::closure::Closure::<dyn FnMut(web_sys::WheelEvent)>::new(move |ev: web_sys::WheelEvent| {
                    ev.prevent_default();
                    let dy = match ev.delta_mode() {
                        1 => ev.delta_y() * 16.0,
                        2 => ev.delta_y() * 400.0,
                        _ => ev.delta_y(),
                    };
                    let k = if ev.ctrl_key() { 0.01 } else { 0.0015 };
                    zoom_image(app, (-dy * k).exp(), Some((ev.client_x() as f64, ev.client_y() as f64)));
                });
                let opts = web_sys::AddEventListenerOptions::new();
                opts.set_passive(false);
                let _ = el.add_event_listener_with_callback_and_add_event_listener_options("wheel", cb.as_ref().unchecked_ref(), &opts);
                wheel.set_value(Some(cb));
            });
            on_cleanup(move || wheel.set_value(None));
            // Pressed pointers: one drags a zoomed image, two pinch.
            let pointers = StoredValue::new(Vec::<(i32, f64, f64)>::new());
            let pinch = StoredValue::new(None::<f64>);
            let gestured = StoredValue::new(false);
            let suppress_click = StoredValue::new(false);
            let on_down = move |ev: web_sys::PointerEvent| {
                let (id, x, y) = (ev.pointer_id(), ev.client_x() as f64, ev.client_y() as f64);
                pointers.update_value(|p| { p.retain(|q| q.0 != id); p.push((id, x, y)); });
                if pointers.with_value(|p| p.len()) >= 2 || !app.lb_zoom.get_untracked().is_fit() {
                    if let Some(t) = ev.current_target().and_then(|t| t.dyn_into::<web_sys::Element>().ok()) {
                        let _ = t.set_pointer_capture(id);
                    }
                    ev.prevent_default();
                }
            };
            let on_move = move |ev: web_sys::PointerEvent| {
                let (id, x, y) = (ev.pointer_id(), ev.client_x() as f64, ev.client_y() as f64);
                let Some((px, py)) = pointers.with_value(|p| p.iter().find(|q| q.0 == id).map(|q| (q.1, q.2))) else { return };
                pointers.update_value(|p| if let Some(q) = p.iter_mut().find(|q| q.0 == id) { q.1 = x; q.2 = y; });
                let pts = pointers.get_value();
                if pts.len() >= 2 {
                    let (a, b) = (pts[0], pts[1]);
                    let d = ((a.1 - b.1).powi(2) + (a.2 - b.2).powi(2)).sqrt().max(1.0);
                    if let Some(prev) = pinch.get_value() {
                        zoom_image(app, d / prev, Some(((a.1 + b.1) / 2.0, (a.2 + b.2) / 2.0)));
                    }
                    pinch.set_value(Some(d));
                    gestured.set_value(true);
                } else if !app.lb_zoom.get_untracked().is_fit() {
                    pan_image(app, x - px, y - py);
                    gestured.set_value(true);
                }
            };
            let on_up = move |ev: web_sys::PointerEvent| {
                let id = ev.pointer_id();
                pointers.update_value(|p| p.retain(|q| q.0 != id));
                if pointers.with_value(|p| p.len()) < 2 {
                    pinch.set_value(None);
                }
                if gestured.get_value() {
                    // Not a swipe to the next image, and not a click to close.
                    ev.stop_propagation();
                    suppress_click.set_value(true);
                    if pointers.with_value(|p| p.is_empty()) {
                        gestured.set_value(false);
                    }
                }
            };
            view! {
                <figure class="lb-stage zoomable" node_ref=stage
                    class:zoomed=move || !app.lb_zoom.get().is_fit()
                    on:pointerdown=on_down on:pointermove=on_move on:pointerup=on_up on:pointercancel=on_up
                    on:dblclick=move |ev| {
                        if app.lb_zoom.get_untracked().is_fit() {
                            zoom_image(app, 2.5, Some((ev.client_x() as f64, ev.client_y() as f64)));
                        } else {
                            app.lb_zoom.set(Default::default());
                        }
                    }
                    on:click=move |ev| {
                        if suppress_click.get_value() { suppress_click.set_value(false); return; }
                        if ev.target() == ev.current_target() && app.lb_zoom.get_untracked().is_fit() { app.lightbox.set(None); }
                    }>
                    <div class="lb-image" style=format!("{bg};{ratio}") style:transform=move || app.lb_zoom.get().transform()>
                        {preview.clone().map(|p| view! {
                            <img class="lb-low" src=p alt="" aria-hidden="true" class:hidden=move || loaded.get() />
                        })}
                        {move || {
                            let n = attempt.get();
                            let src = if n == 0 { src.clone() } else if src.contains('?') { format!("{src}&_r={n}") } else { format!("{src}?_r={n}") };
                            (!failed.get()).then(|| view! {
                                <img class="lb-full" class:ready=move || loaded.get() src=src alt="" draggable="false"
                                    on:load=move |_| loaded.set(true)
                                    on:error=move |_| failed.set(true) />
                            })
                        }}
                    </div>
                    <Show when=move || failed.get()>
                        <div class="lb-error">
                            <p>{if preview.is_some() { t("Couldn't load the full image; showing a smaller version.") } else { t("Couldn't load this image.") }}</p>
                            <button class="button" on:click=move |_| { failed.set(false); loaded.set(false); attempt.update(|n| *n += 1); }>{t("Retry")}</button>
                        </div>
                    </Show>
                </figure>
            }.into_any()
        }
        SlideKind::Video => view! {
            <figure class="lb-stage">
                <video class="lb-video" src=slide.src controls playsinline preload="metadata" autoplay=autoplay
                    poster=slide.preview.unwrap_or_default()></video>
            </figure>
        }.into_any(),
        SlideKind::Embed => view! {
            <figure class="lb-stage">
                <iframe class="lb-embed" src=slide.src title=t("Video player")
                    allow="autoplay; fullscreen; picture-in-picture; encrypted-media"
                    sandbox="allow-scripts allow-same-origin allow-presentation allow-popups"
                    referrerpolicy="strict-origin-when-cross-origin" allowfullscreen=true></iframe>
            </figure>
        }.into_any(),
    }
}

/// The viewer's image (its on-screen box includes the zoom).
fn viewer_image(app: App) -> Option<(web_sys::DomRect, crate::media::Zoom)> {
    let el = document()
        .query_selector(".lightbox .lb-image")
        .ok()
        .flatten()?;
    Some((el.get_bounding_client_rect(), app.lb_zoom.get_untracked()))
}

/// Zoom by `factor` at a point on screen (the image's centre if `None`).
fn zoom_image(app: App, factor: f64, at: Option<(f64, f64)>) {
    let Some((r, z)) = viewer_image(app) else {
        return;
    };
    let (cx, cy) = (r.left() + r.width() / 2.0, r.top() + r.height() / 2.0);
    let (px, py) = at.map_or((0.0, 0.0), |(x, y)| (x - cx, y - cy));
    app.lb_zoom
        .set(z.zoom_at(factor, px, py, r.width() / z.scale, r.height() / z.scale));
}

fn pan_image(app: App, dx: f64, dy: f64) {
    let Some((r, z)) = viewer_image(app) else {
        return;
    };
    app.lb_zoom
        .set(z.pan(dx, dy, r.width() / z.scale, r.height() / z.scale));
}

/// Buttons and `+` / `-` / `0`: zoom in, out, or back to fit.
pub fn zoom_lightbox(app: App, step: i32) {
    let image = app.lightbox.with_untracked(|l| {
        l.as_ref()
            .is_some_and(|l| l.slides[l.index].kind == SlideKind::Image)
    });
    match step {
        _ if !image => {}
        0 => app.lb_zoom.set(Default::default()),
        s if s > 0 => zoom_image(app, crate::media::ZOOM_STEP, None),
        _ => zoom_image(app, 1.0 / crate::media::ZOOM_STEP, None),
    }
}

pub fn share_url(app: App, url: &str, title: Option<&str>) {
    let nav = window().navigator();
    if js_sys::Reflect::has(&nav, &"share".into()).unwrap_or(false) {
        let data = web_sys::ShareData::new();
        data.set_url(url);
        if let Some(t) = title {
            data.set_title(t);
        }
        let _ = nav.share_with_data(&data);
    } else {
        copy_to_clipboard(url);
        app.toast(t("Link copied (sharing isn't available in this browser)"));
    }
}

// ── Images ──────────────────────────────────────────────────────────────────

/// An `<img>` with a blurhash placeholder that hides itself if it fails.
#[component]
pub fn Pic(
    src: String,
    #[prop(optional)] blurhash: Option<String>,
    #[prop(optional)] class: &'static str,
) -> impl IntoView {
    view! {
        <img class=class src=src alt="" loading="lazy" decoding="async" draggable="false"
            style=placeholder_style(blurhash.as_deref())
            on:error=|ev| {
                if let Some(t) = ev.target().and_then(|t| t.dyn_into::<web_sys::HtmlElement>().ok()) {
                    let _ = t.style().set_property("visibility", "hidden");
                }
            } />
    }
}

/// Up to four tiles of a multi-image post; the last shows "+N". Clicking
/// opens the lightbox on that image.
#[component]
pub fn MediaGrid(slides: Vec<Slide>) -> impl IntoView {
    let app = app();
    let n = slides.len();
    if n == 0 {
        return ().into_any();
    }
    let shown = n.min(4);
    let single_ratio = match (slides[0].width, slides[0].height) {
        (Some(w), Some(h)) if w > 0 && h > 0 => {
            let r = (w as f64 / h as f64).clamp(0.6, 2.2);
            format!("aspect-ratio:{r:.3}")
        }
        _ => "aspect-ratio:16/10".into(),
    };
    let all = StoredValue::new(slides.clone());
    view! {
        <div class=format!("media-grid g{shown}") style=if shown == 1 { single_ratio } else { String::new() }
            on:click=|ev| ev.stop_propagation()>
            {slides.into_iter().take(shown).enumerate().map(|(i, s)| {
                let more = (i == shown - 1 && n > shown).then(|| n - shown);
                view! {
                    <button class="media-tile" aria-label=tf!("Image {index} of {count}", index = i + 1, count = n)
                        on:click=move |_| app.open_lightbox(all.get_value(), i)>
                        <Pic src=s.preview.clone().filter(|_| shown > 1).unwrap_or(s.src.clone()) blurhash=s.blurhash.clone().unwrap_or_default() />
                        {more.map(|m| view! { <span class="more">{format!("+{m}")}</span> })}
                    </button>
                }
            }).collect_view()}
        </div>
    }.into_any()
}

/// A video poster with a play button (opens the lightbox player).
#[component]
pub fn VideoPoster(src: VideoSrc, caption: Option<String>, entry_id: i64) -> impl IntoView {
    let app = app();
    let poster = src.poster().map(String::from);
    let slide = StoredValue::new(video_slide(&src, caption, Some(entry_id)));
    view! {
        <button class="video-poster" aria-label=t("Play video") on:click=move |ev| { ev.stop_propagation(); app.open_lightbox(vec![slide.get_value()], 0); }>
            {poster.map(|p| view! { <Pic src=p /> })}
            <span class="play-badge"><Icon i=I::Play size=22 /></span>
        </button>
    }
}

// ── Attachments ─────────────────────────────────────────────────────────────

fn file_name(url: &str) -> String {
    let path = url.split(['?', '#']).next().unwrap_or(url);
    let name = path.rsplit('/').next().unwrap_or(path);
    js_sys::decode_uri_component(name)
        .ok()
        .and_then(|v| v.as_string())
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| t("file"))
}

fn human_size(b: u64) -> String {
    match b {
        0..1_000 => format!("{b} B"),
        1_000..1_000_000 => format!("{:.0} KB", b as f64 / 1e3),
        1_000_000..1_000_000_000 => format!("{:.1} MB", b as f64 / 1e6),
        _ => format!("{:.2} GB", b as f64 / 1e9),
    }
}

/// Every enclosure of an entry, with play / download actions.
#[component]
pub fn Attachments(entry: Entry) -> impl IntoView {
    let app = app();
    let id = entry.id;
    let list: Vec<Attachment> = entry
        .attachments
        .iter()
        .filter(|a| !a.is_transcript())
        .cloned()
        .collect();
    if list.is_empty() {
        return ().into_any();
    }
    view! {
        <section class="attach-list" aria-label=t("Attachments")>
            <h2 class="subhead"><Icon i=I::Paperclip size=14 />" "{t("Attachments")}</h2>
            <ul role="list">
                {list.into_iter().map(|a| {
                    let name = a.title.clone().filter(|t| t != "Transcript").unwrap_or_else(|| file_name(&a.url));
                    let mut facts = vec![];
                    if let Some(m) = &a.mime { facts.push(m.clone()); }
                    if let Some(s) = a.size.filter(|s| *s > 1) { facts.push(human_size(s)); }
                    if let Some(d) = a.duration_secs { facts.push(human_duration(d)); }
                    let audio = a.is_audio();
                    let video = a.is_video();
                    let url = a.url.clone();
                    let url2 = a.url.clone();
                    view! {
                        <li>
                            <span class="attach-icon"><Icon i=if audio { I::Audio } else if video { I::Video } else { I::Paperclip } size=16 /></span>
                            <div class="attach-text">
                                <span class="attach-name">{name}</span>
                                <small>{facts.join(" · ")}</small>
                            </div>
                            {audio.then(|| view! {
                                <button class="icon-btn" title=t("Play in the player") aria-label=t("Play")
                                    on:click=move |_| app.player.play(app, id, None)>
                                    {move || view! { <Icon i=if app.player.is_current(id) && app.player.playing.get() { I::Pause } else { I::Play } /> }}
                                </button>
                            })}
                            {video.then(|| {
                                let u = url.clone();
                                view! {
                                    <button class="icon-btn" title=t("Play video") aria-label=t("Play video")
                                        on:click=move |_| app.open_lightbox(vec![video_slide(&VideoSrc::Direct { url: u.clone(), poster: None }, None, Some(id))], 0)>
                                        <Icon i=I::Play />
                                    </button>
                                }
                            })}
                            <a class="icon-btn" href=url2 target="_blank" rel="noopener noreferrer" download="" title=t("Download") aria-label=t("Download")>
                                <Icon i=I::Download />
                            </a>
                        </li>
                    }
                }).collect_view()}
            </ul>
        </section>
    }.into_any()
}

// ── Transcript ──────────────────────────────────────────────────────────────

/// The cue being spoken at `t` (cues are in time order): the last one that
/// has started, with a little lead so the line changes as the words begin.
pub fn cue_at(cues: &[TranscriptCue], t: f64) -> Option<usize> {
    cues.partition_point(|c| c.start <= t + 0.25).checked_sub(1)
}

/// Timed transcript. The default shows only the line being spoken, synced
/// to playback (seeking moves it at once); the full view lists every line,
/// highlights and follows the current one, and plays from a clicked line.
#[component]
pub fn TranscriptView(entry_id: i64) -> impl IntoView {
    let app = app();
    let data = RwSignal::new(None::<Result<Transcript, String>>);
    spawn_local(async move {
        let r = api::transcript(entry_id).await.map_err(|e| e.to_string());
        data.try_set(Some(r));
    });
    let list = NodeRef::<html::Ol>::new();
    let playing_this = move || app.player.is_current(entry_id);
    let current = Memo::new(move |_| {
        if !playing_this() {
            return None;
        }
        let t = app.player.position.get();
        data.with(|d| match d {
            Some(Ok(tr)) => cue_at(&tr.cues, t),
            _ => None,
        })
    });
    let line_mode = move || app.ui.with(|u| u.transcript_mode) == TranscriptMode::Line;
    let set_mode = move |m: TranscriptMode| app.update_ui(|u| u.transcript_mode = m);
    // Full view: follow the playing line.
    Effect::new(move |_| {
        let Some(i) = current.get() else { return };
        if line_mode() || !app.player.playing.get_untracked() {
            return;
        }
        if let Some(el) = list
            .get_untracked()
            .and_then(|l| l.children().item(i as u32))
        {
            let opts = web_sys::ScrollIntoViewOptions::new();
            opts.set_block(web_sys::ScrollLogicalPosition::Nearest);
            opts.set_behavior(web_sys::ScrollBehavior::Smooth);
            el.scroll_into_view_with_scroll_into_view_options(&opts);
        }
    });
    view! {
        <div class="transcript">
            {move || match data.get() {
                None => view! { <p class="muted">{t("Loading transcript…")}</p> }.into_any(),
                Some(Err(e)) => view! { <p class="error">{tf!("Transcript unavailable: {error}", error = e)}</p> }.into_any(),
                Some(Ok(tr)) if !tr.cues.is_empty() => {
                    let cues = StoredValue::new(tr.cues.clone());
                    let switch = view! {
                        <div class="segmented transcript-mode" role="group" aria-label=t("Transcript view")>
                            <button class:on=line_mode aria-pressed=move || line_mode().to_string()
                                on:click=move |_| set_mode(TranscriptMode::Line)>{t("Current line")}</button>
                            <button class:on=move || !line_mode() aria-pressed=move || (!line_mode()).to_string()
                                on:click=move |_| set_mode(TranscriptMode::Full)>{t("Full transcript")}</button>
                        </div>
                    };
                    let body = move || if line_mode() {
                        // One line at a time; a new element per line so the
                        // change animates (none with reduced motion).
                        let shown = current.get();
                        let i = shown.unwrap_or(0);
                        let (text, speaker, start) = cues.with_value(|c| {
                            c.get(i).map(|c| (c.text.clone(), c.speaker.clone(), c.start)).unwrap_or_default()
                        });
                        let total = cues.with_value(|c| c.len());
                        view! {
                            <div class="cue-stage" class:idle=shown.is_none()>
                                {view! {
                                    <p class="cue-line" data-cue=i>
                                        {speaker.map(|s| view! { <strong class="speaker">{s}</strong> })}
                                        <span>{text}</span>
                                    </p>
                                }}
                                <div class="cue-foot">
                                    <button class="cue-time" title=t("Play from here") on:click=move |_| app.player.play(app, entry_id, Some(start))>{clock(start)}</button>
                                    <span class="muted small">{tf!("Line {n} of {total}", n = i + 1, total = total)}</span>
                                    {shown.is_none().then(|| view! {
                                        <button class="link small" on:click=move |_| app.player.play(app, entry_id, None)>{t("Play to follow along")}</button>
                                    })}
                                </div>
                            </div>
                        }.into_any()
                    } else {
                        let mut last_speaker: Option<String> = None;
                        view! {
                            <ol class="cues" node_ref=list role="list">
                                {cues.get_value().into_iter().enumerate().map(|(i, c)| {
                                    let speaker = (c.speaker.is_some() && c.speaker != last_speaker).then(|| c.speaker.clone()).flatten();
                                    if c.speaker.is_some() { last_speaker = c.speaker.clone(); }
                                    let start = c.start;
                                    view! {
                                        <li class="cue" class:now=move || current.get() == Some(i)>
                                            <button class="cue-time" title=t("Play from here") on:click=move |_| app.player.play(app, entry_id, Some(start))>{clock(start)}</button>
                                            <p>
                                                {speaker.map(|s| view! { <strong class="speaker">{s}</strong> })}
                                                {c.text}
                                            </p>
                                        </li>
                                    }
                                }).collect_view()}
                            </ol>
                        }.into_any()
                    };
                    view! { {switch}{body} }.into_any()
                }
                Some(Ok(tr)) => view! {
                    <div class="prose small">{tr.paragraphs.into_iter().map(|p| view! { <p>{p}</p> }).collect_view()}</div>
                }.into_any(),
            }}
        </div>
    }
}

// ── Player ──────────────────────────────────────────────────────────────────

fn rate_label(r: f64) -> String {
    let s = format!("{r:.2}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    format!("{s}×")
}

fn next_rate(r: f64) -> f64 {
    let i = RATES.iter().position(|x| (x - r).abs() < 0.01).unwrap_or(0);
    RATES[(i + 1) % RATES.len()]
}

#[component]
fn Scrubber() -> impl IntoView {
    let p = app().player;
    view! {
        <div class="scrub">
            <span class="time">{move || clock(p.position.get())}</span>
            <input type="range" min="0" step="1" aria-label=t("Seek")
                max=move || p.duration.get().max(1.0)
                prop:value=move || p.position.get()
                style=move || {
                    let d = p.duration.get();
                    let pct = if d > 0.0 { p.position.get() / d * 100.0 } else { 0.0 };
                    format!("--pct:{pct:.2}%")
                }
                on:input=move |ev| {
                    if let Ok(v) = event_target_value(&ev).parse::<f64>() { p.seek(v); }
                } />
            <span class="time">{move || { let d = p.duration.get(); if d > 0.0 { format!("-{}", clock(d - p.position.get())) } else { "--:--".into() } }}</span>
        </div>
    }
}

#[component]
fn Transport(#[prop(optional)] big: bool) -> impl IntoView {
    let app = app();
    let p = app.player;
    let size = if big { 26 } else { 18 };
    view! {
        <div class="transport" class:big=big>
            <button class="icon-btn" title=t("Back 10 seconds") aria-label=t("Back 10 seconds") on:click=move |_| p.skip(-10.0)><Icon i=I::Rewind size=size /></button>
            <button class="icon-btn play" title=t("Play / pause (Space)") aria-label=move || if p.playing.get() { t("Pause") } else { t("Play") }
                class:busy=move || p.buffering.get() && p.playing.get()
                on:click=move |_| p.toggle()>
                {move || view! { <Icon i=if p.playing.get() { I::Pause } else { I::Play } size=size + 2 /> }}
            </button>
            <button class="icon-btn" title=t("Forward 30 seconds") aria-label=t("Forward 30 seconds") on:click=move |_| p.skip(30.0)><Icon i=I::Forward size=size /></button>
        </div>
    }
}

#[component]
fn PlayerExtras() -> impl IntoView {
    let app = app();
    let p = app.player;
    view! {
        <div class="player-extras">
            <button class="icon-btn small" title=t("Mute") aria-label=t("Mute") aria-pressed=move || p.muted.get().to_string() on:click=move |_| p.toggle_mute()>
                {move || view! { <Icon i=if p.muted.get() { I::VolumeOff } else { I::Volume } size=15 /> }}
            </button>
            <input class="volume" type="range" min="0" max="1" step="0.05" aria-label=t("Volume")
                prop:value=move || app.ui.with(|u| u.player_volume)
                style=move || format!("--pct:{:.0}%", app.ui.with(|u| u.player_volume) * 100.0)
                on:input=move |ev| {
                    if let Ok(v) = event_target_value(&ev).parse::<f64>() { app.update_ui(|u| u.player_volume = v.clamp(0.0, 1.0)); }
                } />
            <button class="icon-btn small rate" title=t("Playback speed") aria-label=t("Playback speed")
                on:click=move |_| app.update_ui(|u| u.player_rate = next_rate(u.player_rate))>
                {move || rate_label(app.ui.with(|u| u.player_rate))}
            </button>
            {move || p.track.get().map(|track| view! {
                <a class="icon-btn small" href=track.url target="_blank" rel="noopener noreferrer" download="" title=t("Download episode") aria-label=t("Download episode")>
                    <Icon i=I::Download size=15 />
                </a>
            })}
        </div>
    }
}

fn open_track_entry(app: App) {
    if let Some(id) = app
        .player
        .track
        .with_untracked(|t| t.as_ref().map(|t| t.entry_id))
    {
        app.player.expanded.set(false);
        app.selected.set(Some(id));
        app.ensure_cached(id);
        if app.is_wide_untracked()
            || !matches!(
                app.source.get_untracked(),
                Source::All | Source::Feed(_) | Source::Folder(_)
            )
        {
            app.modal.set(Modal::Peek);
        } else {
            app.focus.set(crate::state::Pane::Reader);
        }
    }
}

/// The persistent mini player in the bottom-left corner.
#[component]
pub fn CornerPlayer() -> impl IntoView {
    let app = app();
    let p = app.player;
    view! {
        <Show when=move || p.track.with(|t| t.is_some()) && !p.expanded.get()>
            {move || p.track.get().map(|track| view! {
                <section class="corner-player" aria-label=t("Audio player")>
                    <div class="cp-head">
                        <button class="cp-art" title=t("Open episode") aria-label=t("Open episode") on:click=move |_| open_track_entry(app)>
                            {track.image.clone().map(|i| view! { <Pic src=i /> })}
                        </button>
                        <div class="cp-text">
                            <button class="cp-title" title=track.title.clone() on:click=move |_| open_track_entry(app)>{track.title.clone()}</button>
                            <span class="cp-feed">{track.feed.clone().unwrap_or_default()}</span>
                        </div>
                        <button class="icon-btn small" title=t("Full screen") aria-label=t("Full screen player") on:click=move |_| p.expanded.set(true)><Icon i=I::Expand size=15 /></button>
                        <button class="icon-btn small" title=t("Close player") aria-label=t("Close player") on:click=move |_| p.close(app)><Icon i=I::X size=15 /></button>
                    </div>
                    <Scrubber />
                    <div class="cp-controls">
                        <Transport />
                        <PlayerExtras />
                    </div>
                </section>
            })}
        </Show>
    }
}

/// Full-screen player with artwork, controls and the transcript.
#[component]
pub fn ExpandedPlayer() -> impl IntoView {
    let app = app();
    let p = app.player;
    view! {
        <Show when=move || p.expanded.get() && p.track.with(|t| t.is_some())>
            {move || p.track.get().map(|track| {
                let id = track.entry_id;
                let has_transcript = app.cache.with(|c| c.get(&id).is_some_and(|e| e.transcript().is_some()));
                app.ensure_cached(id);
                view! {
                    <div class="xp" role="dialog" aria-modal="true" aria-label=t("Player")>
                        <header class="xp-bar">
                            <button class="icon-btn" title=t("Exit full screen") aria-label=t("Exit full screen") on:click=move |_| p.expanded.set(false)><Icon i=I::Collapse /></button>
                            <button class="button" on:click=move |_| open_track_entry(app)>{t("Show notes")}</button>
                        </header>
                        <div class="xp-body" class:with-transcript=has_transcript>
                            <div class="xp-main">
                                <div class="xp-art">{track.image.clone().map(|i| view! { <Pic src=i /> })}</div>
                                <h2 class="xp-title">{track.title.clone()}</h2>
                                <p class="xp-feed">{track.feed.clone().unwrap_or_default()}</p>
                                <Scrubber />
                                <Transport big=true />
                                <PlayerExtras />
                            </div>
                            {has_transcript.then(|| view! {
                                <aside class="xp-transcript" aria-label=t("Transcript")><TranscriptView entry_id=id /></aside>
                            })}
                        </div>
                    </div>
                }
            })}
        </Show>
    }
}

/// Cover art with a play/pause button for an audio entry (lists, reader).
#[component]
pub fn PlayCover(
    entry_id: i64,
    image: Option<String>,
    #[prop(optional)] large: bool,
) -> impl IntoView {
    let app = app();
    let p = app.player;
    view! {
        <button class="play-cover" class:large=large
            aria-label=move || if p.is_current(entry_id) && p.playing.get() { t("Pause") } else { t("Play") }
            on:click=move |ev| { ev.stop_propagation(); p.play(app, entry_id, None); }>
            {image.map(|i| view! { <Pic src=i /> })}
            <span class="play-badge">{move || view! { <Icon i=if p.is_current(entry_id) && p.playing.get() { I::Pause } else { I::Play } size=if large { 22 } else { 16 } /> }}</span>
        </button>
    }
}

/// Image used as an entry's cover (first image, else the feed's logo).
pub fn cover_image(app: App, media: &[Media], feed_id: Option<i64>) -> Option<String> {
    let proxy = app.proxy_images.get_untracked();
    media
        .iter()
        .find(|m| m.kind == MediaKind::Image)
        .map(|m| m.preview_url.clone().unwrap_or(m.url.clone()))
        .or_else(|| feed_id.and_then(|f| app.feed(f)).and_then(|f| f.image))
        .map(|u| proxied(&u, proxy))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_current_cue_follows_the_time() {
        let cue = |start: f64| TranscriptCue {
            start,
            end: None,
            text: String::new(),
            speaker: None,
        };
        let cues = [cue(0.0), cue(3.0), cue(6.0)];
        assert_eq!(cue_at(&cues, 0.0), Some(0));
        assert_eq!(
            cue_at(&cues, 2.9),
            Some(1),
            "a little lead before the words"
        );
        assert_eq!(cue_at(&cues, 4.0), Some(1));
        assert_eq!(cue_at(&cues, 100.0), Some(2));
        assert_eq!(cue_at(&[cue(5.0)], 1.0), None);
        assert_eq!(cue_at(&[], 1.0), None);
    }
}
