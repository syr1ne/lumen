//! Loading images for the proxy (`/proxy/image`): originals, and thumbnails
//! downscaled to the width a grid tile or card shows them at. Both are kept
//! in the disk cache ([`ImageCache`]).
//!
//! Widths are snapped to a few sizes ([`WIDTHS`]), so each picture has at
//! most a handful of copies: the grid's, and screen-sized ones for the
//! lightbox ([`VIEW_WIDTHS`]), which shows a copy as wide as the screen
//! rather than a 50-megapixel original. Only JPEG, PNG and WebP are decoded, in pure
//! Rust; anything else (GIF, AVIF, BMP, icons), animations, pictures that
//! are already that narrow and copies that wouldn't be smaller are passed
//! through as they are. Very large JPEGs and PNGs (photo archives publish
//! 100+ MB, 100+ megapixel originals) are scaled while they are decoded,
//! so they get a thumbnail too, and a grid never loads them whole. Each
//! original is decoded once for the grid's widths ([`MADE_TOGETHER`]).
//! Opaque copies are JPEG; ones with transparency are lossless WebP (the
//! pure-Rust WebP encoders that are mature and permissively licensed are
//! lossless only). Decoding and encoding run on the blocking pool, a few at
//! a time. SVG
//! never gets here: the proxy refuses it before anything is decoded.
//! Identical thumbnail requests at once share one fetch and resize, and
//! only a few originals are held in memory at once.
//!
//! A loader for an account ([`ImageLoader::for_account`], the proxy's) is
//! held to that account's limits ([`ImageLimits`]): fetches from images'
//! hosts come out of a per-minute budget, and only a few large originals
//! download at once. The refresher's warming is the server's own work and
//! isn't counted. Work shared by requests belongs to no account: each
//! request pays before it starts the work (a fetch from its budget, a
//! large-download slot), joining work under way is free, and an account
//! that can't pay can't start any, so it never refuses another account's
//! request for the same picture ([`ImageLoader::thumbnail`]).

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

use crate::{
    image_cache::{ImageCache, variant_key},
    limits::{FetchCharge, ImageLimits, Slot},
};

/// The widths thumbnails are made at, in pixels; others are rounded up to
/// the next one (and down to the largest). Up to [`MAX_GRID_WIDTH`] for
/// tiles, cards and lists; the rest ([`VIEW_WIDTHS`]) for the lightbox.
pub const WIDTHS: [u32; 9] = [160, 320, 480, 640, 960, 1280, 1920, 2560, 3840];
/// The widest grid copy (the web client's `THUMB_WIDTHS`).
pub const MAX_GRID_WIDTH: u32 = 1280;
/// The screen-sized copies the lightbox shows (the web client's
/// `VIEW_WIDTHS`): its width times the device pixel ratio, rounded up.
pub const VIEW_WIDTHS: [u32; 4] = [1280, 1920, 2560, 3840];
/// The width warmed after a refresh: a 200–240 px grid tile on a 2x screen.
pub const PREFETCH_WIDTH: u32 = 480;
/// Most new entries per refresh whose first picture is warmed.
pub const MAX_WARM_PER_REFRESH: usize = 20;
/// Images larger than this aren't proxied.
pub const MAX_IMAGE_BYTES: usize = 12 * 1024 * 1024;
/// Largest original passed on as a download (the lightbox's Download
/// button, `download=true`): fetched a few at a time ([`BIG_AT_ONCE`]) and
/// never kept in the cache.
pub const MAX_DOWNLOAD_BYTES: usize = 64 * 1024 * 1024;
/// Originals up to this size still get a thumbnail (fetched one at a time,
/// [`BIG_AT_ONCE`]); they are never passed on whole.
pub const MAX_THUMB_SOURCE_BYTES: usize = 256 * 1024 * 1024;
const FETCH_TIMEOUT: Duration = Duration::from_secs(20);
/// For originals larger than [`MAX_IMAGE_BYTES`].
const BIG_FETCH_TIMEOUT: Duration = Duration::from_secs(120);
/// Originals larger than [`MAX_IMAGE_BYTES`] in memory at once, server-wide.
const BIG_AT_ONCE: usize = 3;
/// How long a thumbnail request waits for a copy being made before it is
/// answered "not ready yet" ([`PENDING_PNG`]) while the copy goes on being
/// made. A browser opens only six connections to a server over plain HTTP:
/// a few pictures that take long (a 100 MB original to download) would
/// otherwise hold them all, and every other picture would wait behind them.
pub const ANSWER_WITHIN: Duration = Duration::from_millis(1500);
/// Copies still being made after their request was answered, server-wide;
/// beyond that, requests wait for their copy as before (holding their
/// connection), so scrolling past hundreds of pictures doesn't leave
/// hundreds of downloads running unasked.
const DETACHED_AT_ONCE: usize = 24;
/// The "not ready yet" answer: a transparent 1×1 PNG, never cached. Clients
/// keep the picture's place and ask again shortly (the web client's
/// `installImageFallback`).
pub const PENDING_PNG: &[u8] = &[
    0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1f, 0x15, 0xc4,
    0x89, 0x00, 0x00, 0x00, 0x0b, 0x49, 0x44, 0x41, 0x54, 0x78, 0xda, 0x63, 0x60, 0x00, 0x02, 0x00,
    0x00, 0x05, 0x00, 0x01, 0xe9, 0xfa, 0xdc, 0xd8, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4e, 0x44,
    0xae, 0x42, 0x60, 0x82,
];

/// A thumbnail request's answer within [`ANSWER_WITHIN`].
#[derive(Debug)]
pub enum Ready {
    /// Made (or failed) in time.
    Done(Result<(String, Bytes), LoadError>),
    /// Still being made: ask again shortly.
    Pending,
}

/// The widths made together from one original (whichever grid width is
/// asked for first): the low-resolution copy grid tiles show while their
/// sharp one loads ([`LOW_WIDTH`]), and the widths tiles and cards use. A
/// lightbox copy ([`VIEW_WIDTHS`] above [`MAX_GRID_WIDTH`]) is made alone:
/// the grid has made its own by then.
const MADE_TOGETHER: [u32; 4] = [LOW_WIDTH, 320, 480, 640];
/// The width of the low-resolution copy grid tiles load first (the web
/// client's `LOW_THUMB_WIDTH`).
pub const LOW_WIDTH: u32 = 160;
/// A lightbox copy ([`VIEW_WIDTHS`]) of an original no wider than it is
/// still made from originals heavier than this (PNG photos run to several
/// megabytes), when it is at most half their size.
const REENCODE_OVER: usize = 2 * 1024 * 1024;
/// Decompression bombs: pictures wider or taller than this, with more
/// pixels than [`MAX_PIXELS`], or needing more memory than [`MAX_ALLOC`] to
/// decode, are passed through instead.
const MAX_SIDE: u32 = 16_384;
const MAX_PIXELS: u64 = 40_000_000;
const MAX_ALLOC: u64 = 256 * 1024 * 1024;
/// Pictures larger than [`MAX_PIXELS`] (or wider or taller than
/// [`MAX_SIDE`]) are scaled while decoding, up to this many pixels; larger
/// ones get no thumbnail.
const MAX_SCALED_PIXELS: u64 = 200_000_000;
/// A progressive JPEG keeps every coefficient (2 bytes per sample) until
/// its last scan, whatever the scale: larger ones get no thumbnail, and
/// those over [`MAX_ALLOC`] are decoded one at a time ([`PROGRESSIVE`]).
const MAX_PROGRESSIVE_ALLOC: u64 = 512 * 1024 * 1024;
/// Held while a progressive JPEG over [`MAX_ALLOC`] is decoded.
static PROGRESSIVE: Mutex<()> = Mutex::new(());
const JPEG_QUALITY: u8 = 80;
/// Pictures waiting to be warmed, server-wide; more are skipped.
const MAX_WARM_QUEUE: usize = 500;
/// Pictures warmed at once, server-wide.
const WARM_AT_ONCE: usize = 2;
/// Originals in memory at once, server-wide: those being fetched, and for
/// thumbnails, those waiting for or in a resize (each up to
/// [`MAX_IMAGE_BYTES`]).
const ORIGINALS_AT_ONCE: usize = 8;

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
#[derive(Debug, Clone)]
pub struct Thumb {
    pub content_type: &'static str,
    pub body: Vec<u8>,
}

/// What [`resize`] made of a picture.
#[derive(Debug, Clone)]
pub enum Resized {
    /// A smaller copy.
    Thumb(Thumb),
    /// The original is fine as it is: already that narrow, a format that
    /// isn't decoded (GIF, AVIF, …), an animation, or a copy that wouldn't
    /// be smaller.
    Original,
    /// Too large to decode safely, even scaled down: no copy, and the
    /// original is far too heavy to show in a grid.
    TooLarge,
}

impl Resized {
    /// The copy, if one was made (tests).
    #[cfg(test)]
    fn thumb(self) -> Option<Thumb> {
        match self {
            Self::Thumb(t) => Some(t),
            _ => None,
        }
    }
}

/// Downscales a picture to `width` pixels (its height keeps the shape).
/// Pictures within [`MAX_PIXELS`] are decoded whole; larger JPEGs are
/// decoded at 1/2, 1/4 or 1/8 scale and larger PNGs a row at a time, up to
/// [`MAX_SCALED_PIXELS`], so memory stays small whatever the original's size.
pub fn resize(data: &[u8], width: u32) -> Resized {
    resize_many(data, &[width])
        .pop()
        .unwrap_or(Resized::Original)
}

/// [`resize`] to several widths at once, from one decode: one answer per
/// width, in order.
pub fn resize_many(data: &[u8], widths: &[u32]) -> Vec<Resized> {
    let mut copies = Copies::new(data, widths);
    widths.iter().map(|&w| copies.at(w)).collect()
}

/// One decode of a picture and the copies made from it. Each copy is made
/// from the narrowest one already made that is wider (or the decode), so a
/// few widths cost little more than the widest.
struct Copies<'a> {
    data: &'a [u8],
    decoded: Decoded,
    /// A lightbox copy of a heavy original no wider than it (a 9 MB PNG
    /// photo, say): encoded again at its own width when that is much
    /// lighter ([`REENCODE_OVER`]).
    reencode: bool,
    /// Copies made so far, before encoding.
    made: Vec<DynamicImage>,
}

impl<'a> Copies<'a> {
    /// Decodes `data` for copies at `widths`.
    fn new(data: &'a [u8], widths: &[u32]) -> Self {
        let narrowest = widths.iter().copied().min().unwrap_or(0);
        let widest = widths.iter().copied().max().unwrap_or(0);
        let reencode = narrowest > MAX_GRID_WIDTH && data.len() > REENCODE_OVER;
        Self {
            data,
            // Decoded even when it is no wider than the copy, to encode it again.
            decoded: decode_for(data, if reencode { 0 } else { narrowest }, widest),
            reencode,
            made: Vec::new(),
        }
    }

    /// The copy `width` pixels wide.
    fn at(&mut self, width: u32) -> Resized {
        let (img, icc, scaled) = match &self.decoded {
            Decoded::Image { img, icc, scaled } => (img, icc, *scaled),
            Decoded::Original => return Resized::Original,
            Decoded::TooLarge => return Resized::TooLarge,
        };
        let copy = if img.width() > width {
            let from = self
                .made
                .iter()
                .filter(|m| m.width() > width)
                .min_by_key(|m| m.width())
                .unwrap_or(img);
            let small = downscale(from, width);
            let encoded = encode(&small, icc.clone());
            self.made.push(small);
            encoded
        } else if scaled || self.reencode {
            // Only scaling made it that narrow: the original is larger still.
            // Or a heavy original for the lightbox, at its own width.
            encode(img, icc.clone())
        } else {
            // Never upscale.
            return Resized::Original;
        };
        let lighter = |t: &Thumb| {
            if self.reencode && img.width() <= width {
                t.body.len() < self.data.len() / 2
            } else {
                t.body.len() < self.data.len()
            }
        };
        match copy {
            Some(t) if scaled || lighter(&t) => Resized::Thumb(t),
            Some(_) => Resized::Original,
            None if scaled => Resized::TooLarge,
            None => Resized::Original,
        }
    }
}

/// A picture decoded for copies `narrowest`–`widest` pixels wide.
enum Decoded {
    /// Turned upright. `scaled`: decoded smaller than the original.
    Image {
        img: DynamicImage,
        icc: Option<Vec<u8>>,
        scaled: bool,
    },
    /// No copy: pass the original on (see [`Resized::Original`]).
    Original,
    /// No copy, and the original is too heavy to pass on.
    TooLarge,
}

fn decode_for(data: &[u8], narrowest: u32, widest: u32) -> Decoded {
    let Ok(format) = image::guess_format(data) else {
        return Decoded::Original;
    };
    let animated = match format {
        ImageFormat::Jpeg => Some(false),
        ImageFormat::Png => PngDecoder::new(Cursor::new(data))
            .ok()
            .and_then(|d| d.is_apng().ok()),
        ImageFormat::WebP => WebPDecoder::new(Cursor::new(data))
            .ok()
            .map(|d| d.has_animation()),
        _ => return Decoded::Original,
    };
    if animated != Some(false) {
        return Decoded::Original;
    }
    // The header alone: the size decides how the picture is decoded.
    let Ok((w, h)) = ImageReader::with_format(Cursor::new(data), format).into_dimensions() else {
        return Decoded::Original;
    };
    let pixels = u64::from(w) * u64::from(h);
    if w <= MAX_SIDE && h <= MAX_SIDE && pixels <= MAX_PIXELS {
        return decode_whole(data, format, narrowest);
    }
    if pixels > MAX_SCALED_PIXELS {
        return Decoded::TooLarge;
    }
    let scaled = match format {
        ImageFormat::Jpeg => jpeg_scaled(data, widest),
        ImageFormat::Png => png_scaled(data, widest),
        _ => None,
    };
    let Some((mut img, orientation, icc)) = scaled else {
        return Decoded::TooLarge;
    };
    img.apply_orientation(orientation);
    Decoded::Image {
        img,
        icc,
        scaled: true,
    }
}

/// [`decode_for`] for pictures small enough to decode whole; `Original`
/// when the picture is no wider than `narrowest` already.
fn decode_whole(data: &[u8], format: ImageFormat, narrowest: u32) -> Decoded {
    let mut reader = ImageReader::with_format(Cursor::new(data), format);
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_SIDE);
    limits.max_image_height = Some(MAX_SIDE);
    limits.max_alloc = Some(MAX_ALLOC);
    reader.limits(limits);
    let Ok(mut decoder) = reader.into_decoder() else {
        return Decoded::Original;
    };
    let (w, h) = decoder.dimensions();
    let orientation = decoder.orientation().unwrap_or(Orientation::NoTransforms);
    let shown_width = match orientation {
        Orientation::Rotate90
        | Orientation::Rotate270
        | Orientation::Rotate90FlipH
        | Orientation::Rotate270FlipH => h,
        _ => w,
    };
    // Never upscale.
    if shown_width <= narrowest {
        return Decoded::Original;
    }
    let icc = rgb_icc(decoder.icc_profile().ok().flatten());
    let Ok(mut img) = DynamicImage::from_decoder(decoder) else {
        return Decoded::Original;
    };
    // The browser turns the original by its EXIF orientation; the copy
    // has no EXIF, so it is turned here.
    img.apply_orientation(orientation);
    Decoded::Image {
        img,
        icc,
        scaled: false,
    }
}

/// An ICC profile kept for colour-managed (wide-gamut) photos, when it
/// describes RGB.
fn rgb_icc(icc: Option<Vec<u8>>) -> Option<Vec<u8>> {
    icc.filter(|p| p.get(16..20) == Some(b"RGB "))
}

/// A decoded picture, its EXIF orientation and its RGB ICC profile.
type Scaled = (DynamicImage, Orientation, Option<Vec<u8>>);

/// The scale (1/`n`) a `w`×`h` JPEG is decoded at for a copy `width` wide:
/// the smallest of 1/8, 1/4, 1/2 and 1 that is still at least twice `width`
/// on its shorter side (so any orientation is), for the filter's last step;
/// when that one has more than [`MAX_PIXELS`] (a lightbox copy of a very
/// large original), the largest that doesn't. `None`: none does.
fn jpeg_scale(w: u32, h: u32, width: u32) -> Option<u32> {
    let short = w.min(h);
    let fits = |n: u32| u64::from(w.div_ceil(n)) * u64::from(h.div_ceil(n)) <= MAX_PIXELS;
    let sharp = [8, 4, 2, 1]
        .into_iter()
        .find(|&n| short.div_ceil(n) >= width.saturating_mul(2))
        .unwrap_or(1);
    [1, 2, 4, 8]
        .into_iter()
        .filter(|&n| n >= sharp)
        .find(|&n| fits(n))
}

/// A JPEG too large to decode whole, decoded at a smaller scale
/// ([`jpeg_scale`]).
fn jpeg_scaled(data: &[u8], width: u32) -> Option<Scaled> {
    let mut decoder = jpeg_decoder::Decoder::new(Cursor::new(data));
    decoder.set_max_decoding_buffer_size(usize::try_from(MAX_ALLOC).ok()?);
    decoder.read_info().ok()?;
    let info = decoder.info()?;
    let (w, h) = (u32::from(info.width), u32::from(info.height));
    let n = jpeg_scale(w, h, width)?;
    // The decoder picks the smallest scale at least this large: 1/n.
    let side = |s: u32| u16::try_from(s.div_ceil(n).max(1)).unwrap_or(u16::MAX);
    let (sw, sh) = decoder.scale(side(w), side(h)).ok()?;
    if u64::from(sw) * u64::from(sh) > MAX_PIXELS {
        return None;
    }
    let coefficients = u64::from(w) * u64::from(h) * info.pixel_format.pixel_bytes() as u64 * 2;
    let progressive = info.coding_process == jpeg_decoder::CodingProcess::DctProgressive;
    if progressive && coefficients > MAX_PROGRESSIVE_ALLOC {
        return None;
    }
    let _one_at_a_time = (progressive && coefficients > MAX_ALLOC)
        .then(|| PROGRESSIVE.lock().unwrap_or_else(PoisonError::into_inner));
    let pixels = decoder.decode().ok()?;
    let (sw, sh) = (u32::from(sw), u32::from(sh));
    let img = match decoder.info()?.pixel_format {
        jpeg_decoder::PixelFormat::RGB24 => {
            DynamicImage::ImageRgb8(image::RgbImage::from_raw(sw, sh, pixels)?)
        }
        jpeg_decoder::PixelFormat::L8 => {
            DynamicImage::ImageLuma8(image::GrayImage::from_raw(sw, sh, pixels)?)
        }
        // CMYK and 16-bit grey: rare in photos this large.
        _ => return None,
    };
    let orientation = decoder
        .exif_data()
        .and_then(Orientation::from_exif_chunk)
        .unwrap_or(Orientation::NoTransforms);
    Some((img, orientation, rgb_icc(decoder.icc_profile())))
}

/// Whether the buffers a scaled PNG decode holds (a row of `u32` sums and the
/// copy itself) stay within [`MAX_ALLOC`]: a very wide, short picture passes
/// the pixel limit but would need far more for its row sums.
fn scaled_png_fits(ow: u32, oh: u32, channels: usize) -> bool {
    let row = u64::from(ow) * channels as u64;
    row * 4 + row * u64::from(oh) <= MAX_ALLOC
}

/// A PNG read a row at a time, each block of `f`×`f` pixels averaged into
/// one, where `f` keeps the shorter side at least twice `width` (or, for a
/// lightbox copy of a very large original, the copy within [`MAX_PIXELS`]).
/// Only the smaller copy is held in memory. Interlaced PNGs aren't (their
/// rows come in passes).
fn png_scaled(data: &[u8], width: u32) -> Option<Scaled> {
    let mut decoder = png::Decoder::new(Cursor::new(data));
    decoder.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = decoder.read_info().ok()?;
    if reader.info().interlaced {
        return None;
    }
    let (w, h) = (reader.info().width, reader.info().height);
    let icc = rgb_icc(reader.info().icc_profile.as_ref().map(|p| p.to_vec()));
    let channels: usize = match reader.output_color_type().0 {
        png::ColorType::Grayscale => 1,
        png::ColorType::GrayscaleAlpha => 2,
        png::ColorType::Rgb => 3,
        png::ColorType::Rgba => 4,
        png::ColorType::Indexed => return None,
    };
    let mut f = (w.min(h) / width.saturating_mul(2).max(1)).max(1);
    while f < w.min(h) && u64::from(w / f) * u64::from(h / f) > MAX_PIXELS {
        f += 1;
    }
    let (ow, oh) = (w / f, h / f);
    if u64::from(ow) * u64::from(oh) > MAX_PIXELS || !scaled_png_fits(ow, oh, channels) {
        return None;
    }
    let (fu, row_len) = (
        usize::try_from(f).ok()?,
        usize::try_from(ow).ok()? * channels,
    );
    let block = u32::try_from(fu * fu).ok()?;
    let mut sums = vec![0u32; row_len];
    let mut out = Vec::with_capacity(row_len * usize::try_from(oh).ok()?);
    for y in 0..oh * f {
        let row = reader.next_row().ok()??;
        let data = row.data();
        for (x, sum) in sums.iter_mut().enumerate() {
            let (px, c) = (x / channels, x % channels);
            // This channel of the block's `f` pixels in the row.
            let start = px * fu * channels + c;
            *sum += data
                .get(start..start + (fu - 1) * channels + 1)?
                .iter()
                .step_by(channels)
                .map(|&v| u32::from(v))
                .sum::<u32>();
        }
        if (y + 1) % f == 0 {
            out.extend(
                sums.iter()
                    .map(|&v| u8::try_from(v / block).unwrap_or(u8::MAX)),
            );
            sums.fill(0);
        }
    }
    let img = match channels {
        1 => DynamicImage::ImageLuma8(image::GrayImage::from_raw(ow, oh, out)?),
        2 => DynamicImage::ImageLumaA8(image::GrayAlphaImage::from_raw(ow, oh, out)?),
        3 => DynamicImage::ImageRgb8(image::RgbImage::from_raw(ow, oh, out)?),
        _ => DynamicImage::ImageRgba8(image::RgbaImage::from_raw(ow, oh, out)?),
    };
    Some((img, Orientation::NoTransforms, icc))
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
    /// Too large to make a thumbnail of, and to pass on.
    TooLarge,
    /// The account's budget of fetches ([`crate::limits::IMAGE_FETCHES`])
    /// is spent: try again after this long.
    Limited(Duration),
    /// The account is downloading as many large originals as it may
    /// ([`crate::limits::BIG_IMAGES_PER_ACCOUNT`]): try again shortly.
    Busy,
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

    /// Lists `flight` as the work under `key` unless other work is under
    /// way there, so requests for `key` join it. The caller keeps it alive.
    fn adopt(&self, key: String, flight: &Shared<Work>) {
        let mut map = self.lock();
        if map.get(&key).and_then(WeakShared::upgrade).is_none()
            && let Some(weak) = flight.downgrade()
        {
            map.insert(key, weak);
        }
    }

    /// The work under way under `key`, if any, to join ([`Self::wait`]).
    fn under_way(&self, key: &str) -> Option<Shared<Work>> {
        self.lock().get(key).and_then(WeakShared::upgrade)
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
        self.wait(key, flight).await
    }

    /// The result of `flight`, the work under `key`.
    async fn wait(&self, key: String, flight: Shared<Work>) -> Loaded {
        let mut waiter = Waiter {
            flights: self,
            key,
            flight: Some(flight),
        };
        waiter.flight.as_mut().expect("set above").await
    }
}

/// Which download of the original a copy is made from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Source {
    /// The kept original, or a download of up to [`MAX_IMAGE_BYTES`].
    Usual,
    /// A download of up to [`MAX_THUMB_SOURCE_BYTES`], for an original
    /// found to be larger: a few at a time.
    Large,
}

impl Source {
    /// The key of the work making the copy under `key` from this source.
    fn copy_key(self, key: &str) -> String {
        match self {
            Self::Usual => key.to_owned(),
            Self::Large => format!("large\n{key}"),
        }
    }

    /// The key of the work downloading `url`'s original this way.
    fn original_key(self, url: &str) -> String {
        match self {
            Self::Usual => format!("original\n{url}"),
            Self::Large => format!("large original\n{url}"),
        }
    }
}

/// An original listed in [`ImageLoader::big_downloads`] while it downloads.
struct BigDownload {
    set: Arc<Mutex<std::collections::HashSet<String>>>,
    url: String,
}

impl BigDownload {
    fn start(set: &Arc<Mutex<std::collections::HashSet<String>>>, url: &str) -> Self {
        set.lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(url.to_owned());
        Self {
            set: set.clone(),
            url: url.to_owned(),
        }
    }
}

impl Drop for BigDownload {
    fn drop(&mut self) {
        self.set
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&self.url);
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
    /// Originals over [`MAX_IMAGE_BYTES`] in memory at once ([`BIG_AT_ONCE`]).
    big: Arc<Semaphore>,
    /// Copies still being made after their request was answered
    /// ([`DETACHED_AT_ONCE`]).
    detached: Arc<AtomicUsize>,
    /// Originals larger than [`MAX_IMAGE_BYTES`] being downloaded: their
    /// copies take long, so requests for them are answered "pending".
    big_downloads: Arc<Mutex<std::collections::HashSet<String>>>,
    /// Thumbnails being made.
    flights: Arc<Flights>,
    /// Per-account limits, shared by every clone.
    limits: Arc<ImageLimits>,
    /// The account the loads are for ([`Self::for_account`]); none for the
    /// server's own work (warming).
    account: Option<i64>,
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
            big: Arc::new(Semaphore::new(BIG_AT_ONCE)),
            detached: Arc::default(),
            big_downloads: Arc::default(),
            flights: Arc::default(),
            limits: Arc::default(),
            account: None,
        }
    }

    /// This loader for `account`'s requests: held to its limits.
    #[must_use]
    pub fn for_account(&self, account: i64) -> Self {
        Self {
            account: Some(account),
            ..self.clone()
        }
    }

    /// Counts a fetch from an image's host against the account's budget.
    fn charge(&self) -> Result<(), LoadError> {
        match self.account {
            Some(id) => self.limits.take_fetch(id).map_err(LoadError::Limited),
            None => Ok(()),
        }
    }

    /// A large original download for the account, unless it has as many
    /// under way as it may ([`LoadError::Busy`]).
    fn begin_big(&self) -> Result<Option<Slot>, LoadError> {
        match self.account {
            Some(id) => self.limits.begin_big(id).map(Some).ok_or(LoadError::Busy),
            None => Ok(None),
        }
    }

    /// This loader for work shared by requests: it belongs to no account,
    /// so no account's limits refuse it (each request has paid for its
    /// share before: [`Self::copy`]).
    fn for_work(&self) -> Self {
        Self {
            account: None,
            ..self.clone()
        }
    }

    /// Refuses an address the guard refuses now, before anything is served
    /// from the cache: a picture kept while the guard allowed its host (a
    /// LAN host on a one-account server) isn't served once it doesn't.
    /// Fetches check the guard themselves.
    async fn check_guard(&self, url: &str) -> Result<(), LoadError> {
        let refused = |e: String| LoadError::Fetch(FetchError::Request(e));
        let parsed = url::Url::parse(url).map_err(|e| refused(e.to_string()))?;
        self.fetcher.check_kept(&parsed).await.map_err(refused)
    }

    /// The image as its host serves it: its content type and bytes.
    pub async fn original(&self, url: &str) -> Result<(String, Bytes), LoadError> {
        self.check_guard(url).await?;
        if let Some(hit) = self.cache.get(url).await {
            return Ok(hit);
        }
        self.charge()?;
        let (content_type, body) = {
            let _original = self.originals.acquire().await;
            self.fetch(url, MAX_IMAGE_BYTES, FETCH_TIMEOUT).await?
        };
        self.cache.put(url, &content_type, &body).await;
        Ok((content_type, body))
    }

    /// The original for the lightbox's Download button: as
    /// [`Self::original`], and up to [`MAX_DOWNLOAD_BYTES`] for larger ones
    /// (a few at a time, not cached).
    pub async fn download(&self, url: &str) -> Result<(String, Bytes), LoadError> {
        match self.original(url).await {
            Err(LoadError::Fetch(FetchError::TooLarge { .. })) => {
                let _mine = self.begin_big().inspect_err(|_| {
                    // Finding out it is large is free then, so asking
                    // again while the others download costs nothing.
                    if let Some(id) = self.account {
                        self.limits.give_back_fetch(id);
                    }
                })?;
                let _big = self.big.acquire().await;
                self.fetch(url, MAX_DOWNLOAD_BYTES, BIG_FETCH_TIMEOUT).await
            }
            other => other,
        }
    }

    /// The image at most `width` pixels wide (snapped to [`WIDTHS`]), or
    /// the original when it isn't resized.
    /// Identical requests at once share one load; each pays its own way
    /// into it ([`Self::copy`]).
    pub async fn thumbnail(&self, url: &str, width: u32) -> Result<(String, Bytes), LoadError> {
        // Before joining a copy under way too: it may be one from the cache.
        self.check_guard(url).await?;
        let width = snap_width(width);
        let key = variant_key(url, width);
        // A large original already downloading: no need to find out again.
        let large = Source::Large;
        let first = if self.flights.under_way(&large.copy_key(&key)).is_some()
            || self.flights.under_way(&large.original_key(url)).is_some()
        {
            large
        } else {
            Source::Usual
        };
        let (made, paid) = self.copy(url, width, &key, first, None).await;
        match made {
            Err(LoadError::Fetch(FetchError::TooLarge { .. })) if first == Source::Usual => {
                self.copy(url, width, &key, large, paid).await.0
            }
            made => made,
        }
    }

    /// The copy under `key`, made from `source`: joins the work making it,
    /// or starts it. That work is shared and belongs to no account, so it
    /// never answers one account's refusal to another; what it costs is
    /// settled here first, for this request's account:
    /// - Joining work under way (another request's, or a copy being made
    ///   together with one) is free, whatever is left of the budget: it
    ///   fetches nothing more from the host.
    /// - Starting it counts a fetch first ([`FetchCharge`]), given back if
    ///   the work needs nothing from the host after all (the copy was kept
    ///   meanwhile, it joined an original already downloading). An account
    ///   whose budget is spent may start only work that needs nothing from
    ///   the host ([`Self::costs_nothing`]): otherwise [`LoadError::Limited`].
    /// - Starting a large download also takes one of the account's slots
    ///   ([`LoadError::Busy`] when all are in use; the fetch that found the
    ///   original large is given back then), and counts no second fetch
    ///   for a request that paid for finding out (`paid`).
    ///
    /// Returns what this request paid for, if anything.
    async fn copy(
        &self,
        url: &str,
        width: u32,
        key: &str,
        source: Source,
        paid: Option<Arc<FetchCharge>>,
    ) -> (Loaded, Option<Arc<FetchCharge>>) {
        let copy_key = source.copy_key(key);
        if let Some(flight) = self.flights.under_way(&copy_key) {
            return (self.flights.wait(copy_key, flight).await, paid);
        }
        let charge = match self.charge_to_start(url, width, source, paid).await {
            Ok(charge) => charge,
            Err(e) => return (Err(e), None),
        };
        let downloading = || {
            self.flights
                .under_way(&Source::Large.original_key(url))
                .is_some()
        };
        let slot = match source {
            Source::Large if !downloading() => match self.begin_big() {
                Ok(slot) => slot,
                Err(e) => {
                    charge.refund();
                    return (Err(e), None);
                }
            },
            _ => None,
        };
        let work = self.for_work();
        let spent = charge.clone();
        let url = url.to_owned();
        let work_key = key.to_owned();
        // Should another request have started the same work meanwhile,
        // this one joins it: the charge is given back, the slot let go.
        let made = self
            .flights
            .run(copy_key, move || {
                async move {
                    let _slot = slot;
                    work.make_thumbnail(&url, width, &work_key, source, &spent)
                        .await
                }
                .boxed()
            })
            .await;
        (made, Some(charge))
    }

    /// What starting the work making a copy costs this request
    /// ([`Self::copy`]).
    async fn charge_to_start(
        &self,
        url: &str,
        width: u32,
        source: Source,
        paid: Option<Arc<FetchCharge>>,
    ) -> Result<Arc<FetchCharge>, LoadError> {
        // Finding out the original is large and downloading it is one
        // picture.
        if let Some(paid) = paid.filter(|p| source == Source::Large && p.is_spent()) {
            return Ok(paid);
        }
        let Some(id) = self.account else {
            return Ok(Arc::new(FetchCharge::free()));
        };
        match self.limits.charge_fetch(id) {
            Ok(charge) => Ok(Arc::new(charge)),
            Err(_) if self.costs_nothing(url, width, source).await => {
                Ok(Arc::new(FetchCharge::free()))
            }
            Err(wait) => Err(LoadError::Limited(wait)),
        }
    }

    /// Whether the copy `width` wide can be made from `source` without
    /// anything from the host: the original is downloading already, or
    /// that copy, a wider one or (usually) the original is kept. Asked only
    /// for an account whose budget is spent (it reads the cache). Should
    /// what was kept go in between, the work fetches it uncounted: rare,
    /// and never more than once per kept picture.
    async fn costs_nothing(&self, url: &str, width: u32, source: Source) -> bool {
        if self.flights.under_way(&source.original_key(url)).is_some() {
            return true;
        }
        for w in WIDTHS.iter().copied().filter(|&w| w >= width) {
            if self.cache.get(&variant_key(url, w)).await.is_some() {
                return true;
            }
        }
        source == Source::Usual && self.cache.get(url).await.is_some()
    }

    /// [`Self::thumbnail`], except that one whose original is a large
    /// download still under way after `wait` is [`Ready::Pending`] and goes
    /// on being made. Others are waited for, as are all once
    /// [`DETACHED_AT_ONCE`] are going on that way (never abandoned: that
    /// would waste the download). Pictures that are merely slow keep their
    /// connection, so the browser's queue still serves the pictures on
    /// screen first.
    pub async fn thumbnail_within(&self, url: &str, width: u32, wait: Duration) -> Ready {
        let me = self.clone();
        let source = url.to_owned();
        let mut job = tokio::spawn(async move { me.thumbnail(&source, width).await });
        let big = || {
            self.big_downloads
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .contains(url)
        };
        // After `wait`, checked again every so often: whether the original
        // is a large download shows only once its answer starts.
        let started = tokio::time::Instant::now();
        let mut step = wait;
        loop {
            match tokio::time::timeout(step, &mut job).await {
                // The account's other large originals are still downloading:
                // answered as one being made, as late as one would be, so
                // clients ask again at the usual pace.
                Ok(Ok(Err(LoadError::Busy))) => {
                    tokio::time::sleep_until(started + wait).await;
                    return Ready::Pending;
                }
                // The work panicked: asking again starts it over.
                Ok(joined) => return joined.map_or(Ready::Pending, Ready::Done),
                Err(_) if started.elapsed() < wait || !big() => step = Duration::from_millis(100),
                Err(_) => break,
            }
        }
        if self.detached.fetch_add(1, Ordering::Relaxed) >= DETACHED_AT_ONCE {
            self.detached.fetch_sub(1, Ordering::Relaxed);
            return job.await.map_or(Ready::Pending, Ready::Done);
        }
        let detached = self.detached.clone();
        tokio::spawn(async move {
            let _ = job.await;
            detached.fetch_sub(1, Ordering::Relaxed);
        });
        Ready::Pending
    }

    /// The thumbnail under `key`, from the cache or made now. It is
    /// answered as soon as it is made; the grid's other widths
    /// ([`MADE_TOGETHER`]: the low-resolution copy tiles show first, and the
    /// sharp ones they switch to) are made from the same decode afterwards
    /// and kept too. Requests for those meanwhile wait for them rather than
    /// fetch the original again.
    /// What a download from the host costs is `charge`'s: spent if this
    /// work downloads the original (not if it joins a download under way).
    async fn make_thumbnail(
        &self,
        url: &str,
        width: u32,
        key: &str,
        source: Source,
        charge: &Arc<FetchCharge>,
    ) -> Loaded {
        if let Some(hit) = self.cache.get(key).await {
            return Ok(hit);
        }
        // A wider copy already kept is a good enough source, and far
        // smaller than the original (after an upgrade, the new widths come
        // from the old copies).
        if let Some(made) = self.copy_of_wider_copy(url, width, key).await {
            return Ok(made);
        }
        // Held until the copy is made: originals waiting for a resize take
        // memory too.
        let _original = self.originals.acquire().await;
        // One download of the original for every width asked for at once
        // (a tile's copy and the refresher's warming, say).
        let me = self.clone();
        let source_url = url.to_owned();
        let charge = charge.clone();
        let original = self
            .flights
            .run(source.original_key(url), move || {
                async move { me.original_for_copies(&source_url, source, &charge).await }.boxed()
            })
            .await?;
        let others: Vec<u32> = MADE_TOGETHER
            .iter()
            .copied()
            .filter(|&w| w != width && width <= MAX_GRID_WIDTH && self.cache.is_enabled())
            .collect();
        let (first, rest) = self
            .make_copies(original.1.clone(), width, others.clone())
            .await;
        let answer = match first {
            Resized::Thumb(t) => (t.content_type.to_owned(), Bytes::from(t.body)),
            Resized::Original if original.1.len() <= MAX_IMAGE_BYTES => original,
            // Clients load the original themselves then (it is too large
            // for the proxy to pass on).
            Resized::Original | Resized::TooLarge => return Err(LoadError::TooLarge),
        };
        self.cache.put(key, &answer.0, &answer.1).await;
        self.keep_others(url, others, rest);
        Ok(answer)
    }

    /// The original, for copies: from the cache when it is there (one
    /// fetched for copies isn't kept: the copies are what is asked for
    /// again), else downloaded (spending `charge`). One larger than
    /// [`MAX_IMAGE_BYTES`] is [`FetchError::TooLarge`] from
    /// [`Source::Usual`], and comes from [`Source::Large`], a few at a time.
    async fn original_for_copies(&self, url: &str, source: Source, charge: &FetchCharge) -> Loaded {
        match source {
            Source::Usual => {
                if let Some(hit) = self.cache.get(url).await {
                    return Ok(hit);
                }
                charge.spend();
                self.fetch(url, MAX_IMAGE_BYTES, FETCH_TIMEOUT).await
            }
            Source::Large => {
                charge.spend();
                let _downloading = BigDownload::start(&self.big_downloads, url);
                let _big = self.big.acquire().await;
                self.fetch(url, MAX_THUMB_SOURCE_BYTES, BIG_FETCH_TIMEOUT)
                    .await
            }
        }
    }

    /// The copy `width` wide made from the narrowest wider copy in the
    /// cache, if there is one.
    async fn copy_of_wider_copy(
        &self,
        url: &str,
        width: u32,
        key: &str,
    ) -> Option<(String, Bytes)> {
        for wider in WIDTHS.iter().copied().filter(|&w| w > width) {
            let Some((_, body)) = self.cache.get(&variant_key(url, wider)).await else {
                continue;
            };
            // Not queued behind originals, but within the resize limit like
            // any decode: the "copy" kept may be the original itself (one no
            // wider than `wider` is kept as it is), up to MAX_IMAGE_BYTES.
            let permit = self.cpu.clone().acquire_owned().await.ok()?;
            let first = tokio::task::spawn_blocking(move || {
                let _permit = permit;
                resize(&body, width)
            })
            .await
            .unwrap_or(Resized::Original);
            let Resized::Thumb(t) = first else {
                return None;
            };
            let made = (t.content_type.to_owned(), Bytes::from(t.body));
            self.cache.put(key, &made.0, &made.1).await;
            return Some(made);
        }
        None
    }

    /// Decodes `body` once: the copy `width` wide as soon as it is made,
    /// and the copies at `others` (in that order) when they are.
    async fn make_copies(
        &self,
        body: Bytes,
        width: u32,
        others: Vec<u32>,
    ) -> (Resized, Shared<BoxFuture<'static, Arc<Vec<Resized>>>>) {
        let (first_tx, first_rx) = tokio::sync::oneshot::channel();
        let job = match self.cpu.clone().acquire_owned().await {
            Ok(permit) => Some(tokio::task::spawn_blocking(move || {
                let _permit = permit;
                let mut widths = vec![width];
                widths.extend(&others);
                let mut copies = Copies::new(&body, &widths);
                let _ = first_tx.send(copies.at(width));
                others.iter().map(|&w| copies.at(w)).collect::<Vec<_>>()
            })),
            Err(_) => None,
        };
        let rest = async move {
            Arc::new(match job {
                Some(job) => job.await.unwrap_or_default(),
                None => vec![],
            })
        }
        .boxed()
        .shared();
        (first_rx.await.unwrap_or(Resized::Original), rest)
    }

    /// Keeps the copies at `widths` once `rest` has made them. Each is
    /// listed as under way first, so a request for it waits for this rather
    /// than fetching the original again; one that wasn't made is made the
    /// usual way when asked for.
    fn keep_others(
        &self,
        url: &str,
        widths: Vec<u32>,
        rest: Shared<BoxFuture<'static, Arc<Vec<Resized>>>>,
    ) {
        let mut works = Vec::new();
        for (i, w) in widths.into_iter().enumerate() {
            let key = variant_key(url, w);
            // Work no one asked for yet: nothing to pay for (the loader
            // making copies belongs to no account).
            let me = self.for_work();
            let rest = rest.clone();
            let url = url.to_owned();
            let work_key = key.clone();
            let work: Work = async move {
                match rest.await.get(i) {
                    Some(Resized::Thumb(t)) => {
                        let made = (t.content_type.to_owned(), Bytes::from(t.body.clone()));
                        me.cache.put(&work_key, &made.0, &made.1).await;
                        Ok(made)
                    }
                    _ => {
                        let free = Arc::new(FetchCharge::free());
                        me.make_thumbnail(&url, w, &work_key, Source::Usual, &free)
                            .await
                    }
                }
            }
            .boxed();
            let flight = work.shared();
            self.flights.adopt(key, &flight);
            works.push(flight);
        }
        if !works.is_empty() {
            tokio::spawn(futures::future::join_all(works));
        }
    }

    async fn fetch(
        &self,
        url: &str,
        max_bytes: usize,
        timeout: Duration,
    ) -> Result<(String, Bytes), LoadError> {
        // Refused on its declared type before its body is read.
        let img = self
            .fetcher
            .get_of_type(url, max_bytes, Some(timeout), allowed_image_type)
            .await
            .map_err(|e| match e {
                FetchError::UnwantedType { .. } => LoadError::NotAnImage,
                e => LoadError::Fetch(e),
            })?;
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
        // The lightbox's screen-sized copies.
        assert_eq!(snap_width(1281), 1920);
        assert_eq!(snap_width(2800), 3840);
        assert_eq!(snap_width(5000), 3840);
        assert_eq!(snap_width(u32::MAX), 3840);
        for w in VIEW_WIDTHS {
            assert_eq!(snap_width(w), w);
        }
        assert!(WIDTHS.contains(&MAX_GRID_WIDTH));
        assert!(MADE_TOGETHER.iter().all(|&w| w <= MAX_GRID_WIDTH));
    }

    #[test]
    fn large_jpegs_decode_at_a_scale_that_fits() {
        // Grid widths: the smallest scale still twice as wide, as before.
        assert_eq!(jpeg_scale(8_000, 6_000, 480), Some(4));
        assert_eq!(jpeg_scale(8_192, 5_464, 1_280), Some(2));
        // A lightbox copy of a 45-megapixel photo: full scale would be over
        // the pixel limit, so the largest scale within it.
        assert_eq!(jpeg_scale(8_192, 5_464, 2_560), Some(2));
        assert_eq!(jpeg_scale(8_192, 5_464, 3_840), Some(2));
        assert_eq!(jpeg_scale(20_000, 10_000, 3_840), Some(4));
        // Nothing fits.
        assert_eq!(jpeg_scale(65_535, 65_535, 3_840), None);
    }

    #[test]
    fn large_pictures_get_a_screen_sized_copy() {
        // Over the pixel limit, so scaled while decoding: still a copy as
        // wide as the lightbox asks (before, the 2x scale overflowed it).
        let t = resize(&grey(9_000, 5_000), 3_840).thumb().expect("scaled");
        assert_eq!(image::load_from_memory(&t.body).unwrap().width(), 3_840);
        let t = resize(&photo(8_200, 5_000), 2_560).thumb().expect("scaled");
        let img = image::load_from_memory(&t.body).unwrap();
        assert_eq!(img.width(), 2_560);
        assert_eq!(t.content_type, "image/jpeg");
        // A picture narrower than the copy asked for comes as it is.
        assert!(matches!(
            resize(&photo(1_600, 1_200), 1_920),
            Resized::Original
        ));
        // Unless it is a heavy one (a PNG photo): then a JPEG at its own
        // width, when that is much lighter.
        let noisy = DynamicImage::ImageRgb8(RgbImage::from_fn(1_200, 1_400, |x, y| {
            let n = (x.wrapping_mul(7919) ^ y.wrapping_mul(104_729)) % 251;
            Rgb([u8::try_from(n).unwrap(), u8::try_from(x % 256).unwrap(), 90])
        }));
        let heavy = png(&noisy);
        assert!(heavy.len() > REENCODE_OVER, "{}", heavy.len());
        let t = resize(&heavy, 1_920).thumb().expect("encoded again");
        assert_eq!(t.content_type, "image/jpeg");
        assert!(t.body.len() < heavy.len() / 2);
        assert_eq!(
            image::load_from_memory(&t.body).unwrap().dimensions(),
            (1_200, 1_400)
        );
        // Grid widths never do that.
        assert!(matches!(resize(&heavy, 1_280), Resized::Original));
        // Nor light originals.
        let small = png(&DynamicImage::ImageRgb8(RgbImage::new(900, 600)));
        assert!(matches!(resize(&small, 1_920), Resized::Original));
    }

    #[test]
    fn photos_shrink_to_jpeg() {
        let original = photo(1600, 1200);
        let t = resize(&original, 320).thumb().expect("resized");
        assert_eq!(t.content_type, "image/jpeg");
        assert!(t.body.len() < original.len() / 4, "{}", t.body.len());
        let img = image::load_from_memory(&t.body).unwrap();
        assert_eq!(img.dimensions(), (320, 240));
    }

    #[test]
    fn small_ones_and_others_pass_through() {
        // Never upscaled.
        assert!(matches!(resize(&photo(300, 200), 320), Resized::Original));
        assert!(matches!(resize(&photo(320, 200), 320), Resized::Original));
        // Not a picture, or a format that isn't decoded.
        assert!(matches!(
            resize(b"\x89PNG\r\n\x1a\nfake", 320),
            Resized::Original
        ));
        assert!(matches!(
            resize(b"GIF89a\x01\x00\x01\x00", 320),
            Resized::Original
        ));
        assert!(matches!(
            resize(b"<svg xmlns=\"http://www.w3.org/2000/svg\"/>", 320),
            Resized::Original
        ));
        assert!(matches!(resize(b"", 320), Resized::Original));
    }

    #[test]
    fn transparency_is_kept_as_webp() {
        let img = DynamicImage::ImageRgba8(RgbaImage::from_fn(800, 400, |x, _| {
            Rgba([200, 30, 30, if x < 400 { 0 } else { 255 }])
        }));
        let t = resize(&png(&img), 160).thumb().expect("resized");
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
            resize(&png(&opaque), 160).thumb().unwrap().content_type,
            "image/jpeg"
        );
    }

    fn grey(w: u32, h: u32) -> Vec<u8> {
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
    }

    /// A PNG that claims to be `w`×`h` (its header only, then a stub).
    fn png_claiming(w: u32, h: u32) -> Vec<u8> {
        fn crc32(bytes: &[u8]) -> u32 {
            let mut c = 0xffff_ffff_u32;
            for &b in bytes {
                c ^= u32::from(b);
                for _ in 0..8 {
                    c = if c & 1 == 1 {
                        0xedb8_8320 ^ (c >> 1)
                    } else {
                        c >> 1
                    };
                }
            }
            !c
        }
        let chunk = |kind: &[u8], data: &[u8]| {
            let mut out = u32::try_from(data.len()).unwrap().to_be_bytes().to_vec();
            let body = [kind, data].concat();
            out.extend(&body);
            out.extend(crc32(&body).to_be_bytes());
            out
        };
        let mut ihdr = w.to_be_bytes().to_vec();
        ihdr.extend(h.to_be_bytes());
        ihdr.extend([8, 0, 0, 0, 0]);
        [
            b"\x89PNG\r\n\x1a\n".to_vec(),
            chunk(b"IHDR", &ihdr),
            chunk(b"IDAT", &[0x78, 0x01, 0x01, 0x00, 0x00, 0xff, 0xff]),
            chunk(b"IEND", &[]),
        ]
        .concat()
    }

    #[test]
    fn pictures_too_large_to_decode_whole_are_scaled_while_decoding() {
        // Wider than the side limit, or more pixels than the pixel limit
        // (a few hundred kilobytes that would decode to 168 MB as RGBA):
        // read a row at a time into a smaller copy.
        for (w, h) in [(20_000, 2), (7_000, 6_000)] {
            let t = resize(&grey(w, h), 320).thumb().expect("scaled");
            let img = image::load_from_memory(&t.body).unwrap();
            assert_eq!(img.width(), 320, "{w}x{h}");
        }
        // Colour, and blocks that fit the width exactly (the last block of
        // each row ends at the row's end).
        let rgb = DynamicImage::ImageRgb8(RgbImage::from_fn(16_400, 4, |x, _| {
            Rgb([u8::try_from(x % 256).unwrap(), 9, 200])
        }));
        let t = resize(&png(&rgb), 320).thumb().expect("scaled");
        assert_eq!(image::load_from_memory(&t.body).unwrap().width(), 320);
        // Just under both: decoded whole, as before.
        assert!(resize(&grey(6_000, 4_000), 320).thumb().is_some());
        // A JPEG over the pixel limit: decoded at 1/8 scale. Its shape is kept.
        let big = photo(8_000, 6_000);
        let t = resize(&big, 480).thumb().expect("scaled");
        let img = image::load_from_memory(&t.body).unwrap();
        assert_eq!(img.dimensions(), (480, 360));
        assert_eq!(t.content_type, "image/jpeg");
    }

    #[test]
    fn wide_short_pngs_stay_within_the_memory_cap() {
        // 10 million by 4 RGBA passes the pixel limit, but its row sums and
        // copy would take about 320 MB.
        assert!(!scaled_png_fits(10_000_000, 4, 4));
        assert!(scaled_png_fits(8_000, 6_000, 4));
    }

    #[test]
    fn decompression_bombs_are_not_decoded() {
        // Beyond what is scaled while decoding: no copy, and not the original.
        assert!(matches!(
            resize(&png_claiming(20_000, 20_000), 320),
            Resized::TooLarge
        ));
        assert!(matches!(
            resize(&png_claiming(100_000, 3_000), 320),
            Resized::TooLarge
        ));
    }

    #[test]
    fn one_decode_makes_every_width() {
        let made = resize_many(&photo(1600, 1200), &[480, 160, 320, 2000]);
        let widths: Vec<_> = made
            .into_iter()
            .map(|r| match r {
                Resized::Thumb(t) => Some(image::load_from_memory(&t.body).unwrap().width()),
                _ => None,
            })
            .collect();
        // Never upscaled: the original for a width it doesn't reach.
        assert_eq!(widths, [Some(480), Some(160), Some(320), None]);
        // Scaled while decoding: every width from the one smaller decode.
        let made = resize_many(&photo(8_000, 6_000), &[160, 640]);
        assert!(made.iter().all(|r| matches!(r, Resized::Thumb(_))));
    }

    /// Originals over the proxy's limit still get a thumbnail; ones that
    /// can't be made smaller are refused (never passed on whole).
    #[tokio::test]
    async fn large_originals_get_a_thumbnail() {
        use lumen_core::{FetchSettings, Guard, PrivateNetworks};
        use wiremock::{Mock, MockServer, ResponseTemplate, matchers::path};

        let origin = MockServer::start().await;
        // Over MAX_IMAGE_BYTES (decoders ignore what follows the picture).
        let padding = vec![0u8; MAX_IMAGE_BYTES + 1024];
        let big_jpeg = [photo(1600, 1200), padding.clone()].concat();
        let big_gif = [b"GIF89a\x01\x00\x01\x00".to_vec(), padding].concat();
        for (name, kind, body) in [
            ("big.jpg", "image/jpeg", big_jpeg),
            ("big.gif", "image/gif", big_gif),
        ] {
            Mock::given(path(format!("/{name}")))
                .respond_with(
                    ResponseTemplate::new(200)
                        .insert_header("content-type", kind)
                        .set_body_bytes(body),
                )
                .mount(&origin)
                .await;
        }
        let guard = Guard::new(PrivateNetworks::Block, ["127.0.0.1"]);
        let fetcher = Fetcher::new(&FetchSettings::default(), guard).unwrap();
        let loader = ImageLoader::new(ImageCache::new(None), fetcher);

        let (kind, body) = loader
            .thumbnail(&format!("{}/big.jpg", origin.uri()), 320)
            .await
            .unwrap();
        assert_eq!(kind, "image/jpeg");
        assert_eq!(
            image::load_from_memory(&body).unwrap().dimensions(),
            (320, 240)
        );

        assert!(matches!(
            loader
                .thumbnail(&format!("{}/big.gif", origin.uri()), 320)
                .await,
            Err(LoadError::TooLarge)
        ));

        // The full-size proxy keeps its limit.
        assert!(matches!(
            loader.original(&format!("{}/big.jpg", origin.uri())).await,
            Err(LoadError::Fetch(FetchError::TooLarge { .. }))
        ));
    }

    /// Something other than an image is refused on its declared type,
    /// before its body is read: a large one isn't fetched again for a
    /// thumbnail (up to 256 MB) only to be refused then.
    #[tokio::test]
    async fn large_non_images_are_refused_before_their_body() {
        use lumen_core::{FetchSettings, Guard, PrivateNetworks};
        use wiremock::{Mock, MockServer, ResponseTemplate, matchers::path};

        let origin = MockServer::start().await;
        Mock::given(path("/page"))
            .respond_with(
                ResponseTemplate::new(200)
                    .insert_header("content-type", "text/html")
                    .set_body_bytes(vec![b' '; MAX_IMAGE_BYTES + 1024]),
            )
            .expect(1)
            .mount(&origin)
            .await;
        let guard = Guard::new(PrivateNetworks::Block, ["127.0.0.1"]);
        let fetcher = Fetcher::new(&FetchSettings::default(), guard).unwrap();
        let loader = ImageLoader::new(ImageCache::new(None), fetcher);
        assert!(matches!(
            loader
                .thumbnail(&format!("{}/page", origin.uri()), 320)
                .await,
            Err(LoadError::NotAnImage)
        ));
        // `expect(1)`: not fetched again as a large original.
        origin.verify().await;
    }

    /// Pictures kept while the guard allowed their address (a LAN host on a
    /// one-account server) aren't served from the cache once it doesn't (a
    /// second account), by IP address or by name.
    #[tokio::test]
    async fn kept_pictures_follow_the_guard_as_it_is_now() {
        use lumen_core::{FetchSettings, Guard, PrivateNetworks};
        use wiremock::{Mock, MockServer, ResponseTemplate, matchers::path};

        let origin = MockServer::start().await;
        Mock::given(path("/p.jpg"))
            .respond_with(
                ResponseTemplate::new(200)
                    .insert_header("content-type", "image/jpeg")
                    .set_body_bytes(photo(1600, 1200)),
            )
            .mount(&origin)
            .await;
        let dir = std::env::temp_dir().join(format!("lumen-thumb-guard-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let cache = ImageCache::new(Some(dir.clone()));
        cache.set_max_bytes(64 * 1024 * 1024);
        let guard = Guard::new(PrivateNetworks::Auto, [""; 0]);
        guard.set_multi_user(false);
        let fetcher = Fetcher::new(&FetchSettings::default(), guard.clone()).unwrap();
        let loader = ImageLoader::new(cache.clone(), fetcher);
        let port = origin.address().port();
        let urls = [
            format!("http://127.0.0.1:{port}/p.jpg"),
            format!("http://localhost:{port}/p.jpg"),
        ];
        for url in &urls {
            loader.original(url).await.unwrap();
            loader.thumbnail(url, 320).await.unwrap();
            assert!(cache.get(url).await.is_some());
            assert!(cache.get(&variant_key(url, 320)).await.is_some());
        }
        guard.set_multi_user(true);
        for url in &urls {
            for loaded in [
                loader.original(url).await,
                loader.download(url).await,
                loader.thumbnail(url, 320).await,
                // From the kept 320 copy, before.
                loader.thumbnail(url, LOW_WIDTH).await,
            ] {
                assert!(
                    matches!(loaded, Err(LoadError::Fetch(FetchError::Request(_)))),
                    "{url}: {:?}",
                    loaded.map(|(kind, body)| (kind, body.len()))
                );
            }
        }
        // Allowed again: served from the cache as before.
        guard.set_multi_user(false);
        drop(origin);
        for url in &urls {
            loader.thumbnail(url, 320).await.unwrap();
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The low-resolution copy a tile asks for first brings the sharp
    /// widths with it: asking for one next is a cache hit, not a fetch.
    #[tokio::test]
    async fn the_low_resolution_copy_brings_the_sharp_ones() {
        use lumen_core::{FetchSettings, Guard, PrivateNetworks};
        use wiremock::{Mock, MockServer, ResponseTemplate, matchers::path};

        let origin = MockServer::start().await;
        Mock::given(path("/p.jpg"))
            .respond_with(
                ResponseTemplate::new(200)
                    .insert_header("content-type", "image/jpeg")
                    .set_body_bytes(photo(1600, 1200)),
            )
            .expect(1)
            .mount(&origin)
            .await;
        let dir = std::env::temp_dir().join(format!("lumen-thumb-low-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let cache = ImageCache::new(Some(dir.clone()));
        cache.set_max_bytes(64 * 1024 * 1024);
        let guard = Guard::new(PrivateNetworks::Block, ["127.0.0.1"]);
        let fetcher = Fetcher::new(&FetchSettings::default(), guard).unwrap();
        let loader = ImageLoader::new(cache, fetcher);
        let url = format!("{}/p.jpg", origin.uri());
        for width in [LOW_WIDTH, 480, 320, 640] {
            let (_, body) = loader.thumbnail(&url, width).await.unwrap();
            assert_eq!(image::load_from_memory(&body).unwrap().width(), width);
        }
        // `expect(1)`: one fetch of the original for all four.
        drop(origin);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A lightbox copy is made alone (the grid made its own widths), and a
    /// download passes on originals over the proxy's usual limit.
    #[tokio::test]
    async fn screen_sized_copies_and_large_downloads() {
        use lumen_core::{FetchSettings, Guard, PrivateNetworks};
        use wiremock::{Mock, MockServer, ResponseTemplate, matchers::path};

        let origin = MockServer::start().await;
        let padded = |n: usize| [photo(2_400, 1_600), vec![0u8; n]].concat();
        for (name, body) in [
            ("p.jpg", photo(2_400, 1_600)),
            ("big.jpg", padded(MAX_IMAGE_BYTES + 1024)),
            ("huge.jpg", padded(MAX_DOWNLOAD_BYTES + 1024)),
        ] {
            Mock::given(path(format!("/{name}")))
                .respond_with(
                    ResponseTemplate::new(200)
                        .insert_header("content-type", "image/jpeg")
                        .set_body_bytes(body),
                )
                .mount(&origin)
                .await;
        }
        let dir = std::env::temp_dir().join(format!("lumen-thumb-view-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let cache = ImageCache::new(Some(dir.clone()));
        cache.set_max_bytes(256 * 1024 * 1024);
        let guard = Guard::new(PrivateNetworks::Block, ["127.0.0.1"]);
        let fetcher = Fetcher::new(&FetchSettings::default(), guard).unwrap();
        let loader = ImageLoader::new(cache.clone(), fetcher);

        let url = format!("{}/p.jpg", origin.uri());
        let (kind, body) = loader.thumbnail(&url, 1_500).await.unwrap();
        assert_eq!(kind, "image/jpeg");
        assert_eq!(
            image::load_from_memory(&body).unwrap().dimensions(),
            (1_920, 1_280)
        );
        assert!(cache.get(&variant_key(&url, 1_920)).await.is_some());
        tokio::time::sleep(Duration::from_millis(100)).await;
        for w in MADE_TOGETHER {
            assert!(cache.get(&variant_key(&url, w)).await.is_none(), "{w}");
        }

        // Downloads: the original, whole, up to their own limit.
        let big = format!("{}/big.jpg", origin.uri());
        assert!(matches!(
            loader.original(&big).await,
            Err(LoadError::Fetch(FetchError::TooLarge { .. }))
        ));
        let (kind, body) = loader.download(&big).await.unwrap();
        assert_eq!(kind, "image/jpeg");
        assert_eq!(
            body.len(),
            photo(2_400, 1_600).len() + MAX_IMAGE_BYTES + 1024
        );
        // Too large to keep.
        assert!(cache.get(&big).await.is_none());
        let huge = format!("{}/huge.jpg", origin.uri());
        assert!(matches!(
            loader.download(&huge).await,
            Err(LoadError::Fetch(FetchError::TooLarge { .. }))
        ));
        // A small one is the cached original.
        let (_, body) = loader.download(&url).await.unwrap();
        assert_eq!(body.len(), photo(2_400, 1_600).len());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A copy kept at a wider width is the source for a narrower one: no
    /// fetch of the original (after an upgrade, the new low-resolution copies
    /// come from the old ones).
    #[tokio::test]
    async fn narrower_copies_come_from_wider_ones_kept() {
        use lumen_core::{FetchSettings, Guard, PrivateNetworks};
        use wiremock::{Mock, MockServer, ResponseTemplate, matchers::path};

        let origin = MockServer::start().await;
        Mock::given(path("/p.jpg"))
            .respond_with(ResponseTemplate::new(200))
            .expect(0)
            .mount(&origin)
            .await;
        let dir = std::env::temp_dir().join(format!("lumen-thumb-wider-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let cache = ImageCache::new(Some(dir.clone()));
        cache.set_max_bytes(64 * 1024 * 1024);
        let url = format!("{}/p.jpg", origin.uri());
        let kept = resize(&photo(1600, 1200), 480).thumb().unwrap();
        cache
            .put(
                &variant_key(&url, 480),
                kept.content_type,
                &Bytes::from(kept.body),
            )
            .await;
        let guard = Guard::new(PrivateNetworks::Block, ["127.0.0.1"]);
        let fetcher = Fetcher::new(&FetchSettings::default(), guard).unwrap();
        let loader = ImageLoader::new(cache, fetcher);
        let (kind, body) = loader.thumbnail(&url, LOW_WIDTH).await.unwrap();
        assert_eq!(kind, "image/jpeg");
        assert_eq!(
            image::load_from_memory(&body).unwrap().dimensions(),
            (160, 120)
        );
        drop(origin);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A copy made from a wider one kept waits its turn for the resize
    /// limit like any other: the "wider copy" can be an untouched original
    /// of up to 12 MB (one no wider than the width it was asked at).
    #[tokio::test]
    async fn copies_of_wider_copies_wait_for_the_resize_limit() {
        use lumen_core::{FetchSettings, Guard, PrivateNetworks};

        let dir = std::env::temp_dir().join(format!("lumen-thumb-turn-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let cache = ImageCache::new(Some(dir.clone()));
        cache.set_max_bytes(64 * 1024 * 1024);
        // Nothing listens there: the copy can only come from the kept one.
        let url = "http://127.0.0.1:9/tall.jpg";
        // The original kept as the 3840 copy: it is no wider than that.
        let original = photo(200, 500);
        assert!(matches!(resize(&original, 3_840), Resized::Original));
        cache
            .put(
                &variant_key(url, 3_840),
                "image/jpeg",
                &Bytes::from(original),
            )
            .await;
        let guard = Guard::new(PrivateNetworks::Block, ["127.0.0.1"]);
        let fetcher = Fetcher::new(&FetchSettings::default(), guard).unwrap();
        let loader = ImageLoader::new(cache, fetcher);
        // Every resize slot taken.
        let busy = loader
            .cpu
            .clone()
            .acquire_many_owned(u32::try_from(loader.cpu.available_permits()).unwrap())
            .await
            .unwrap();
        let waiting =
            tokio::time::timeout(Duration::from_secs(1), loader.thumbnail(url, LOW_WIDTH)).await;
        assert!(waiting.is_err(), "resized without a slot");
        drop(busy);
        let (_, body) = loader.thumbnail(url, LOW_WIDTH).await.unwrap();
        assert_eq!(
            image::load_from_memory(&body).unwrap().dimensions(),
            (160, 400)
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A copy of a large original still downloading is answered "pending"
    /// in time and goes on being made: asked again, it is ready. A small
    /// original that is merely slow is waited for.
    #[tokio::test]
    async fn large_downloads_are_pending_then_ready() {
        use lumen_core::{FetchSettings, Guard, PrivateNetworks};
        use wiremock::{Mock, MockServer, ResponseTemplate, matchers::path};

        let origin = MockServer::start().await;
        let big = [photo(1600, 1200), vec![0u8; MAX_IMAGE_BYTES + 1024]].concat();
        for (name, body) in [("big.jpg", big), ("small.jpg", photo(1600, 1200))] {
            Mock::given(path(format!("/{name}")))
                .respond_with(
                    ResponseTemplate::new(200)
                        .insert_header("content-type", "image/jpeg")
                        .set_body_bytes(body)
                        .set_delay(Duration::from_millis(600)),
                )
                .mount(&origin)
                .await;
        }
        let guard = Guard::new(PrivateNetworks::Block, ["127.0.0.1"]);
        let fetcher = Fetcher::new(&FetchSettings::default(), guard).unwrap();
        let loader = ImageLoader::new(ImageCache::new(None), fetcher);
        let wait = Duration::from_millis(100);

        let small = format!("{}/small.jpg", origin.uri());
        assert!(matches!(
            loader.thumbnail_within(&small, 320, wait).await,
            Ready::Done(Ok(_))
        ));

        let url = format!("{}/big.jpg", origin.uri());
        let mut pending = 0;
        let mut ready = None;
        for _ in 0..100 {
            match loader.thumbnail_within(&url, 320, wait).await {
                Ready::Done(loaded) => {
                    ready = Some(loaded.unwrap());
                    break;
                }
                Ready::Pending => pending += 1,
            }
        }
        assert!(pending > 0, "answered pending while downloading");
        let (kind, body) = ready.expect("ready in time");
        assert_eq!(kind, "image/jpeg");
        assert_eq!(image::load_from_memory(&body).unwrap().width(), 320);
        // The background work is done and counted out.
        for _ in 0..100 {
            if loader.detached.load(Ordering::Relaxed) == 0 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert_eq!(loader.detached.load(Ordering::Relaxed), 0);
        assert!(loader.big_downloads.lock().unwrap().is_empty());
    }

    /// One account downloads at most two large originals at once: a third
    /// is answered "pending" without starting, while another account's
    /// goes ahead; once the first two are done, it is made.
    #[tokio::test]
    async fn an_account_downloads_few_large_originals_at_once() {
        use lumen_core::{FetchSettings, Guard, PrivateNetworks};
        use wiremock::{Mock, MockServer, ResponseTemplate, matchers::path_regex};

        use crate::limits::BIG_IMAGES_PER_ACCOUNT;

        let origin = MockServer::start().await;
        let big = [photo(800, 600), vec![0u8; MAX_IMAGE_BYTES + 1024]].concat();
        // The first two answer slowly, so they are still downloading when
        // the third is asked for.
        for (re, delay) in [(r"^/big[01]\.jpg$", 1500), (r"^/big2\.jpg$", 500)] {
            Mock::given(path_regex(re))
                .respond_with(
                    ResponseTemplate::new(200)
                        .insert_header("content-type", "image/jpeg")
                        .set_body_bytes(big.clone())
                        .set_delay(Duration::from_millis(delay)),
                )
                .mount(&origin)
                .await;
        }
        let guard = Guard::new(PrivateNetworks::Block, ["127.0.0.1"]);
        let fetcher = Fetcher::new(&FetchSettings::default(), guard).unwrap();
        let loader = ImageLoader::new(ImageCache::new(None), fetcher);
        let (mine, theirs) = (loader.for_account(1), loader.for_account(2));
        let wait = Duration::from_millis(100);
        let url = |i: usize| format!("{}/big{i}.jpg", origin.uri());
        let downloading = |u: &str| loader.big_downloads.lock().unwrap().contains(u);

        assert_eq!(BIG_IMAGES_PER_ACCOUNT, 2);
        let (zero, one) = (url(0), url(1));
        let (first, second) = tokio::join!(
            mine.thumbnail_within(&zero, 320, wait),
            mine.thumbnail_within(&one, 320, wait)
        );
        assert!(matches!((first, second), (Ready::Pending, Ready::Pending)));
        assert!(downloading(&zero) && downloading(&one));

        let third = url(2);
        let asked = tokio::time::Instant::now();
        assert!(matches!(
            mine.thumbnail_within(&third, 320, wait).await,
            Ready::Pending
        ));
        assert!(
            asked.elapsed() >= wait,
            "answered no sooner than one being made"
        );
        assert!(!downloading(&third), "not started for this account");
        // Another account's goes ahead.
        assert!(matches!(
            theirs.thumbnail_within(&third, 320, wait).await,
            Ready::Pending
        ));
        assert!(downloading(&third));

        let mut made = None;
        for _ in 0..100 {
            if let Ready::Done(loaded) = mine.thumbnail_within(&third, 320, wait).await {
                made = Some(loaded);
                break;
            }
        }
        let (_, body) = made.expect("made in time").unwrap();
        assert_eq!(image::load_from_memory(&body).unwrap().width(), 320);
    }

    /// The work a request starts is shared, but what it costs isn't: an
    /// account whose budget is spent, or whose large downloads are all in
    /// use, is refused before it starts anything, and another account
    /// asking for the same picture at that moment gets it rather than the
    /// first one's refusal.
    #[tokio::test]
    async fn one_accounts_limits_dont_refuse_another_asking_at_once() {
        use lumen_core::{FetchSettings, Guard, PrivateNetworks};
        use wiremock::{Mock, MockServer, ResponseTemplate, matchers::path};

        use crate::limits::{BIG_IMAGES_PER_ACCOUNT, IMAGE_FETCHES};

        let origin = MockServer::start().await;
        let big = [photo(800, 600), vec![0u8; MAX_IMAGE_BYTES + 1024]].concat();
        for (p, body) in [("/p.jpg", photo(800, 600)), ("/big.jpg", big)] {
            Mock::given(path(p))
                .respond_with(
                    ResponseTemplate::new(200)
                        .insert_header("content-type", "image/jpeg")
                        .set_body_bytes(body),
                )
                .mount(&origin)
                .await;
        }
        let guard = Guard::new(PrivateNetworks::Block, ["127.0.0.1"]);
        let fetcher = Fetcher::new(&FetchSettings::default(), guard).unwrap();
        let loader = ImageLoader::new(ImageCache::new(None), fetcher);
        // Account 1's budget is spent; account 3 downloads as many large
        // originals as it may.
        for _ in 0..IMAGE_FETCHES {
            loader.limits.take_fetch(1).unwrap();
        }
        let _downloading: Vec<Slot> = (0..BIG_IMAGES_PER_ACCOUNT)
            .map(|_| loader.limits.begin_big(3).unwrap())
            .collect();

        for (refused, other, name) in [(1, 2, "p.jpg"), (3, 4, "big.jpg")] {
            let url = format!("{}/{name}", origin.uri());
            // The refused account asks first, the other a moment later,
            // while the work is held up behind other originals.
            let held = loader
                .originals
                .clone()
                .acquire_many_owned(ORIGINALS_AT_ONCE as u32)
                .await
                .unwrap();
            let (refused_loader, other_loader) =
                (loader.for_account(refused), loader.for_account(other));
            let (mine, theirs, ()) = futures::join!(
                refused_loader.thumbnail(&url, 320),
                other_loader.thumbnail(&url, 320),
                async {
                    tokio::time::sleep(Duration::from_millis(200)).await;
                    drop(held);
                }
            );
            let (_, body) = theirs.unwrap_or_else(|e| panic!("{name}: {e:?}"));
            assert_eq!(image::load_from_memory(&body).unwrap().width(), 320);
            assert!(
                matches!(mine, Err(LoadError::Limited(_) | LoadError::Busy)),
                "{name}: {:?}",
                mine.map(|(kind, _)| kind)
            );
            // The one who made it paid for it.
            assert_eq!(loader.limits.fetches_taken(other), 1, "{name}");
        }
        assert_eq!(loader.limits.fetches_taken(1), IMAGE_FETCHES);
        // Finding out the picture was large is given back with the refusal.
        assert_eq!(loader.limits.fetches_taken(3), 0);
    }

    /// Joining a copy already being made is free, even for an account
    /// whose budget is spent (it adds nothing upstream); starting one isn't:
    /// such an account is refused one no one is making, without anything
    /// fetched. Kept copies are free for everyone, and a fetch counted for
    /// work that turned out to need nothing from the host is given back.
    #[tokio::test]
    async fn joining_a_copy_is_free_and_starting_one_costs_a_fetch() {
        use lumen_core::{FetchSettings, Guard, PrivateNetworks};
        use wiremock::{Mock, MockServer, ResponseTemplate, matchers::path};

        use crate::limits::IMAGE_FETCHES;

        let origin = MockServer::start().await;
        for p in ["/slow.jpg", "/other.jpg"] {
            Mock::given(path(p))
                .respond_with(
                    ResponseTemplate::new(200)
                        .insert_header("content-type", "image/jpeg")
                        .set_body_bytes(photo(800, 600))
                        .set_delay(Duration::from_millis(300)),
                )
                .mount(&origin)
                .await;
        }
        let dir = std::env::temp_dir().join(format!("lumen-thumb-charge-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let cache = ImageCache::new(Some(dir.clone()));
        cache.set_max_bytes(64 * 1024 * 1024);
        let guard = Guard::new(PrivateNetworks::Block, ["127.0.0.1"]);
        let fetcher = Fetcher::new(&FetchSettings::default(), guard).unwrap();
        let loader = ImageLoader::new(cache, fetcher);
        let (spent, paying) = (loader.for_account(1), loader.for_account(2));
        for _ in 0..IMAGE_FETCHES {
            loader.limits.take_fetch(1).unwrap();
        }
        let slow = format!("{}/slow.jpg", origin.uri());

        let started = {
            let paying = paying.clone();
            let slow = slow.clone();
            tokio::spawn(async move { paying.thumbnail(&slow, 320).await })
        };
        tokio::time::sleep(Duration::from_millis(100)).await;
        let (_, joined) = spent.thumbnail(&slow, 320).await.unwrap();
        assert_eq!(image::load_from_memory(&joined).unwrap().width(), 320);
        started.await.unwrap().unwrap();
        assert_eq!(loader.limits.fetches_taken(2), 1);

        let other = format!("{}/other.jpg", origin.uri());
        assert!(matches!(
            spent.thumbnail(&other, 320).await,
            Err(LoadError::Limited(_))
        ));
        let asked = origin.received_requests().await.unwrap();
        assert!(
            asked.iter().all(|r| r.url.path() != "/other.jpg"),
            "nothing fetched for a refused account"
        );

        // Kept: free whoever asks, over budget or not.
        for account in [&spent, &paying] {
            account.thumbnail(&slow, 320).await.unwrap();
            account.thumbnail(&slow, LOW_WIDTH).await.unwrap();
        }
        assert_eq!(loader.limits.fetches_taken(1), IMAGE_FETCHES);
        assert_eq!(loader.limits.fetches_taken(2), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_pending_answer_is_a_1x1_png() {
        let img = image::load_from_memory(PENDING_PNG).unwrap();
        assert_eq!(img.dimensions(), (1, 1));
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
