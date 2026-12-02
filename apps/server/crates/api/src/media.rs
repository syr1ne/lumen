//! Media helpers for the reader: full-text extraction, podcast transcripts
//! and the image proxy. Every outbound request goes through the
//! SSRF-guarded fetcher.

use std::time::Duration;

use axum::{
    Json,
    body::Body,
    extract::{Path, Query, State},
    http::{HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
};
use lumen_core::{Attachment, FetchError, fulltext, transcript};
use lumen_store::Entry;
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};

use crate::{
    AppState,
    auth::CurrentUser,
    error::{ApiError, ApiResult, ErrorBody},
    hidden::ensure_entry_visible,
    thumbnail::{ANSWER_WITHIN, LoadError, PENDING_PNG, Ready, image_type},
};

/// Longest image address the proxy takes (signed CDN addresses can run to
/// a few kilobytes).
pub const MAX_IMAGE_URL: usize = 8 * 1024;
/// Pages larger than this aren't read for full text.
const MAX_PAGE_BYTES: usize = 5 * 1024 * 1024;
const FETCH_TIMEOUT: Duration = Duration::from_secs(20);
/// What a download refused while the account's other large originals
/// download is told to wait.
const BUSY_RETRY: Duration = Duration::from_secs(10);

fn fetch_error(e: &FetchError) -> ApiError {
    ApiError::new(
        StatusCode::UNPROCESSABLE_ENTITY,
        "fetch_failed",
        format!("couldn't fetch it: {e}"),
    )
}

/// Fetch the original page of an entry and keep its article text. The result
/// is stored on the (shared) entry, so it is fetched once for everyone.
/// Fetches count against a per-account limit shared with transcripts (one
/// already stored doesn't).
#[utoipa::path(post, path = "/api/v1/entries/{id}/fulltext", tag = "entries",
    params(("id" = i64, Path)),
    responses(
        (status = 200, body = Entry),
        (status = 404, body = ErrorBody),
        (status = 422, body = ErrorBody, description = "No link, the page couldn't be fetched, or no article was found"),
        (status = 429, body = ErrorBody, description = "Too many fetched this minute; `Retry-After` says when to try again")))]
pub async fn full_text(
    State(s): State<AppState>,
    me: CurrentUser,
    Path(id): Path<i64>,
) -> ApiResult<Json<Entry>> {
    ensure_entry_visible(&s, &me, id).await?;
    let entry = s.store.entry(me.id, id).await?;
    if entry.content_full.is_some() {
        let mut entry = entry;
        crate::rules::rewrite_entry(&s, me.id, &mut entry).await?;
        return Ok(Json(entry));
    }
    let url = entry.summary.url.clone().ok_or_else(|| {
        ApiError::new(
            StatusCode::UNPROCESSABLE_ENTITY,
            "no_link",
            "this entry has no link",
        )
    })?;
    s.limits.take_reader_fetch(me.id)?;
    let article = fulltext::fetch_article(&s.fetcher, &url, MAX_PAGE_BYTES, FETCH_TIMEOUT)
        .await
        .map_err(|e| fetch_error(&e))?
        .ok_or_else(|| {
            ApiError::new(
                StatusCode::UNPROCESSABLE_ENTITY,
                "no_article",
                "couldn't find the article text on that page",
            )
        })?;
    s.store.set_full_content(id, &article).await?;
    let mut entry = s.store.entry(me.id, id).await?;
    crate::rules::rewrite_entry(&s, me.id, &mut entry).await?;
    Ok(Json(entry))
}

/// One timed line of a transcript.
#[derive(Debug, Serialize, ToSchema)]
pub struct TranscriptCue {
    /// Start, in seconds.
    pub start: f64,
    pub end: Option<f64>,
    pub text: String,
    pub speaker: Option<String>,
}

/// An episode's transcript: timed cues, or untimed paragraphs.
#[derive(Debug, Serialize, ToSchema)]
pub struct Transcript {
    pub url: String,
    pub cues: Vec<TranscriptCue>,
    pub paragraphs: Vec<String>,
}

impl From<transcript::Transcript> for Transcript {
    fn from(t: transcript::Transcript) -> Self {
        Self {
            url: t.url,
            cues: t
                .cues
                .into_iter()
                .map(|c| TranscriptCue {
                    start: c.start,
                    end: c.end,
                    text: c.text,
                    speaker: c.speaker,
                })
                .collect(),
            paragraphs: t.paragraphs,
        }
    }
}

/// The transcript an episode links to (`<podcast:transcript>`), parsed.
/// Each one fetched counts against the full-text limit.
#[utoipa::path(get, path = "/api/v1/entries/{id}/transcript", tag = "entries",
    params(("id" = i64, Path)),
    responses(
        (status = 200, body = Transcript),
        (status = 404, body = ErrorBody, description = "No such entry, or it has no transcript"),
        (status = 422, body = ErrorBody),
        (status = 429, body = ErrorBody, description = "Too many fetched this minute; `Retry-After` says when to try again")))]
pub async fn transcript(
    State(s): State<AppState>,
    me: CurrentUser,
    Path(id): Path<i64>,
) -> ApiResult<Json<Transcript>> {
    ensure_entry_visible(&s, &me, id).await?;
    let entry = s.store.entry(me.id, id).await?;
    let attachments: Vec<Attachment> =
        serde_json::from_value(entry.attachments.clone()).unwrap_or_default();
    let link = attachments
        .into_iter()
        .find(Attachment::is_transcript)
        .ok_or_else(|| {
            ApiError::new(
                StatusCode::NOT_FOUND,
                "no_transcript",
                "this episode has no transcript",
            )
        })?;
    s.limits.take_reader_fetch(me.id)?;
    let file = s
        .fetcher
        .get(
            &link.url,
            transcript::MAX_TRANSCRIPT_BYTES,
            Some(FETCH_TIMEOUT),
        )
        .await
        .map_err(|e| fetch_error(&e))?;
    let body = transcript::decode(&file.body, file.content_type.as_deref());
    // The link's declared type is a better hint than a generic server header.
    let mime = link.mime.clone().or(file.content_type.clone()).map(|m| {
        m.split(';')
            .next()
            .unwrap_or_default()
            .trim()
            .to_ascii_lowercase()
    });
    let url = link.url.clone();
    let parsed =
        tokio::task::spawn_blocking(move || transcript::parse(&body, mime.as_deref(), url))
            .await
            .map_err(ApiError::internal)?;
    Ok(Json(parsed.into()))
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ImageQuery {
    /// The image's `http(s)` address.
    pub url: String,
    /// Answer as a file to save (`Content-Disposition: attachment`), named
    /// after the address.
    #[serde(default)]
    pub download: bool,
    /// A thumbnail at most this many pixels wide instead of the original
    /// (rounded up to 160, 320, 480, 640, 960 or 1280 for grids, or 1920,
    /// 2560 or 3840 for the lightbox's screen-sized copy). Larger pictures are
    /// downscaled and re-encoded (JPEG, or lossless WebP when transparent);
    /// smaller ones (but for the lightbox's widths, heavy ones are encoded
    /// again at their own width when that halves them), GIFs, animations
    /// and formats the server doesn't decode come as they are. Ignored with
    /// `download`.
    #[param(minimum = 1)]
    pub w: Option<u32>,
}

/// The answer to a thumbnail request still being made: a transparent 1×1
/// PNG that no cache keeps, marked so clients ask again shortly.
fn pending_image() -> Response {
    let mut resp = Body::from(PENDING_PNG).into_response();
    let h = resp.headers_mut();
    h.insert(header::CONTENT_TYPE, HeaderValue::from_static("image/png"));
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    h.insert(header::RETRY_AFTER, HeaderValue::from_static("2"));
    h.insert("x-lumen-pending", HeaderValue::from_static("1"));
    resp
}

/// A safe file name for a downloaded image: the address's last path
/// segment, ASCII letters, digits, `.`, `-` and `_` only.
pub fn download_name(url: &url::Url) -> String {
    let last = url
        .path_segments()
        .and_then(|mut s| s.next_back())
        .unwrap_or_default();
    let decoded = percent_decode(last);
    let name: String = decoded
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') {
                c
            } else {
                '_'
            }
        })
        .take(100)
        .collect();
    let name = name.trim_matches(|c| c == '.' || c == '_').to_owned();
    if name.is_empty() {
        "image".into()
    } else {
        name
    }
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex = |b: u8| (b as char).to_digit(16);
        if bytes[i] == b'%'
            && let (Some(h), Some(l)) = (
                bytes.get(i + 1).copied().and_then(hex),
                bytes.get(i + 2).copied().and_then(hex),
            )
        {
            out.push(u8::try_from(h * 16 + l).unwrap_or(b'_'));
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Load an image through the server: for `http:` images on an `https:`
/// page, and for people who don't want image hosts to see their address.
/// Signed-in only; raster images only; at most 12 MB. With `w`, a resized
/// copy for grid tiles and cards (of originals up to 256 MB), kept in the
/// disk cache and cacheable for a year; one not made within 1.5 s is
/// answered with a transparent 1×1 PNG marked `X-Lumen-Pending` and
/// `no-store` while it goes on being made (ask again shortly). With
/// `download`, the original comes as a file to save (the lightbox's
/// download button), up to 64 MB.
///
/// Per account, pictures fetched from their hosts are limited to a
/// generous number a minute (those in the cache, and copies already being
/// made, don't count), and only two originals over 12 MB download at once:
/// a thumbnail of a third answers "pending" until one has finished.
#[utoipa::path(get, path = "/api/v1/proxy/image", tag = "entries", params(ImageQuery),
    responses(
        (status = 200, description = "The image", content_type = "image/*"),
        (status = 415, body = ErrorBody, description = "Not a raster image"),
        (status = 422, body = ErrorBody),
        (status = 429, body = ErrorBody, description = "Too many pictures fetched this minute, or (`download`) too many large ones downloading; `Retry-After` says when to try again")))]
pub async fn image(
    State(s): State<AppState>,
    me: CurrentUser,
    Query(q): Query<ImageQuery>,
) -> ApiResult<Response> {
    if q.url.len() > MAX_IMAGE_URL {
        return Err(ApiError::invalid("that image address is too long"));
    }
    let parsed =
        url::Url::parse(&q.url).map_err(|_| ApiError::invalid("not a valid image address"))?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err(ApiError::invalid(
            "only http and https images can be loaded",
        ));
    }
    let width = q.w.filter(|&w| w > 0 && !q.download);
    let images = s.images.for_account(me.id);
    let loaded = match width {
        Some(w) => match images
            .thumbnail_within(parsed.as_str(), w, ANSWER_WITHIN)
            .await
        {
            Ready::Done(loaded) => loaded,
            Ready::Pending => return Ok(pending_image()),
        },
        None if q.download => images.download(parsed.as_str()).await,
        None => images.original(parsed.as_str()).await,
    };
    let not_an_image = || {
        ApiError::new(
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            "not_an_image",
            "that address isn't a supported image",
        )
    };
    let (content_type, body) = loaded.map_err(|e| match e {
        LoadError::Fetch(e) => fetch_error(&e),
        LoadError::NotAnImage => not_an_image(),
        LoadError::TooLarge => ApiError::new(
            StatusCode::UNPROCESSABLE_ENTITY,
            "too_large",
            "that image is too large to make a thumbnail of",
        ),
        LoadError::Limited(wait) => {
            ApiError::too_many("too many pictures loaded through the server; try again in a minute")
                .retry_after(wait)
        }
        LoadError::Busy => ApiError::too_many(
            "large pictures are already downloading for you; try again when one has finished",
        )
        .retry_after(BUSY_RETRY),
    })?;
    // Checked again here: a cache file written by an older version may
    // carry the host's own spelling.
    let content_type = image_type(&content_type).ok_or_else(not_an_image)?;
    let mut resp = Body::from(body).into_response();
    let h = resp.headers_mut();
    h.insert(header::CONTENT_TYPE, HeaderValue::from_static(content_type));
    // The type is the host's word, never sniffed into something else.
    h.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    // Private: the request carried the person's cookie. A thumbnail of an
    // address doesn't change (a new picture gets a new address).
    h.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static(if width.is_some() {
            "private, max-age=31536000, immutable"
        } else {
            "private, max-age=86400"
        }),
    );
    // Opened directly, the image can't run anything.
    h.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static("default-src 'none'; sandbox"),
    );
    if q.download {
        let disposition = format!("attachment; filename=\"{}\"", download_name(&parsed));
        h.insert(
            header::CONTENT_DISPOSITION,
            HeaderValue::from_str(&disposition).map_err(ApiError::internal)?,
        );
    }
    Ok(resp)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_raster_images_pass() {
        use crate::thumbnail::allowed_image_type;
        assert!(allowed_image_type("image/png"));
        assert!(allowed_image_type("IMAGE/JPEG; charset=binary"));
        assert!(!allowed_image_type("image/svg+xml"));
        assert!(!allowed_image_type("text/html"));
        assert!(!allowed_image_type(""));
    }

    #[test]
    fn download_names_are_safe() {
        let name = |u: &str| download_name(&url::Url::parse(u).unwrap());
        assert_eq!(name("https://x.test/a/photo.jpg?w=2"), "photo.jpg");
        assert_eq!(
            name("https://x.test/caf%C3%A9%20%22x%22.png"),
            "caf___x_.png"
        );
        assert_eq!(name("https://x.test/"), "image");
        assert_eq!(name("https://x.test/..%2F..%2Fetc"), "etc");
        assert!(name(&format!("https://x.test/{}", "a".repeat(300))).len() <= 100);
    }
}
