//! Image probing: dimensions from the first bytes of a file, and blurhash
//! placeholders from a downscaled decode.

use std::time::Duration;

use bytes::{Bytes, BytesMut};
use futures::StreamExt;
use lumen_db::settings::FetchSettings;
use reqwest::{Client, header};

/// Read at most this much while looking for an image header.
const PROBE_LIMIT: usize = 512 * 1024;
/// Images larger than this are not decoded for a blurhash.
pub const MAX_IMAGE_BYTES: usize = 12 * 1024 * 1024;

/// Client for images: follows redirects (feeds handle redirects themselves).
pub fn build_media_client(s: &FetchSettings) -> anyhow::Result<Client> {
    let mut b = Client::builder()
        .user_agent(
            s.user_agent
                .clone()
                .unwrap_or_else(|| crate::fetch::DEFAULT_USER_AGENT.to_string()),
        )
        .timeout(Duration::from_secs(s.request_timeout_secs.max(5)))
        .connect_timeout(Duration::from_secs(10))
        .redirect(crate::net::redirect_policy(5))
        .dns_resolver(crate::net::resolver());
    if let Some(p) = s.proxy.as_deref().filter(|p| !p.is_empty()) {
        b = b.proxy(reqwest::Proxy::all(p)?);
    }
    Ok(b.build()?)
}

/// Width and height of a remote image, reading only as much as needed.
pub async fn probe_dimensions(client: &Client, url: &str) -> Option<(u32, u32)> {
    let resp = client
        .get(url)
        .header(header::RANGE, "bytes=0-65535")
        .header(header::ACCEPT, "image/*")
        .send()
        .await
        .ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let mut buf = BytesMut::new();
    let mut stream = resp.bytes_stream();
    while let Some(chunk) = stream.next().await {
        buf.extend_from_slice(&chunk.ok()?);
        if let Ok(size) = imagesize::blob_size(&buf) {
            return Some((size.width as u32, size.height as u32));
        }
        if buf.len() >= PROBE_LIMIT {
            break;
        }
    }
    imagesize::blob_size(&buf)
        .ok()
        .map(|s| (s.width as u32, s.height as u32))
}

/// Download a whole image (bounded).
pub async fn fetch_image(
    client: &Client,
    url: &str,
    max_bytes: usize,
) -> Option<(Bytes, Option<String>)> {
    let resp = client
        .get(url)
        .header(header::ACCEPT, "image/*")
        .send()
        .await
        .ok()?;
    if !resp.status().is_success()
        || resp
            .content_length()
            .is_some_and(|l| l as usize > max_bytes)
    {
        return None;
    }
    let ct = resp
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .map(String::from);
    let mut buf = BytesMut::new();
    let mut stream = resp.bytes_stream();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.ok()?;
        if buf.len() + chunk.len() > max_bytes {
            return None;
        }
        buf.extend_from_slice(&chunk);
    }
    Some((buf.freeze(), ct))
}

/// Decode, downscale and compute a 4×3 blurhash. Returns (hash, width, height)
/// of the original image. CPU-bound: call from `spawn_blocking`.
pub fn blurhash_of(bytes: &[u8]) -> Option<(String, u32, u32)> {
    // Bounded decode: a tiny file can claim to be a gigapixel image.
    let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes))
        .with_guessed_format()
        .ok()?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(12_000);
    limits.max_image_height = Some(12_000);
    limits.max_alloc = Some(128 * 1024 * 1024);
    reader.limits(limits);
    let img = reader.decode().ok()?;
    let (w, h) = (img.width(), img.height());
    if w == 0 || h == 0 {
        return None;
    }
    let small = img.thumbnail(32, 32).to_rgba8();
    let hash = blurhash::encode(4, 3, small.width(), small.height(), small.as_raw()).ok()?;
    Some((hash, w, h))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blurhash_of_a_small_png() {
        let mut img = image::RgbaImage::new(40, 20);
        for (x, _, p) in img.enumerate_pixels_mut() {
            *p = image::Rgba([(x * 6) as u8, 120, 200, 255]);
        }
        let mut png = std::io::Cursor::new(Vec::new());
        img.write_to(&mut png, image::ImageFormat::Png).unwrap();
        let (hash, w, h) = blurhash_of(png.get_ref()).unwrap();
        assert_eq!((w, h), (40, 20));
        assert!(hash.len() >= 6, "{hash}");
        assert!(blurhash_of(b"not an image").is_none());
    }
}
