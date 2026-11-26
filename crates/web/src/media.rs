//! Media helpers shared by the views, the reader, the lightbox and the
//! player: video embed detection, durations, image lists and blurhash
//! placeholders.

use std::{cell::RefCell, collections::HashMap};

use lumen_types::*;

use crate::{tf, util::proxied};

/// How a video can be played inside Lumen.
#[derive(Debug, Clone, PartialEq)]
pub enum VideoSrc {
    /// A file the browser plays itself.
    Direct { url: String, poster: Option<String> },
    /// A player page from a known host, shown in a sandboxed iframe.
    Embed { url: String, poster: Option<String> },
}

impl VideoSrc {
    pub fn poster(&self) -> Option<&str> {
        match self {
            VideoSrc::Direct { poster, .. } | VideoSrc::Embed { poster, .. } => poster.as_deref(),
        }
    }
}

fn query_param<'a>(url: &'a str, key: &str) -> Option<&'a str> {
    let q = url.split_once('?')?.1.split('#').next()?;
    q.split('&')
        .filter_map(|kv| kv.split_once('='))
        .find(|(k, _)| *k == key)
        .map(|(_, v)| v)
}

fn clean_id(s: &str) -> Option<String> {
    let id: String = s
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .collect();
    (!id.is_empty()).then_some(id)
}

/// The privacy-friendly embed URL for a YouTube / Vimeo / Bilibili link.
pub fn embed_url(url: &str, autoplay: bool) -> Option<String> {
    let lower = url.to_ascii_lowercase();
    let after = |marker: &str| -> Option<String> {
        let i = lower.find(marker)?;
        clean_id(&url[i + marker.len()..])
    };
    let ap = if autoplay { 1 } else { 0 };
    if lower.contains("youtube.com/")
        || lower.contains("youtu.be/")
        || lower.contains("youtube-nocookie.com/")
    {
        let id = query_param(url, "v")
            .and_then(clean_id)
            .or_else(|| after("youtu.be/"))
            .or_else(|| after("/shorts/"))
            .or_else(|| after("/embed/"))
            .or_else(|| after("/live/"))
            .or_else(|| after("youtube.com/v/"))?;
        return Some(format!(
            "https://www.youtube-nocookie.com/embed/{id}?autoplay={ap}&rel=0"
        ));
    }
    if lower.contains("vimeo.com/") {
        let id = after("player.vimeo.com/video/").or_else(|| after("vimeo.com/"))?;
        if id.chars().all(|c| c.is_ascii_digit()) {
            return Some(format!(
                "https://player.vimeo.com/video/{id}?autoplay={ap}&dnt=1"
            ));
        }
    }
    if lower.contains("bilibili.com/video/") {
        let id = after("bilibili.com/video/")?;
        return Some(format!(
            "https://player.bilibili.com/player.html?bvid={id}&autoplay={ap}&high_quality=1"
        ));
    }
    None
}

fn is_direct_video(url: &str, mime: Option<&str>) -> bool {
    if mime.is_some_and(|m| m.starts_with("video/")) {
        return true;
    }
    let path = url
        .split(['?', '#'])
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    [".mp4", ".webm", ".mov", ".m4v", ".ogv"]
        .iter()
        .any(|e| path.ends_with(e))
}

/// Best way to play an entry's video, if it has one.
pub fn video_source(
    url: Option<&str>,
    media: &[Media],
    attachments: &[Attachment],
    autoplay: bool,
    proxy: bool,
) -> Option<VideoSrc> {
    let poster = media
        .iter()
        .find_map(|m| match m.kind {
            MediaKind::Video => m.preview_url.clone(),
            MediaKind::Image => Some(m.url.clone()),
            MediaKind::Audio => None,
        })
        .map(|p| proxied(&p, proxy));
    for m in media.iter().filter(|m| m.kind == MediaKind::Video) {
        if let Some(e) = embed_url(&m.url, autoplay) {
            return Some(VideoSrc::Embed { url: e, poster });
        }
        if is_direct_video(&m.url, m.mime.as_deref()) {
            return Some(VideoSrc::Direct {
                url: m.url.clone(),
                poster,
            });
        }
    }
    if let Some(e) = url.and_then(|u| embed_url(u, autoplay)) {
        return Some(VideoSrc::Embed { url: e, poster });
    }
    attachments
        .iter()
        .find(|a| {
            a.is_video() || (!a.is_transcript() && is_direct_video(&a.url, a.mime.as_deref()))
        })
        .map(|a| VideoSrc::Direct {
            url: a.url.clone(),
            poster,
        })
}

/// Longest duration known for an entry's media (seconds).
pub fn duration_of(media: &[Media], attachments: &[Attachment]) -> Option<u64> {
    media
        .iter()
        .filter_map(|m| m.duration_secs)
        .chain(attachments.iter().filter_map(|a| a.duration_secs))
        .max()
}

/// `75` → `1:15`, `3725` → `1:02:05`.
pub fn clock(secs: f64) -> String {
    if !secs.is_finite() || secs < 0.0 {
        return "0:00".into();
    }
    let s = secs as u64;
    let (h, m, s) = (s / 3600, (s % 3600) / 60, s % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

/// `3725` → `1 h 2 min`, `600` → `10 min`.
pub fn human_duration(secs: u64) -> String {
    let (h, m) = (secs / 3600, (secs % 3600) / 60);
    match (h, m) {
        (0, 0) => tf!("{n} s", n = secs),
        (0, m) => tf!("{m} min", m = m),
        (h, 0) => tf!("{h} h", h = h),
        (h, m) => tf!("{h} h {m} min", h = h, m = m),
    }
}

/// One thing the lightbox can show.
#[derive(Debug, Clone, PartialEq)]
pub struct Slide {
    pub kind: SlideKind,
    /// Full-size source (images go through the proxy when it is on).
    pub src: String,
    /// The original, un-proxied URL ("Open original", download, share).
    pub original: String,
    /// Low-quality version shown first / used as a fallback.
    pub preview: Option<String>,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub blurhash: Option<String>,
    pub caption: Option<String>,
    pub entry_id: Option<i64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SlideKind {
    Image,
    Video,
    Embed,
}

/// Image slides for an entry's media list.
pub fn image_slides(
    media: &[Media],
    caption: Option<String>,
    entry_id: Option<i64>,
    proxy: bool,
) -> Vec<Slide> {
    media
        .iter()
        .filter(|m| m.kind == MediaKind::Image)
        .map(|m| Slide {
            kind: SlideKind::Image,
            src: proxied(&m.url, proxy),
            original: m.url.clone(),
            preview: m.preview_url.as_deref().map(|p| proxied(p, proxy)),
            width: m.width,
            height: m.height,
            blurhash: m.blurhash.clone(),
            caption: caption.clone(),
            entry_id,
        })
        .collect()
}

/// The slide for an entry's video.
pub fn video_slide(src: &VideoSrc, caption: Option<String>, entry_id: Option<i64>) -> Slide {
    let (kind, url) = match src {
        VideoSrc::Direct { url, .. } => (SlideKind::Video, url.clone()),
        VideoSrc::Embed { url, .. } => (SlideKind::Embed, url.clone()),
    };
    Slide {
        kind,
        src: url.clone(),
        original: url,
        preview: src.poster().map(String::from),
        width: None,
        height: None,
        blurhash: None,
        caption,
        entry_id,
    }
}

// ── Blurhash ────────────────────────────────────────────────────────────────

#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
const B83: &[u8] =
    b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz#$%*+,-.:;=?@[]^_{|}~";

#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
fn b83(s: &[u8]) -> Option<u32> {
    s.iter().try_fold(0u32, |acc, c| {
        let d = B83.iter().position(|x| x == c)? as u32;
        Some(acc * 83 + d)
    })
}

#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
fn srgb_to_linear(v: u32) -> f64 {
    let x = v as f64 / 255.0;
    if x <= 0.04045 {
        x / 12.92
    } else {
        ((x + 0.055) / 1.055).powf(2.4)
    }
}

#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
fn linear_to_srgb(v: f64) -> u8 {
    let x = v.clamp(0.0, 1.0);
    let s = if x <= 0.0031308 {
        x * 12.92
    } else {
        1.055 * x.powf(1.0 / 2.4) - 0.055
    };
    (s * 255.0 + 0.5) as u8
}

#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
fn sign_pow(v: f64, e: f64) -> f64 {
    v.abs().powf(e).copysign(v)
}

/// Decode a blurhash into `w × h` RGBA pixels.
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
pub fn decode_blurhash(hash: &str, w: usize, h: usize) -> Option<Vec<u8>> {
    let b = hash.as_bytes();
    if b.len() < 6 {
        return None;
    }
    let size = b83(&b[0..1])?;
    let (nx, ny) = ((size % 9 + 1) as usize, (size / 9 + 1) as usize);
    if b.len() != 4 + 2 * nx * ny {
        return None;
    }
    let max_ac = (b83(&b[1..2])? as f64 + 1.0) / 166.0;
    let mut colors = Vec::with_capacity(nx * ny);
    let dc = b83(&b[2..6])?;
    colors.push([
        srgb_to_linear(dc >> 16),
        srgb_to_linear((dc >> 8) & 255),
        srgb_to_linear(dc & 255),
    ]);
    for i in 1..nx * ny {
        let v = b83(&b[4 + i * 2..6 + i * 2])?;
        let q = |x: u32| sign_pow((x as f64 - 9.0) / 9.0, 2.0) * max_ac;
        colors.push([q(v / (19 * 19)), q((v / 19) % 19), q(v % 19)]);
    }
    let mut px = vec![0u8; w * h * 4];
    for y in 0..h {
        for x in 0..w {
            let mut c = [0f64; 3];
            for j in 0..ny {
                for i in 0..nx {
                    let basis = (std::f64::consts::PI * x as f64 * i as f64 / w as f64).cos()
                        * (std::f64::consts::PI * y as f64 * j as f64 / h as f64).cos();
                    let col = colors[i + j * nx];
                    for k in 0..3 {
                        c[k] += col[k] * basis;
                    }
                }
            }
            let o = (y * w + x) * 4;
            px[o] = linear_to_srgb(c[0]);
            px[o + 1] = linear_to_srgb(c[1]);
            px[o + 2] = linear_to_srgb(c[2]);
            px[o + 3] = 255;
        }
    }
    Some(px)
}

thread_local! {
    static BLUR_CACHE: RefCell<HashMap<String, Option<String>>> = RefCell::new(HashMap::new());
}

/// A small PNG data URL for a blurhash (cached), for use as a placeholder
/// background behind images that are still loading.
pub fn blurhash_url(hash: &str) -> Option<String> {
    if let Some(hit) = BLUR_CACHE.with(|c| c.borrow().get(hash).cloned()) {
        return hit;
    }
    let url = render_blurhash(hash);
    BLUR_CACHE.with(|c| {
        let mut c = c.borrow_mut();
        if c.len() > 2000 {
            c.clear();
        }
        c.insert(hash.to_string(), url.clone());
    });
    url
}

#[cfg(target_arch = "wasm32")]
fn render_blurhash(hash: &str) -> Option<String> {
    use wasm_bindgen::{Clamped, JsCast};
    const W: usize = 24;
    const H: usize = 18;
    let px = decode_blurhash(hash, W, H)?;
    let canvas: web_sys::HtmlCanvasElement = leptos::prelude::document()
        .create_element("canvas")
        .ok()?
        .dyn_into()
        .ok()?;
    canvas.set_width(W as u32);
    canvas.set_height(H as u32);
    let ctx: web_sys::CanvasRenderingContext2d = canvas.get_context("2d").ok()??.dyn_into().ok()?;
    let data =
        web_sys::ImageData::new_with_u8_clamped_array_and_sh(Clamped(&px), W as u32, H as u32)
            .ok()?;
    ctx.put_image_data(&data, 0.0, 0.0).ok()?;
    canvas.to_data_url().ok()
}

#[cfg(not(target_arch = "wasm32"))]
fn render_blurhash(_hash: &str) -> Option<String> {
    None
}

/// CSS `background` for an image placeholder: the blurhash if there is one.
pub fn placeholder_style(hash: Option<&str>) -> String {
    match hash.and_then(blurhash_url) {
        Some(u) => format!("background-image:url({u});background-size:cover"),
        None => String::new(),
    }
}

/// Zoom and pan of the image in the viewer. `scale` 1 is fit-to-screen;
/// `x`/`y` move the image (CSS pixels) from its centred position.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Zoom {
    pub scale: f64,
    pub x: f64,
    pub y: f64,
}

impl Default for Zoom {
    fn default() -> Self {
        Zoom {
            scale: 1.0,
            x: 0.0,
            y: 0.0,
        }
    }
}

/// Largest zoom (×8 the fitted size).
pub const ZOOM_MAX: f64 = 8.0;
/// One button press or `+` / `-` key.
pub const ZOOM_STEP: f64 = 1.5;

impl Zoom {
    pub fn is_fit(&self) -> bool {
        self.scale <= 1.0 + 1e-3
    }

    /// Zoom by `factor`, keeping the point (`px`, `py`), measured from the
    /// image's on-screen centre, under the pointer. `w`/`h` are the fitted
    /// (unzoomed) image size, used to keep the image on screen.
    pub fn zoom_at(self, factor: f64, px: f64, py: f64, w: f64, h: f64) -> Zoom {
        let scale = (self.scale * factor).clamp(1.0, ZOOM_MAX);
        if scale <= 1.0 + 1e-3 {
            return Zoom::default();
        }
        let k = 1.0 - scale / self.scale;
        Zoom {
            scale,
            x: self.x + px * k,
            y: self.y + py * k,
        }
        .clamped(w, h)
    }

    /// Move a zoomed image; fitted images don't pan.
    pub fn pan(self, dx: f64, dy: f64, w: f64, h: f64) -> Zoom {
        if self.is_fit() {
            return self;
        }
        Zoom {
            x: self.x + dx,
            y: self.y + dy,
            ..self
        }
        .clamped(w, h)
    }

    /// Keep the image covering the centre: it can move at most half of the
    /// extra size each way.
    fn clamped(self, w: f64, h: f64) -> Zoom {
        let mx = (self.scale - 1.0) * w / 2.0;
        let my = (self.scale - 1.0) * h / 2.0;
        Zoom {
            x: self.x.clamp(-mx, mx),
            y: self.y.clamp(-my, my),
            ..self
        }
    }

    /// The CSS transform for the image.
    pub fn transform(&self) -> String {
        if self.is_fit() {
            String::new()
        } else {
            format!(
                "translate({:.1}px, {:.1}px) scale({:.3})",
                self.x, self.y, self.scale
            )
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zoom_keeps_the_pointed_spot_still_and_stays_on_screen() {
        let (w, h) = (800.0, 600.0);
        // Zooming at the centre doesn't move the image.
        let z = Zoom::default().zoom_at(2.0, 0.0, 0.0, w, h);
        assert_eq!((z.scale, z.x, z.y), (2.0, 0.0, 0.0));
        // Zooming at a point 100px right of centre: that spot stays put
        // (its offset from the centre doubles, the image moves 100px left).
        let z = Zoom::default().zoom_at(2.0, 100.0, 0.0, w, h);
        assert_eq!((z.x, z.y), (-100.0, 0.0));
        assert_eq!(z.x + 100.0 * z.scale, 100.0);
        // Limits: ×8 at most; back to 1 resets the position.
        assert_eq!(
            Zoom::default().zoom_at(100.0, 0.0, 0.0, w, h).scale,
            ZOOM_MAX
        );
        assert_eq!(z.zoom_at(0.1, 50.0, 50.0, w, h), Zoom::default());
        // Panning stops at the edge: at ×2 the image may move w/2 each way.
        let z = Zoom::default()
            .zoom_at(2.0, 0.0, 0.0, w, h)
            .pan(10_000.0, -10_000.0, w, h);
        assert_eq!((z.x, z.y), (400.0, -300.0));
        // Fitted images don't pan.
        assert_eq!(Zoom::default().pan(50.0, 50.0, w, h), Zoom::default());
        assert_eq!(Zoom::default().transform(), "");
    }

    #[test]
    fn embeds() {
        let yt = "https://www.youtube-nocookie.com/embed/dQw4w9WgXcQ?autoplay=0&rel=0";
        for u in [
            "https://www.youtube.com/watch?v=dQw4w9WgXcQ&t=10",
            "https://youtu.be/dQw4w9WgXcQ",
            "https://www.youtube.com/v/dQw4w9WgXcQ?version=3",
            "https://youtube.com/shorts/dQw4w9WgXcQ",
        ] {
            assert_eq!(embed_url(u, false).as_deref(), Some(yt), "{u}");
        }
        assert_eq!(
            embed_url("https://vimeo.com/76979871", true).as_deref(),
            Some("https://player.vimeo.com/video/76979871?autoplay=1&dnt=1")
        );
        assert!(embed_url("https://vimeo.com/channels", false).is_none());
        assert!(
            embed_url("https://www.bilibili.com/video/BV1xx411c7mD/", false)
                .unwrap()
                .contains("bvid=BV1xx411c7mD")
        );
        assert!(embed_url("https://example.com/watch?v=1", false).is_none());
    }

    #[test]
    fn picks_video_source() {
        let media = vec![Media {
            kind: MediaKind::Video,
            url: "https://www.youtube.com/v/abc123".into(),
            mime: Some("application/x-shockwave-flash".into()),
            width: None,
            height: None,
            preview_url: Some("https://i.ytimg.com/vi/abc123/hq.jpg".into()),
            duration_secs: None,
            blurhash: None,
        }];
        match video_source(None, &media, &[], false, false) {
            Some(VideoSrc::Embed { url, poster }) => {
                assert!(url.contains("/embed/abc123"));
                assert_eq!(
                    poster.as_deref(),
                    Some("https://i.ytimg.com/vi/abc123/hq.jpg")
                );
            }
            other => panic!("{other:?}"),
        }
        let att = vec![Attachment {
            url: "https://cdn.test/v.mp4".into(),
            mime: Some("video/mp4".into()),
            size: None,
            title: None,
            duration_secs: Some(30),
            rel: None,
        }];
        assert!(matches!(
            video_source(None, &[], &att, false, false),
            Some(VideoSrc::Direct { .. })
        ));
        assert!(video_source(Some("https://blog.test/post"), &[], &[], false, false).is_none());
    }

    #[test]
    fn clocks() {
        assert_eq!(clock(75.4), "1:15");
        assert_eq!(clock(3725.0), "1:02:05");
        assert_eq!(clock(f64::NAN), "0:00");
        assert_eq!(human_duration(3725), "1 h 2 min");
        assert_eq!(human_duration(600), "10 min");
    }

    #[test]
    fn blurhash_decodes() {
        // Reference hash from the blurhash project README.
        let px = decode_blurhash("LEHV6nWB2yk8pyo0adR*.7kCMdnj", 4, 3).unwrap();
        assert_eq!(px.len(), 4 * 3 * 4);
        assert!(px.chunks(4).all(|p| p[3] == 255));
        assert!(decode_blurhash("bad", 4, 3).is_none());
        assert!(decode_blurhash("LEHV6nWB2yk8pyo0adR*.7kCMdn", 4, 3).is_none());
    }
}
