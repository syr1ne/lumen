//! Feed parsing: RSS 0.9x/1.0/2.0, Atom and JSON Feed via `feed-rs`, normalised
//! into Lumen's own types with sanitised HTML, absolute URLs, media and enclosures.

use feed_rs::model::{self, Text};
use lumen_db::{Attachment, Media, MediaKind, NewEntry};
use url::Url;

use crate::sanitize::{extract_images, html_to_text, sanitize_html, truncate};

const DESCRIPTION_CHARS: usize = 400;
const MAX_INLINE_IMAGES: usize = 12;

#[derive(Debug, Clone, Default)]
pub struct ParsedFeed {
    pub title: Option<String>,
    pub site_url: Option<String>,
    pub description: Option<String>,
    pub image: Option<String>,
    pub language: Option<String>,
    /// Minutes, from `<ttl>`.
    pub ttl: Option<i64>,
    pub websub_hub: Option<String>,
    pub websub_self: Option<String>,
    pub entries: Vec<NewEntry>,
}

#[derive(Debug, thiserror::Error)]
#[error("could not parse feed: {0}")]
pub struct ParseError(String);

/// True if the bytes look like a feed (cheap sniff before a full parse).
pub fn looks_like_feed(body: &[u8]) -> bool {
    let head = String::from_utf8_lossy(&body[..body.len().min(2048)]).to_ascii_lowercase();
    head.contains("<rss")
        || head.contains("<feed")
        || head.contains("<rdf:rdf")
        || (head.trim_start().starts_with('{') && head.contains("jsonfeed.org"))
}

/// Parse a feed document fetched from `feed_url`.
pub fn parse_feed(body: &[u8], feed_url: &str) -> Result<ParsedFeed, ParseError> {
    let feed = feed_rs::parser::Builder::new()
        .base_uri(Some(feed_url))
        .sanitize_content(false) // we sanitise ourselves with a stricter policy
        .build()
        .parse(body)
        .map_err(|e| ParseError(e.to_string()))?;

    let feed_base = Url::parse(feed_url).ok();
    let site_url = pick_alternate(&feed.links, feed_base.as_ref());
    let site_base = site_url
        .as_deref()
        .and_then(|s| Url::parse(s).ok())
        .or(feed_base.clone());

    let link_with_rel = |rel: &str| {
        feed.links
            .iter()
            .find(|l| l.rel.as_deref() == Some(rel))
            .and_then(|l| resolve(&l.href, feed_base.as_ref()))
    };

    let now = chrono::Utc::now().timestamp_millis();
    let entries = feed
        .entries
        .iter()
        .map(|e| convert_entry(e, site_base.as_ref(), now))
        .collect();

    Ok(ParsedFeed {
        title: feed
            .title
            .as_ref()
            .map(text_plain)
            .filter(|t| !t.is_empty()),
        description: feed
            .description
            .as_ref()
            .map(text_plain)
            .filter(|t| !t.is_empty())
            .map(|d| truncate(&d, 1000)),
        image: feed
            .logo
            .as_ref()
            .or(feed.icon.as_ref())
            .and_then(|i| resolve(&i.uri, site_base.as_ref())),
        language: feed.language.clone(),
        ttl: feed.ttl.map(i64::from),
        websub_hub: link_with_rel("hub"),
        websub_self: link_with_rel("self"),
        site_url,
        entries,
    })
}

fn convert_entry(e: &model::Entry, site_base: Option<&Url>, now: i64) -> NewEntry {
    let url = pick_alternate(&e.links, site_base);
    let base = url
        .as_deref()
        .and_then(|u| Url::parse(u).ok())
        .or_else(|| site_base.cloned());

    let raw_html = e
        .content
        .as_ref()
        .and_then(|c| c.body.clone())
        .or_else(|| e.summary.as_ref().map(text_html));
    let content_html = raw_html
        .as_deref()
        .map(|h| sanitize_html(h, base.as_ref()))
        .filter(|h| !h.trim().is_empty());

    let description = e
        .summary
        .as_ref()
        .map(text_plain)
        .filter(|s| !s.is_empty())
        .or_else(|| content_html.as_deref().map(html_to_text))
        .map(|d| truncate(&d, DESCRIPTION_CHARS))
        .filter(|d| !d.is_empty());

    let title = e.title.as_ref().map(text_plain).filter(|t| !t.is_empty());

    // Clamp dates: missing → none; far future (bad clocks) → now.
    let published_at = e
        .published
        .or(e.updated)
        .map(|d| d.timestamp_millis())
        .map(|t| if t > now + 86_400_000 { now } else { t });

    let author = e
        .authors
        .iter()
        .filter_map(|p| p.name.as_deref())
        .map(str::trim)
        .find(|n| !n.is_empty())
        .map(String::from);

    let (mut media, attachments) = collect_media(e, base.as_ref());
    if let Some(html) = &content_html {
        for src in extract_images(html, MAX_INLINE_IMAGES) {
            if !media.iter().any(|m| m.url == src) {
                media.push(Media {
                    kind: MediaKind::Image,
                    url: src,
                    mime: None,
                    width: None,
                    height: None,
                    preview_url: None,
                    duration_secs: None,
                });
            }
        }
    }

    let categories = e
        .categories
        .iter()
        .map(|c| c.label.clone().unwrap_or_else(|| c.term.clone()))
        .filter(|c| !c.trim().is_empty())
        .collect();

    NewEntry {
        guid: if e.id.trim().is_empty() {
            url.clone()
                .unwrap_or_else(|| title.clone().unwrap_or_default())
        } else {
            e.id.clone()
        },
        url,
        title,
        author,
        description,
        content_html,
        published_at,
        media,
        attachments,
        categories,
    }
}

fn collect_media(e: &model::Entry, base: Option<&Url>) -> (Vec<Media>, Vec<Attachment>) {
    let mut media: Vec<Media> = vec![];
    let mut attachments: Vec<Attachment> = vec![];

    for obj in &e.media {
        let thumb = obj
            .thumbnails
            .first()
            .and_then(|t| resolve(&t.image.uri, base));
        let duration = obj.duration.map(|d| d.as_secs());
        let title = obj.title.as_ref().map(text_plain);
        let mut had_content = false;
        for c in &obj.content {
            let Some(u) = c.url.as_ref().map(|u| u.to_string()) else {
                continue;
            };
            had_content = true;
            let mime = c.content_type.as_ref().map(|m| m.to_string());
            let kind = media_kind(mime.as_deref(), &u);
            match kind {
                Some(MediaKind::Image) | Some(MediaKind::Video) => media.push(Media {
                    kind: kind.unwrap(),
                    url: u.clone(),
                    mime: mime.clone(),
                    width: c.width,
                    height: c.height,
                    preview_url: thumb.clone(),
                    duration_secs: c.duration.map(|d| d.as_secs()).or(duration),
                }),
                _ => {}
            }
            // Audio, video files and other enclosures are attachments (podcasts, torrents…).
            if !matches!(kind, Some(MediaKind::Image)) {
                attachments.push(Attachment {
                    url: u,
                    mime,
                    size: c.size,
                    title: title.clone(),
                    duration_secs: c.duration.map(|d| d.as_secs()).or(duration),
                });
            }
        }
        // A media group with only a thumbnail (e.g. YouTube) still yields an image.
        if !had_content && let Some(t) = thumb {
            media.push(Media {
                kind: MediaKind::Image,
                url: t,
                mime: None,
                width: None,
                height: None,
                preview_url: None,
                duration_secs: None,
            });
        }
    }
    // Atom-style `<link rel="enclosure">`.
    for l in e
        .links
        .iter()
        .filter(|l| l.rel.as_deref() == Some("enclosure"))
    {
        if let Some(u) = resolve(&l.href, base)
            && !attachments.iter().any(|a| a.url == u)
        {
            attachments.push(Attachment {
                url: u,
                mime: l.media_type.clone(),
                size: l.length,
                title: l.title.clone(),
                duration_secs: None,
            });
        }
    }
    (media, attachments)
}

fn media_kind(mime: Option<&str>, url: &str) -> Option<MediaKind> {
    let m = mime.unwrap_or("").to_ascii_lowercase();
    if m.starts_with("image/") {
        return Some(MediaKind::Image);
    }
    if m.starts_with("video/") || m == "application/x-shockwave-flash" {
        return Some(MediaKind::Video);
    }
    if m.starts_with("audio/") {
        return Some(MediaKind::Audio);
    }
    let path = url
        .split(['?', '#'])
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    let ext = path.rsplit('.').next().unwrap_or("");
    match ext {
        "jpg" | "jpeg" | "png" | "gif" | "webp" | "avif" | "svg" => Some(MediaKind::Image),
        "mp4" | "webm" | "mov" | "m4v" | "m3u8" => Some(MediaKind::Video),
        "mp3" | "m4a" | "aac" | "ogg" | "opus" | "wav" | "flac" => Some(MediaKind::Audio),
        _ if url.contains("youtube.com/") || url.contains("youtu.be/") => Some(MediaKind::Video),
        _ => None,
    }
}

/// The page link of a feed or entry: `rel=alternate` (or no rel) preferring text/html.
fn pick_alternate(links: &[model::Link], base: Option<&Url>) -> Option<String> {
    let candidates: Vec<&model::Link> = links
        .iter()
        .filter(|l| matches!(l.rel.as_deref(), None | Some("alternate")))
        .collect();
    candidates
        .iter()
        .find(|l| l.media_type.as_deref().is_none_or(|t| t.contains("html")))
        .or(candidates.first())
        .and_then(|l| resolve(&l.href, base))
}

pub fn resolve(href: &str, base: Option<&Url>) -> Option<String> {
    let href = href.trim();
    if href.is_empty() {
        return None;
    }
    match Url::parse(href) {
        Ok(u) => Some(u.to_string()),
        Err(_) => base.and_then(|b| b.join(href).ok()).map(|u| u.to_string()),
    }
}

fn is_html(t: &Text) -> bool {
    let ct = t.content_type.to_string();
    ct.contains("html")
}

fn text_plain(t: &Text) -> String {
    let s = if is_html(t) {
        html_to_text(&t.content)
    } else if t.content.contains('&') && !t.content.contains('<') {
        // Plain text with leftover entities (double-escaped feeds): decode them.
        html_to_text(&t.content)
    } else {
        t.content.trim().to_string()
    };
    crate::sanitize::collapse_ws(&s)
}

fn text_html(t: &Text) -> String {
    if is_html(t) {
        t.content.clone()
    } else {
        let escaped = t
            .content
            .replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;");
        escaped
            .split("\n\n")
            .map(|p| format!("<p>{}</p>", p.trim().replace('\n', "<br>")))
            .collect()
    }
}
