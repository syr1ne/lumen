//! Loading images for the proxy (`/proxy/image`): originals, and thumbnails
//! downscaled to the width a grid tile or card shows them at. Both are kept
//! in the disk cache ([`ImageCache`]).
//!
//! Widths are snapped to a few sizes ([`WIDTHS`]), so each picture has at
//! most a handful of copies. Only JPEG, PNG and WebP are decoded, in pure
//! Rust; anything else (GIF, AVIF, BMP, icons), animations, pictures that
//! are already that narrow, pictures too large to decode safely and copies
//! that wouldn't be smaller are passed through as they are. Opaque copies
//! are JPEG; ones with transparency are lossless WebP (the pure-Rust WebP
//! encoders that are mature and permissively licensed are lossless only).
//! Decoding and encoding run on the blocking pool, a few at a time. SVG
//! never gets here: the proxy refuses it before anything is decoded.
//! Identical thumbnail requests at once share one fetch and resize, and
//! only a few originals are held in memory at once.

use std::{
    collections::HashMap,
    io::Cursor,
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};

use bytes::Bytes;
use futures::future::{BoxFuture, FutureExt, Shared, WeakShared};
use image::{
    DynamicImage, ExtendedColorType, ImageDecoder, ImageEncoder, ImageFormat, ImageReader, Limits,
    codecs::{
        jpeg::JpegEncoder,
        png::PngDecoder,
        webp::{WebPDecoder, WebPEncoder},
    },
    imageops::FilterType,
    metadata::Orientation,
};
use lumen_core::{FetchError, Fetcher};
use tokio::sync::Semaphore;

use crate::image_cache::{ImageCache, variant_key};

/// The widths thumbnails are made at, in pixels; others are rounded up to
/// the next one (and down to the largest).
pub const WIDTHS: [u32; 6] = [160, 320, 480, 640, 960, 1280];
/// The width warmed after a refresh: a 200–240 px grid tile on a 2x screen.
pub const PREFETCH_WIDTH: u32 = 480;
/// Most new entries per refresh whose first picture is warmed.
pub const MAX_WARM_PER_REFRESH: usize = 20;
/// Images larger than this aren't proxied.
pub const MAX_IMAGE_BYTES: usize = 12 * 1024 * 1024;
const FETCH_TIMEOUT: Duration = Duration::from_secs(20);
/// Decompression bombs: pictures wider or taller than this, with more
/// pixels than [`MAX_PIXELS`], or needing more memory than [`MAX_ALLOC`] to
/// decode, are passed through instead.
const MAX_SIDE: u32 = 16_384;
const MAX_PIXELS: u64 = 40_000_000;
const MAX_ALLOC: u64 = 256 * 1024 * 1024;
const JPEG_QUALITY: u8 = 80;
/// Pictures waiting to be warmed, server-wide; more are skipped.
const MAX_WARM_QUEUE: usize = 500;
/// Pictures warmed at once, server-wide.
const WARM_AT_ONCE: usize = 2;
/// Originals in memory at once, server-wide: those being fetched, and for
/// thumbnails, those waiting for or in a resize (each up to
/// [`MAX_IMAGE_BYTES`]).
const ORIGINALS_AT_ONCE: usize = 16;

/// The thumbnail width for a requested one.
pub fn snap_width(width: u32) -> u32 {
    WIDTHS
        .iter()
        .copied()
        .find(|&w| w >= width)
        .unwrap_or(WIDTHS[WIDTHS.len() - 1])
}

/// The raster image type the proxy may pass on for a `Content-Type`, as
/// one of its own strings: the host's parameters and spelling are never
/// sent back. SVG is refused: it can carry scripts, and the proxy serves
/// from Lumen's own origin.
pub fn image_type(content_type: &str) -> Option<&'static str> {
    let t = content_type
        .split(';')
        .next()
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase();
    Some(match t.as_str() {
        "image/jpeg" => "image/jpeg",
        "image/png" => "image/png",
        "image/gif" => "image/gif",
        "image/webp" => "image/webp",
        "image/avif" => "image/avif",
        "image/bmp" => "image/bmp",
        "image/x-icon" => "image/x-icon",
        "image/vnd.microsoft.icon" => "image/vnd.microsoft.icon",
        _ => return None,
    })
}

/// Is this a raster image type the proxy may pass on (see [`image_type`])?
pub fn allowed_image_type(content_type: &str) -> bool {
    image_type(content_type).is_some()
}

/// The picture an entry shows in a grid or list (the web client's
/// `thumbnailOf`): the first image's preview or address, else the first
/// preview (a video's poster).
pub fn first_picture(media: &serde_json::Value) -> Option<String> {
    let items = media.as_array()?;
    let str_of = |m: &serde_json::Value, k: &str| {
        m.get(k)
            .and_then(serde_json::Value::as_str)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
    };
    let has_url = |m: &&serde_json::Value| str_of(m, "url").is_some();
    let first = items
        .iter()
        .filter(has_url)
        .find(|m| m.get("kind").and_then(serde_json::Value::as_str) == Some("image"))
        .or_else(|| {
            items
                .iter()
                .filter(has_url)
                .find(|m| str_of(m, "preview_url").is_some())
        })?;
    str_of(first, "preview_url").or_else(|| str_of(first, "url"))
}

/// A resized picture.
#[derive(Debug)]
pub struct Thumb {
    pub content_type: &'static str,
    pub body: Vec<u8>,
}

/// Downscales a picture to `width` pixels (its height keeps the shape).
/// `None`: pass the original through (see the module docs for when).
pub fn resize(data: &[u8], width: u32) -> Option<Thumb> {
    let format = image::guess_format(data).ok()?;
    let animated = match format {
        ImageFormat::Jpeg => false,
        ImageFormat::Png => PngDecoder::new(Cursor::new(data)).ok()?.is_apng().ok()?,
        ImageFormat::WebP => WebPDecoder::new(Cursor::new(data)).ok()?.has_animation(),
        _ => return None,
    };
    if animated {
        return None;
    }
    let mut reader = ImageReader::with_format(Cursor::new(data), format);
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_SIDE);
    limits.max_image_height = Some(MAX_SIDE);
    limits.max_alloc = Some(MAX_ALLOC);
    reader.limits(limits);
    let mut decoder = reader.into_decoder().ok()?;
    let (w, h) = decoder.dimensions();
    if u64::from(w) * u64::from(h) > MAX_PIXELS {
        return None;
    }
    let orientation = decoder.orientation().unwrap_or(Orientation::NoTransforms);
    let shown_width = match orientation {
        Orientation::Rotate90
        | Orientation::Rotate270
        | Orientation::Rotate90FlipH
        | Orientation::Rotate270FlipH => h,
        _ => w,
    };
    // Never upscale.
    if shown_width <= width {
        return None;
    }
    // Kept for colour-managed (wide-gamut) photos, when it describes RGB.
    let icc = decoder
        .icc_profile()
        .ok()
        .flatten()
        .filter(|p| p.get(16..20) == Some(b"RGB "));
    let mut img = DynamicImage::from_decoder(decoder).ok()?;
    // The browser turns the original by its EXIF orientation; the copy
    // has no EXIF, so it is turned here.
    img.apply_orientation(orientation);
    let thumb = encode(&downscale(&img, width), icc)?;
    (thumb.body.len() < data.len()).then_some(thumb)
}

/// `img` at `width` pixels wide. Big reductions average blocks of pixels
/// first (fast), then filter the last step (smooth).
fn downscale(img: &DynamicImage, width: u32) -> DynamicImage {
    let scaled = |w: u32| {
        let h = u64::from(img.height()) * u64::from(w) / u64::from(img.width().max(1));
        u32::try_from(h).unwrap_or(u32::MAX).max(1)
    };
    let height = scaled(width);
    if img.width() >= width.saturating_mul(3) {
        img.thumbnail_exact(width * 2, scaled(width * 2))
            .resize_exact(width, height, FilterType::Triangle)
    } else {
        img.resize_exact(width, height, FilterType::Triangle)
    }
}

fn encode(img: &DynamicImage, icc: Option<Vec<u8>>) -> Option<Thumb> {
    let mut body = Vec::new();
    let transparent = img.color().has_alpha() && img.to_rgba8().pixels().any(|p| p.0[3] < u8::MAX);
    if transparent {
        let rgba = img.to_rgba8();
        let mut encoder = WebPEncoder::new_lossless(&mut body);
        if let Some(p) = icc {
            let _ = encoder.set_icc_profile(p);
        }
        encoder
            .write_image(
                rgba.as_raw(),
                rgba.width(),
                rgba.height(),
                ExtendedColorType::Rgba8,
            )
            .ok()?;
        Some(Thumb {
            content_type: "image/webp",
            body,
        })
    } else {
        let rgb = img.to_rgb8();
        let mut encoder = JpegEncoder::new_with_quality(&mut body, JPEG_QUALITY);
        if let Some(p) = icc {
            let _ = encoder.set_icc_profile(p);
        }
        encoder
            .write_image(
                rgb.as_raw(),
                rgb.width(),
                rgb.height(),
                ExtendedColorType::Rgb8,
            )
            .ok()?;
        Some(Thumb {
            content_type: "image/jpeg",
            body,
        })
    }
}

/// Why an image couldn't be loaded.
#[derive(Debug, Clone)]
pub enum LoadError {
    Fetch(FetchError),
    /// The address answered with something other than a raster image.
    NotAnImage,
}

type Loaded = Result<(String, Bytes), LoadError>;
type Work = BoxFuture<'static, Loaded>;

/// Thumbnails being made, by [`variant_key`]: a request for one already
/// under way waits for it instead of fetching and resizing again. Entries
/// are weak, so the work stops once no one waits for it (every request
/// cancelled), and each is removed when its last request is done.
#[derive(Default)]
struct Flights(Mutex<HashMap<String, WeakShared<Work>>>);

impl std::fmt::Debug for Flights {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Flights")
            .field("in_flight", &self.lock().len())
            .finish()
    }
}

impl Flights {
    fn lock(&self) -> MutexGuard<'_, HashMap<String, WeakShared<Work>>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The result of the work under `key`: joins the one under way, or
    /// starts `start`'s.
    async fn run(&self, key: String, start: impl FnOnce() -> Work) -> Loaded {
        let flight = {
            let mut map = self.lock();
            match map.get(&key).and_then(WeakShared::upgrade) {
                Some(flight) => flight,
                None => {
                    let flight = start().shared();
                    if let Some(weak) = flight.downgrade() {
                        map.insert(key.clone(), weak);
                    }
                    flight
                }
            }
        };
        let mut waiter = Waiter {
            flights: self,
            key,
            flight: Some(flight),
        };
        waiter.flight.as_mut().expect("set above").await
    }
}

/// One request's share of a flight. Dropped when the request is done or
/// cancelled: lets go of its share, then removes the entry if no one else
/// holds one.
struct Waiter<'a> {
    flights: &'a Flights,
    key: String,
    flight: Option<Shared<Work>>,
}

impl Drop for Waiter<'_> {
    fn drop(&mut self) {
        self.flight = None;
        let mut map = self.flights.lock();
        if map
            .get(&self.key)
            .is_some_and(|weak| weak.upgrade().is_none())
        {
            map.remove(&self.key);
        }
    }
}

/// Loads images for the proxy and the refresher's warming. Cheap to clone;
/// clones share the cache and the limits.
#[derive(Debug, Clone)]
pub struct ImageLoader {
    cache: Arc<ImageCache>,
    fetcher: Fetcher,
    /// Resizes running at once.
    cpu: Arc<Semaphore>,
    /// Pictures warmed at once.
    warm: Arc<Semaphore>,
    /// Pictures waiting to be warmed.
    queued: Arc<AtomicUsize>,
    /// Originals in memory at once ([`ORIGINALS_AT_ONCE`]).
    originals: Arc<Semaphore>,
    /// Thumbnails being made.
    flights: Arc<Flights>,
}

impl ImageLoader {
    pub fn new(cache: Arc<ImageCache>, fetcher: Fetcher) -> Self {
        let cpus = std::thread::available_parallelism().map_or(2, |n| n.get().clamp(1, 4));
        Self {
            cache,
            fetcher,
            cpu: Arc::new(Semaphore::new(cpus)),
            warm: Arc::new(Semaphore::new(WARM_AT_ONCE)),
            queued: Arc::new(AtomicUsize::new(0)),
            originals: Arc::new(Semaphore::new(ORIGINALS_AT_ONCE)),
            flights: Arc::default(),
        }
    }

    /// The image as its host serves it: its content type and bytes.
    pub async fn original(&self, url: &str) -> Result<(String, Bytes), LoadError> {
        if let Some(hit) = self.cache.get(url).await {
            return Ok(hit);
        }
        let (content_type, body) = {
            let _original = self.originals.acquire().await;
            self.fetch(url).await?
        };
        self.cache.put(url, &content_type, &body).await;
        Ok((content_type, body))
    }

    /// The image at most `width` pixels wide (snapped to [`WIDTHS`]), or
    /// the original when it isn't resized.
    /// Identical requests at once share one load.
    pub async fn thumbnail(&self, url: &str, width: u32) -> Result<(String, Bytes), LoadError> {
        let width = snap_width(width);
        let key = variant_key(url, width);
        let me = self.clone();
        let url = url.to_owned();
        let work_key = key.clone();
        self.flights
            .run(key, move || {
                async move { me.make_thumbnail(&url, width, &work_key).await }.boxed()
            })
            .await
    }

    /// The thumbnail under `key`, from the cache or made now.
    async fn make_thumbnail(&self, url: &str, width: u32, key: &str) -> Loaded {
        if let Some(hit) = self.cache.get(key).await {
            return Ok(hit);
        }
        // Held until the copy is made: originals waiting for a resize take
        // memory too.
        let _original = self.originals.acquire().await;
        // The original from the cache when it is there; one fetched for a
        // thumbnail isn't kept (the copy is what is asked for again).
        let (content_type, body) = match self.cache.get(url).await {
            Some(hit) => hit,
            None => self.fetch(url).await?,
        };
        let (content_type, body) = match self.resized(body.clone(), width).await {
            Some(t) => (t.content_type.to_owned(), Bytes::from(t.body)),
            None => (content_type, body),
        };
        self.cache.put(key, &content_type, &body).await;
        Ok((content_type, body))
    }

    async fn resized(&self, body: Bytes, width: u32) -> Option<Thumb> {
        let permit = self.cpu.clone().acquire_owned().await.ok()?;
        tokio::task::spawn_blocking(move || {
            let _permit = permit;
            resize(&body, width)
        })
        .await
        .ok()
        .flatten()
    }

    async fn fetch(&self, url: &str) -> Result<(String, Bytes), LoadError> {
        let img = self
            .fetcher
            .get(url, MAX_IMAGE_BYTES, Some(FETCH_TIMEOUT))
            .await
            .map_err(LoadError::Fetch)?;
        let content_type = img
            .content_type
            .as_deref()
            .and_then(image_type)
            .ok_or(LoadError::NotAnImage)?;
        Ok((content_type.to_owned(), img.body))
    }

    /// Makes [`PREFETCH_WIDTH`] thumbnails of these pictures in the
    /// background, so the grid shows them at once. Only while the disk
    /// cache is on (otherwise the work would be thrown away); a few at a
    /// time server-wide, and skipped when too many are waiting. Failures
    /// are logged at debug level.
    pub fn warm(&self, urls: Vec<String>) {
        let urls: Vec<String> = urls
            .iter()
            .filter_map(|u| url::Url::parse(u).ok())
            .filter(|u| matches!(u.scheme(), "http" | "https"))
            .map(String::from)
            .collect();
        let n = urls.len();
        if n == 0 || !self.cache.is_enabled() {
            return;
        }
        if self.queued.fetch_add(n, Ordering::Relaxed) + n > MAX_WARM_QUEUE {
            self.queued.fetch_sub(n, Ordering::Relaxed);
            tracing::debug!(pictures = n, "thumbnail warming is behind; skipped");
            return;
        }
        let me = self.clone();
        tokio::spawn(async move {
            for url in urls {
                if let Ok(_permit) = me.warm.acquire().await
                    && let Err(e) = me.thumbnail(&url, PREFETCH_WIDTH).await
                {
                    tracing::debug!(url, error = ?e, "warming a thumbnail failed");
                }
                me.queued.fetch_sub(1, Ordering::Relaxed);
            }
        });
    }

    /// Whether warming does anything now (the disk cache is on).
    pub fn warms(&self) -> bool {
        self.cache.is_enabled()
    }

    /// Pictures waiting to be warmed (tests).
    pub fn warming(&self) -> usize {
        self.queued.load(Ordering::Relaxed)
    }
}

#[cfg(test)]
mod tests {
    use image::{GenericImageView, Rgb, RgbImage, Rgba, RgbaImage};
    use serde_json::json;

    use super::*;

    /// A photo-like picture (smooth gradients and some detail), as JPEG.
    fn photo(w: u32, h: u32) -> Vec<u8> {
        let img = RgbImage::from_fn(w, h, |x, y| {
            Rgb([
                u8::try_from(x * 255 / w).unwrap(),
                u8::try_from(y * 255 / h).unwrap(),
                u8::try_from((x ^ y) % 256).unwrap(),
            ])
        });
        let mut out = Vec::new();
        JpegEncoder::new_with_quality(&mut out, 95)
            .write_image(img.as_raw(), w, h, ExtendedColorType::Rgb8)
            .unwrap();
        out
    }

    fn png(img: &DynamicImage) -> Vec<u8> {
        let mut out = Cursor::new(Vec::new());
        img.write_to(&mut out, ImageFormat::Png).unwrap();
        out.into_inner()
    }

    #[test]
    fn widths_snap_up_to_a_few_sizes() {
        assert_eq!(snap_width(0), 160);
        assert_eq!(snap_width(1), 160);
        assert_eq!(snap_width(160), 160);
        assert_eq!(snap_width(161), 320);
        assert_eq!(snap_width(340), 480);
        assert_eq!(snap_width(480), 480);
        assert_eq!(snap_width(700), 960);
        assert_eq!(snap_width(1280), 1280);
        assert_eq!(snap_width(5000), 1280);
        assert_eq!(snap_width(u32::MAX), 1280);
    }

    #[test]
    fn photos_shrink_to_jpeg() {
        let original = photo(1600, 1200);
        let t = resize(&original, 320).expect("resized");
        assert_eq!(t.content_type, "image/jpeg");
        assert!(t.body.len() < original.len() / 4, "{}", t.body.len());
        let img = image::load_from_memory(&t.body).unwrap();
        assert_eq!(img.dimensions(), (320, 240));
    }

    #[test]
    fn small_ones_and_others_pass_through() {
        // Never upscaled.
        assert!(resize(&photo(300, 200), 320).is_none());
        assert!(resize(&photo(320, 200), 320).is_none());
        // Not a picture, or a format that isn't decoded.
        assert!(resize(b"\x89PNG\r\n\x1a\nfake", 320).is_none());
        assert!(resize(b"GIF89a\x01\x00\x01\x00", 320).is_none());
        assert!(resize(b"<svg xmlns=\"http://www.w3.org/2000/svg\"/>", 320).is_none());
        assert!(resize(b"", 320).is_none());
    }

    #[test]
    fn transparency_is_kept_as_webp() {
        let img = DynamicImage::ImageRgba8(RgbaImage::from_fn(800, 400, |x, _| {
            Rgba([200, 30, 30, if x < 400 { 0 } else { 255 }])
        }));
        let t = resize(&png(&img), 160).expect("resized");
        assert_eq!(t.content_type, "image/webp");
        let back = image::load_from_memory(&t.body).unwrap();
        assert_eq!(back.dimensions(), (160, 80));
        assert_eq!(back.to_rgba8().get_pixel(10, 10).0[3], 0);
        // An alpha channel that is all opaque is a JPEG.
        let opaque = DynamicImage::ImageRgba8(RgbaImage::from_fn(800, 400, |x, y| {
            Rgba([
                u8::try_from(x % 256).unwrap(),
                u8::try_from(y % 256).unwrap(),
                9,
                255,
            ])
        }));
        assert_eq!(
            resize(&png(&opaque), 160).unwrap().content_type,
            "image/jpeg"
        );
    }

    #[test]
    fn decompression_bombs_are_not_decoded() {
        let grey = |w: u32, h: u32| {
            let mut out = Vec::new();
            let pixels = vec![0u8; usize::try_from(w * h).unwrap()];
            image::codecs::png::PngEncoder::new_with_quality(
                &mut out,
                image::codecs::png::CompressionType::Fast,
                image::codecs::png::FilterType::NoFilter,
            )
            .write_image(&pixels, w, h, ExtendedColorType::L8)
            .unwrap();
            out
        };
        // Wider than the side limit; more pixels than the pixel limit
        // (a few hundred kilobytes that would decode to 168 MB as RGBA).
        assert!(resize(&grey(20_000, 2), 320).is_none());
        assert!(resize(&grey(7_000, 6_000), 320).is_none());
        // Just under both: resized.
        assert!(resize(&grey(6_000, 4_000), 320).is_some());
    }

    /// Identical requests at once fetch and resize once and get the same
    /// answer; failed and cancelled ones leave nothing behind.
    #[tokio::test]
    async fn identical_requests_share_one_load() {
        use lumen_core::{FetchSettings, Guard, PrivateNetworks};
        use wiremock::{Mock, MockServer, ResponseTemplate, matchers::path};

        let origin = MockServer::start().await;
        let jpeg = photo(1600, 1200);
        let slowly = |r: ResponseTemplate| r.set_delay(Duration::from_millis(200));
        Mock::given(path("/p.jpg"))
            .respond_with(slowly(
                ResponseTemplate::new(200)
                    .insert_header("content-type", "image/jpeg")
                    .set_body_bytes(jpeg.clone()),
            ))
            .expect(1)
            .mount(&origin)
            .await;
        Mock::given(path("/gone.jpg"))
            .respond_with(slowly(ResponseTemplate::new(404)))
            .expect(1)
            .mount(&origin)
            .await;
        Mock::given(path("/slow.jpg"))
            .respond_with(ResponseTemplate::new(200).set_delay(Duration::from_secs(30)))
            .mount(&origin)
            .await;
        let guard = Guard::new(PrivateNetworks::Block, ["127.0.0.1"]);
        let fetcher = Fetcher::new(&FetchSettings::default(), guard).unwrap();
        // No disk cache: only sharing can save the second fetch.
        let loader = ImageLoader::new(ImageCache::new(None), fetcher);
        let in_flight = || loader.flights.lock().len();

        // Widths that snap to the same size are the same request.
        let url = format!("{}/p.jpg", origin.uri());
        let all = futures::future::join_all((0..8).map(|i| loader.thumbnail(&url, 300 + i))).await;
        let first = all[0].as_ref().unwrap();
        assert_eq!(first.0, "image/jpeg");
        assert!(first.1.len() < jpeg.len());
        for got in &all {
            let got = got.as_ref().unwrap();
            assert_eq!((&got.0, &got.1), (&first.0, &first.1));
        }
        assert_eq!(in_flight(), 0);

        let gone = format!("{}/gone.jpg", origin.uri());
        let all = futures::future::join_all((0..4).map(|_| loader.thumbnail(&gone, 480))).await;
        assert!(all.iter().all(|r| matches!(
            r,
            Err(LoadError::Fetch(FetchError::Status { status, .. })) if status.as_u16() == 404
        )));
        assert_eq!(in_flight(), 0);

        let slow = format!("{}/slow.jpg", origin.uri());
        let cancelled =
            tokio::time::timeout(Duration::from_millis(100), loader.thumbnail(&slow, 480)).await;
        assert!(cancelled.is_err());
        assert_eq!(in_flight(), 0);
        origin.verify().await;
    }

    #[test]
    fn grid_pictures_follow_the_web_client() {
        assert_eq!(
            first_picture(&json!([
                { "kind": "video", "url": "https://v.test/1.mp4" },
                { "kind": "image", "url": "https://i.test/a.jpg", "preview_url": "https://i.test/a_s.jpg" },
                { "kind": "image", "url": "https://i.test/b.jpg" }
            ]))
            .as_deref(),
            Some("https://i.test/a_s.jpg")
        );
        assert_eq!(
            first_picture(&json!([{ "kind": "image", "url": "https://i.test/b.jpg" }])).as_deref(),
            Some("https://i.test/b.jpg")
        );
        assert_eq!(
            first_picture(&json!([
                { "kind": "video", "url": "https://v.test/1", "preview_url": "https://v.test/p.jpg" }
            ]))
            .as_deref(),
            Some("https://v.test/p.jpg")
        );
        assert_eq!(
            first_picture(&json!([{ "kind": "video", "url": "x" }])),
            None
        );
        assert_eq!(first_picture(&json!(null)), None);
    }
}
