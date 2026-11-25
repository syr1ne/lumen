//! Feed parsing: RSS 0.9x/1.0/2.0, Atom and JSON Feed via `feed-rs`, normalised
//! into Lumen's own types with sanitised HTML, absolute URLs, media and enclosures.

use feed_rs::model::{self, Text};
use std::collections::HashMap;

use lumen_db::{Attachment, ExtraLink, Media, MediaKind, NewEntry};
use serde::Deserialize;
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
    let json_extras = json_feed_extras(body);
    let itunes = itunes_item_extras(body);
    let entries = feed
        .entries
        .iter()
        .map(|e| {
            let mut ne = convert_entry(e, site_base.as_ref(), now);
            if ne.language.is_none() {
                ne.language.clone_from(&feed.language);
            }
            apply_itunes(&mut ne, &e.id, &itunes, site_base.as_ref());
            if let Some(x) = json_extras.get(&e.id) {
                ne.author_avatar = ne.author_avatar.or_else(|| x.avatar.clone());
                ne.author_url = ne.author_url.or_else(|| x.author_url.clone());
                ne.extra_links = x
                    .links
                    .iter()
                    .filter_map(|l| {
                        Some(ExtraLink {
                            url: resolve(&l.url, site_base.as_ref())?,
                            kind: l.kind.clone(),
                            content_html: l
                                .content_html
                                .as_deref()
                                .map(|h| sanitize_html(h, site_base.as_ref())),
                        })
                    })
                    .collect();
            }
            ne
        })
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

    let author_url = e.authors.iter().find_map(|p| {
        p.uri
            .as_deref()
            .and_then(|u| resolve(u, base.as_ref()))
            .or_else(|| {
                p.email
                    .as_deref()
                    .filter(|m| m.contains('@'))
                    .map(|m| format!("mailto:{m}"))
            })
    });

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
                    blurhash: None,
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
        author_url,
        author_avatar: None,
        language: e.language.clone(),
        extra_links: vec![],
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
                    blurhash: None,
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
                    rel: None,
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
                blurhash: None,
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
                rel: None,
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

/// Fields of JSON Feed items that `feed-rs` does not surface: author avatar and
/// URL, and Folo-flavoured `_extra.links`. Keyed by item id.
#[derive(Debug, Default)]
struct JsonItemExtras {
    avatar: Option<String>,
    author_url: Option<String>,
    links: Vec<JsonExtraLink>,
}

#[derive(Debug, Deserialize)]
struct JsonExtraLink {
    url: String,
    #[serde(rename = "type")]
    kind: Option<String>,
    content_html: Option<String>,
}

fn json_feed_extras(body: &[u8]) -> HashMap<String, JsonItemExtras> {
    #[derive(Deserialize)]
    struct Doc {
        #[serde(default)]
        items: Vec<Item>,
    }
    #[derive(Deserialize)]
    struct Item {
        id: Option<serde_json::Value>,
        #[serde(default)]
        authors: Vec<Author>,
        author: Option<Author>,
        #[serde(rename = "_extra")]
        extra: Option<Extra>,
    }
    #[derive(Deserialize)]
    struct Author {
        url: Option<String>,
        avatar: Option<String>,
    }
    #[derive(Deserialize)]
    struct Extra {
        #[serde(default)]
        links: Vec<JsonExtraLink>,
    }

    let starts_json = body.iter().find(|b| !b.is_ascii_whitespace()) == Some(&b'{');
    if !starts_json {
        return HashMap::new();
    }
    let Ok(doc) = serde_json::from_slice::<Doc>(body) else {
        return HashMap::new();
    };
    doc.items
        .into_iter()
        .filter_map(|it| {
            let id = match it.id? {
                serde_json::Value::String(s) => s,
                other => other.to_string(),
            };
            let author = it.authors.into_iter().next().or(it.author);
            Some((
                id,
                JsonItemExtras {
                    avatar: author.as_ref().and_then(|a| a.avatar.clone()),
                    author_url: author.and_then(|a| a.url),
                    links: it.extra.map(|e| e.links).unwrap_or_default(),
                },
            ))
        })
        .collect()
}

/// Per-item `<itunes:duration>` / `<itunes:image>` / `<podcast:transcript>`,
/// which `feed-rs` drops for plain RSS podcasts. Keyed by GUID and by
/// enclosure URL.
#[derive(Debug, Default, Clone)]
struct ItunesItem {
    duration_secs: Option<u64>,
    image: Option<String>,
    /// (url, mime type)
    transcripts: Vec<(String, Option<String>)>,
}

fn xml_attr(e: &quick_xml::events::BytesStart, key: &str) -> Option<String> {
    e.attributes().with_checks(false).flatten().find_map(|a| {
        let k: &str = a.key.as_ref();
        (k == key)
            .then(|| a.normalized_value(quick_xml::XmlVersion::Implicit1_0).ok())
            .flatten()
            .map(|v| v.trim().to_string())
    })
}

fn itunes_item_extras(body: &[u8]) -> HashMap<String, ItunesItem> {
    use quick_xml::{Reader, events::Event};
    let mut out = HashMap::new();
    let head = &body[..body.len().min(4096)];
    if !head.windows(6).any(|w| w.eq_ignore_ascii_case(b"itunes"))
        && !head.windows(7).any(|w| w.eq_ignore_ascii_case(b"podcast"))
    {
        return out;
    }
    let Ok(text) = std::str::from_utf8(body) else {
        return out;
    };
    let mut r = Reader::from_str(text);
    r.config_mut().trim_text(true);
    let (mut in_item, mut field): (bool, Option<&'static str>) = (false, None);
    let (mut guid, mut enclosure, mut cur) =
        (None::<String>, None::<String>, ItunesItem::default());
    // Stops at EOF or at the first XML error (feed-rs already parsed what it could).
    while let Ok(ev) = r.read_event() {
        match ev {
            Event::Start(e) | Event::Empty(e) => {
                let qname = e.name();
                let name: &str = qname.as_ref();
                match name {
                    "item" => {
                        in_item = true;
                        (guid, enclosure, cur) = (None, None, ItunesItem::default());
                    }
                    "guid" if in_item => field = Some("guid"),
                    "itunes:duration" if in_item => field = Some("duration"),
                    "podcast:transcript" if in_item => {
                        if let Some(u) = xml_attr(&e, "url") {
                            cur.transcripts.push((u, xml_attr(&e, "type")));
                        }
                    }
                    "enclosure" | "itunes:image" if in_item => {
                        let attr = if name == "enclosure" { "url" } else { "href" };
                        let val = xml_attr(&e, attr);
                        if name == "enclosure" {
                            enclosure = enclosure.or(val);
                        } else {
                            cur.image = val;
                        }
                    }
                    _ => {}
                }
            }
            Event::Text(t) if field.is_some() => {
                let v = t.xml10_content().trim().to_string();
                match field {
                    Some("guid") => guid = Some(v),
                    Some("duration") => cur.duration_secs = parse_duration(&v),
                    _ => {}
                }
            }
            Event::CData(t) if field == Some("guid") => {
                let s: &str = t.as_ref();
                guid = Some(s.trim().to_string());
            }
            Event::End(e) => {
                let qname = e.name();
                let name: &str = qname.as_ref();
                if name == "item" {
                    in_item = false;
                    if cur.duration_secs.is_some()
                        || cur.image.is_some()
                        || !cur.transcripts.is_empty()
                    {
                        for k in [guid.take(), enclosure.take()].into_iter().flatten() {
                            out.insert(k, cur.clone());
                        }
                    }
                }
                field = None;
            }
            Event::Eof => break,
            _ => {}
        }
    }
    out
}

fn apply_itunes(
    ne: &mut NewEntry,
    id: &str,
    map: &HashMap<String, ItunesItem>,
    base: Option<&Url>,
) {
    if map.is_empty() {
        return;
    }
    let found = map
        .get(id)
        .or_else(|| ne.attachments.iter().find_map(|a| map.get(&a.url)))
        .cloned();
    let Some(it) = found else { return };
    if let Some(d) = it.duration_secs {
        for a in ne
            .attachments
            .iter_mut()
            .filter(|a| a.duration_secs.is_none())
        {
            a.duration_secs = Some(d);
        }
    }
    // Prefer one transcript: timed formats first.
    let rank = |m: &Option<String>| match m.as_deref().unwrap_or("") {
        "text/vtt" => 0,
        "application/json" => 1,
        "application/srt" | "application/x-subrip" | "text/srt" => 2,
        "text/html" => 3,
        _ => 4,
    };
    if let Some((u, mime)) = it.transcripts.iter().min_by_key(|(_, m)| rank(m))
        && let Some(u) = resolve(u, base)
        && !ne.attachments.iter().any(|a| a.url == u)
    {
        ne.attachments.push(Attachment {
            url: u,
            mime: mime.clone(),
            size: None,
            title: Some("Transcript".into()),
            duration_secs: None,
            rel: Some("transcript".into()),
        });
    }
    if let Some(img) = it.image.as_deref().and_then(|i| resolve(i, base))
        && !ne.media.iter().any(|m| m.url == img)
    {
        ne.media.insert(
            0,
            Media {
                kind: MediaKind::Image,
                url: img,
                mime: None,
                width: None,
                height: None,
                preview_url: None,
                duration_secs: None,
                blurhash: None,
            },
        );
    }
}

/// `3723`, `62:03`, `1:02:03`, `754.5` → seconds.
pub fn parse_duration(s: &str) -> Option<u64> {
    let s = s.trim();
    if s.is_empty() {
        return None;
    }
    let mut total = 0f64;
    for part in s.split(':') {
        total = total * 60.0 + part.trim().parse::<f64>().ok()?;
    }
    (total.is_finite() && total >= 0.0).then_some(total.round() as u64)
}
