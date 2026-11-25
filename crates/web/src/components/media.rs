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
                                if ev.pointer_type() != "mouse" && dx.abs() > 60.0 {
                                    app.step_lightbox(if dx < 0.0 { 1 } else { -1 });
                                }
                            }
                            touch_x.set_value(None);
                        }>
                        <header class="lb-bar">
                            <span class="lb-count">{if n > 1 { format!("{} / {n}", i + 1) } else { String::new() }}</span>
                            <span class="lb-caption">{caption.unwrap_or_default()}</span>
                            <div class="lb-actions">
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
            view! {
                <figure class="lb-stage" on:click=move |ev| { if ev.target() == ev.current_target() { app.lightbox.set(None); } }>
                    <div class="lb-image" style=format!("{bg};{ratio}")>
                        {preview.clone().map(|p| view! {
                            <img class="lb-low" src=p alt="" aria-hidden="true" class:hidden=move || loaded.get() />
                        })}
                        {move || {
                            let n = attempt.get();
                            let src = if n == 0 { src.clone() } else if src.contains('?') { format!("{src}&_r={n}") } else { format!("{src}?_r={n}") };
                            (!failed.get()).then(|| view! {
                                <img class="lb-full" class:ready=move || loaded.get() src=src alt=""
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

/// Timed transcript: click a line to play from there; the current line is
/// highlighted (and followed) while this episode plays.
#[component]
pub fn TranscriptView(entry_id: i64) -> impl IntoView {
    let app = app();
    let data = RwSignal::new(None::<Result<Transcript, String>>);
    spawn_local(async move {
        let r = api::transcript(entry_id).await.map_err(|e| e.to_string());
        data.try_set(Some(r));
    });
    let list = NodeRef::<html::Ol>::new();
    let current = Memo::new(move |_| {
        if !app.player.is_current(entry_id) {
            return None;
        }
        let t = app.player.position.get();
        data.with(|d| match d {
            Some(Ok(tr)) => tr.cues.iter().rposition(|c| c.start <= t + 0.25),
            _ => None,
        })
    });
    // Follow the playing line.
    Effect::new(move |_| {
        let Some(i) = current.get() else { return };
        if !app.player.playing.get_untracked() {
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
                    let mut last_speaker: Option<String> = None;
                    view! {
                        <ol class="cues" node_ref=list role="list">
                            {tr.cues.into_iter().enumerate().map(|(i, c)| {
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
