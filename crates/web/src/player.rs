//! Audio player: one `<audio>` element for the whole app, so playback keeps
//! going while you browse. Positions are saved on the server (resume on any
//! device), and the OS media controls (Media Session API) drive it too.

use std::cell::RefCell;

use leptos::{prelude::*, task::spawn_local};
use lumen_types::*;
use wasm_bindgen::{JsCast, prelude::Closure};

use crate::{api, i18n::t, state::App, util::proxied};

/// Save the position at most this often while playing (seconds).
const SAVE_EVERY: f64 = 15.0;
/// Speeds the speed button cycles through.
pub const RATES: [f64; 6] = [1.0, 1.25, 1.5, 1.75, 2.0, 0.75];

#[derive(Debug, Clone, PartialEq)]
pub struct Track {
    pub entry_id: i64,
    pub url: String,
    pub title: String,
    pub feed: Option<String>,
    pub image: Option<String>,
}

#[derive(Clone, Copy)]
pub struct Player {
    pub track: RwSignal<Option<Track>>,
    pub playing: RwSignal<bool>,
    pub position: RwSignal<f64>,
    pub duration: RwSignal<f64>,
    pub buffering: RwSignal<bool>,
    pub muted: RwSignal<bool>,
    /// Full-screen player.
    pub expanded: RwSignal<bool>,
    last_saved: StoredValue<f64>,
    /// Position to seek to once metadata has loaded.
    pending_seek: StoredValue<Option<f64>>,
}

thread_local! {
    static AUDIO: RefCell<Option<web_sys::HtmlAudioElement>> = const { RefCell::new(None) };
}

fn audio() -> Option<web_sys::HtmlAudioElement> {
    AUDIO.with(|a| a.borrow().clone())
}

impl Player {
    pub fn new() -> Self {
        Self {
            track: RwSignal::new(None),
            playing: RwSignal::new(false),
            position: RwSignal::new(0.0),
            duration: RwSignal::new(0.0),
            buffering: RwSignal::new(false),
            muted: RwSignal::new(false),
            expanded: RwSignal::new(false),
            last_saved: StoredValue::new(0.0),
            pending_seek: StoredValue::new(None),
        }
    }

    /// Create the audio element and wire its events (once, at startup).
    pub fn install(app: App) {
        let Ok(el) = document().create_element("audio") else {
            return;
        };
        let Ok(el) = el.dyn_into::<web_sys::HtmlAudioElement>() else {
            return;
        };
        el.set_preload("metadata");
        let p = app.player;
        let on = |name: &str, f: Box<dyn FnMut(web_sys::Event)>| {
            let c = Closure::<dyn FnMut(web_sys::Event)>::new(f);
            let _ = el.add_event_listener_with_callback(name, c.as_ref().unchecked_ref());
            c.forget();
        };
        on(
            "timeupdate",
            Box::new(move |_| {
                let Some(a) = audio() else { return };
                let t = a.current_time();
                p.position.set(t);
                if (t - p.last_saved.get_value()).abs() >= SAVE_EVERY {
                    p.save(app, false);
                }
            }),
        );
        on(
            "loadedmetadata",
            Box::new(move |_| {
                let Some(a) = audio() else { return };
                let d = a.duration();
                if d.is_finite() {
                    p.duration.set(d);
                }
                if let Some(t) = p.pending_seek.get_value() {
                    p.pending_seek.set_value(None);
                    a.set_current_time(t);
                }
            }),
        );
        on(
            "durationchange",
            Box::new(move |_| {
                if let Some(d) = audio().map(|a| a.duration()).filter(|d| d.is_finite()) {
                    p.duration.set(d);
                }
            }),
        );
        on(
            "play",
            Box::new(move |_| {
                p.playing.set(true);
                set_session_state(true);
            }),
        );
        on(
            "pause",
            Box::new(move |_| {
                p.playing.set(false);
                set_session_state(false);
                p.save(app, false);
            }),
        );
        on("waiting", Box::new(move |_| p.buffering.set(true)));
        on("playing", Box::new(move |_| p.buffering.set(false)));
        on("canplay", Box::new(move |_| p.buffering.set(false)));
        on(
            "ended",
            Box::new(move |_| {
                p.playing.set(false);
                p.save(app, true);
            }),
        );
        on(
            "error",
            Box::new(move |_| {
                if p.track.get_untracked().is_some() {
                    p.buffering.set(false);
                    p.playing.set(false);
                    app.error(t(
                        "Couldn't play this episode. Try “Download” to open the file directly.",
                    ));
                }
            }),
        );
        on(
            "volumechange",
            Box::new(move |_| {
                if let Some(a) = audio() {
                    p.muted.set(a.muted());
                }
            }),
        );
        AUDIO.with(|a| *a.borrow_mut() = Some(el));
        install_media_session(app);

        // Keep volume and speed in step with the (server-side) settings.
        Effect::new(move |_| {
            let (v, r) = app.ui.with(|u| (u.player_volume, u.player_rate));
            if let Some(a) = audio() {
                a.set_volume(v.clamp(0.0, 1.0));
                a.set_playback_rate(if r > 0.0 { r } else { 1.0 });
                a.set_default_playback_rate(if r > 0.0 { r } else { 1.0 });
            }
        });
        // Save before the tab closes.
        let _ = window_event_listener(leptos::ev::pagehide, move |_| p.save(app, false));
    }

    pub fn is_current(&self, entry_id: i64) -> bool {
        self.track
            .with(|t| t.as_ref().is_some_and(|t| t.entry_id == entry_id))
    }

    /// Play an entry's audio. The same entry toggles play/pause unless
    /// `start_at` asks for a position.
    pub fn play(&self, app: App, entry_id: i64, start_at: Option<f64>) {
        let Some(a) = audio() else { return };
        if self.is_current(entry_id) {
            match start_at {
                Some(t) => {
                    a.set_current_time(t);
                    let _ = a.play();
                }
                None => self.toggle(),
            }
            return;
        }
        let Some((track, resume)) = track_for(app, entry_id) else {
            app.toast(t("This entry has no audio"));
            return;
        };
        // Save where the previous episode stopped.
        if self.track.with_untracked(|t| t.is_some()) {
            self.save(app, false);
        }
        self.position.set(0.0);
        self.duration.set(0.0);
        self.last_saved
            .set_value(start_at.or(resume).unwrap_or(0.0));
        self.pending_seek
            .set_value(start_at.or(resume).filter(|t| *t > 1.0));
        self.buffering.set(true);
        a.set_src(&track.url);
        let rate = app.ui.with_untracked(|u| u.player_rate);
        a.set_playback_rate(if rate > 0.0 { rate } else { 1.0 });
        set_session_metadata(&track);
        self.track.set(Some(track));
        let _ = a.play();
        if app.ui.with_untracked(|u| u.mark_read_on_open) {
            app.set_read(entry_id, true);
        }
    }

    /// Play any audio for an entry (e.g. it read aloud).
    pub fn play_url(&self, app: App, track: Track) {
        let Some(a) = audio() else { return };
        if self
            .track
            .with_untracked(|t| t.as_ref().is_some_and(|t| t.url == track.url))
        {
            self.toggle();
            return;
        }
        if self.track.with_untracked(|t| t.is_some()) {
            self.save(app, false);
        }
        self.position.set(0.0);
        self.duration.set(0.0);
        self.last_saved.set_value(0.0);
        self.pending_seek.set_value(None);
        self.buffering.set(true);
        a.set_src(&track.url);
        let rate = app.ui.with_untracked(|u| u.player_rate);
        a.set_playback_rate(if rate > 0.0 { rate } else { 1.0 });
        set_session_metadata(&track);
        self.track.set(Some(track));
        let _ = a.play();
    }

    pub fn toggle(&self) {
        let Some(a) = audio() else { return };
        if self.track.with_untracked(|t| t.is_none()) {
            return;
        }
        if a.paused() {
            let _ = a.play();
        } else {
            a.pause().ok();
        }
    }

    pub fn seek(&self, t: f64) {
        if let Some(a) = audio() {
            let d = self.duration.get_untracked();
            let t = if d > 0.0 { t.clamp(0.0, d) } else { t.max(0.0) };
            a.set_current_time(t);
            self.position.set(t);
        }
    }

    pub fn skip(&self, delta: f64) {
        if let Some(a) = audio() {
            self.seek(a.current_time() + delta);
        }
    }

    pub fn toggle_mute(&self) {
        if let Some(a) = audio() {
            a.set_muted(!a.muted());
        }
    }

    pub fn close(&self, app: App) {
        if self.track.with_untracked(|t| t.is_none()) {
            return;
        }
        self.save(app, false);
        if let Some(a) = audio() {
            a.pause().ok();
            a.remove_attribute("src").ok();
            a.load();
        }
        self.track.set(None);
        self.playing.set(false);
        self.expanded.set(false);
        clear_session();
    }

    /// Store the position on the server and in the local lists.
    fn save(&self, app: App, completed: bool) {
        let Some(id) = self
            .track
            .with_untracked(|t| t.as_ref().map(|t| t.entry_id))
        else {
            return;
        };
        let Some(a) = audio() else { return };
        let duration = a.duration();
        let duration = duration.is_finite().then_some(duration);
        let pos = if completed {
            duration.unwrap_or(a.current_time())
        } else {
            a.current_time()
        };
        if !pos.is_finite() {
            return;
        }
        // Almost at the end counts as finished.
        let completed = completed || duration.is_some_and(|d| d > 0.0 && d - pos < 5.0);
        self.last_saved.set_value(pos);
        let pb = Playback {
            position_secs: pos,
            duration_secs: duration,
            completed,
        };
        let now = js_sys::Date::now() as i64;
        let patch = move |pp: &mut Option<f64>, pc: &mut Option<i64>| {
            *pp = Some(pos);
            if completed && pc.is_none() {
                *pc = Some(now);
            }
        };
        app.entries.update(|l| {
            if let Some(e) = l.iter_mut().find(|e| e.id == id) {
                patch(&mut e.play_position, &mut e.play_completed_at);
            }
        });
        app.cache.update(|c| {
            if let Some(e) = c.get_mut(&id) {
                patch(&mut e.play_position, &mut e.play_completed_at);
            }
        });
        spawn_local(async move {
            let _ = api::save_playback(id, &pb).await;
        });
    }
}

impl Default for Player {
    fn default() -> Self {
        Self::new()
    }
}

/// Build the track for an entry from the list or the cache, with the saved
/// position to resume from (finished episodes start over).
fn track_for(app: App, id: i64) -> Option<(Track, Option<f64>)> {
    let proxy = app.proxy_images.get_untracked();
    let from_list = app.entries.with_untracked(|l| {
        l.iter().find(|e| e.id == id).and_then(|e| {
            let a = e.audio()?;
            Some((
                a.url.clone(),
                e.title.clone(),
                e.feed_id,
                first_image(&e.media),
                e.play_position.filter(|_| e.play_completed_at.is_none()),
            ))
        })
    });
    let found = from_list.or_else(|| {
        app.cache.with_untracked(|c| {
            c.get(&id).and_then(|e| {
                let a = e.audio()?;
                Some((
                    a.url.clone(),
                    e.title.clone(),
                    e.feed_id,
                    first_image(&e.media),
                    e.play_position.filter(|_| e.play_completed_at.is_none()),
                ))
            })
        })
    })?;
    let (url, title, feed_id, image, resume) = found;
    let feed = feed_id.and_then(|f| app.feed(f));
    let image = image
        .or_else(|| feed.as_ref().and_then(|f| f.image.clone()))
        .map(|i| proxied(&i, proxy));
    Some((
        Track {
            entry_id: id,
            url,
            title: title.unwrap_or_else(|| t("Untitled episode")),
            feed: feed.map(|f| f.display_title().to_string()),
            image,
        },
        resume,
    ))
}

fn first_image(media: &[Media]) -> Option<String> {
    media
        .iter()
        .find(|m| m.kind == MediaKind::Image)
        .map(|m| m.url.clone())
}

// ── Media Session (OS media keys, lock screen, headphones) ─────────────────
// Called through `Reflect`: web-sys only exposes it behind an unstable flag.

use js_sys::Reflect;
use wasm_bindgen::JsValue;

fn session() -> Option<JsValue> {
    let s = Reflect::get(&window().navigator(), &"mediaSession".into()).ok()?;
    (!s.is_undefined() && !s.is_null()).then_some(s)
}

type Handler = (&'static str, Box<dyn FnMut(JsValue)>);

fn install_media_session(app: App) {
    let Some(s) = session() else { return };
    let Ok(set) =
        Reflect::get(&s, &"setActionHandler".into()).and_then(|f| f.dyn_into::<js_sys::Function>())
    else {
        return;
    };
    let p = app.player;
    let handlers: [Handler; 5] = [
        ("play", Box::new(move |_| p.toggle())),
        ("pause", Box::new(move |_| p.toggle())),
        ("seekbackward", Box::new(move |_| p.skip(-10.0))),
        ("seekforward", Box::new(move |_| p.skip(30.0))),
        (
            "seekto",
            Box::new(move |d: JsValue| {
                if let Some(t) = Reflect::get(&d, &"seekTime".into())
                    .ok()
                    .and_then(|v| v.as_f64())
                {
                    p.seek(t);
                }
            }),
        ),
    ];
    for (name, f) in handlers {
        let c = Closure::<dyn FnMut(JsValue)>::new(f);
        // Browsers throw for actions they don't support; that's fine.
        let _ = set.call2(&s, &name.into(), c.as_ref().unchecked_ref());
        c.forget();
    }
}

fn set_session_metadata(t: &Track) {
    let Some(s) = session() else { return };
    let Ok(ctor) = Reflect::get(&js_sys::global(), &"MediaMetadata".into())
        .and_then(|f| f.dyn_into::<js_sys::Function>())
    else {
        return;
    };
    let init = js_sys::Object::new();
    let _ = Reflect::set(&init, &"title".into(), &t.title.as_str().into());
    if let Some(f) = &t.feed {
        let _ = Reflect::set(&init, &"artist".into(), &f.as_str().into());
    }
    if let Some(img) = &t.image {
        let art = js_sys::Object::new();
        let src = if img.starts_with('/') {
            format!("{}{img}", window().location().origin().unwrap_or_default())
        } else {
            img.clone()
        };
        let _ = Reflect::set(&art, &"src".into(), &src.into());
        let _ = Reflect::set(&init, &"artwork".into(), &js_sys::Array::of1(&art));
    }
    if let Ok(m) = Reflect::construct(&ctor, &js_sys::Array::of1(&init)) {
        let _ = Reflect::set(&s, &"metadata".into(), &m);
    }
}

fn set_session_state(playing: bool) {
    if let Some(s) = session() {
        let _ = Reflect::set(
            &s,
            &"playbackState".into(),
            &(if playing { "playing" } else { "paused" }).into(),
        );
    }
}

fn clear_session() {
    if let Some(s) = session() {
        let _ = Reflect::set(&s, &"metadata".into(), &JsValue::NULL);
        let _ = Reflect::set(&s, &"playbackState".into(), &"none".into());
    }
}
