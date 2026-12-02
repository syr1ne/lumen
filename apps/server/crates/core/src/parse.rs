//! Feed parsing: RSS 0.9x/1.0/2.0, Atom and JSON Feed via `feed-rs`,
//! normalised into plain owned types with sanitised HTML, absolute URLs,
//! media, enclosures and extra links. These types are what `lumen-store`
//! stores.

use std::collections::HashMap;

use feed_rs::model::{self, Text};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use url::Url;

use crate::{
    sanitize::{
        collapse_ws, extract_images, extract_videos, html_to_text, sanitize_html, truncate,
    },
    view::ViewType,
};

const DESCRIPTION_CHARS: usize = 400;
const FEED_DESCRIPTION_CHARS: usize = 1000;
const MAX_INLINE_IMAGES: usize = 12;
const MAX_INLINE_VIDEOS: usize = 4;

/// A parsed feed document.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ParsedFeed {
    /// Plain-text title.
    pub title: Option<String>,
    /// The site the feed belongs to (its `alternate` link).
    pub site_url: Option<String>,
    /// Plain-text description, at most 1000 characters.
    pub description: Option<String>,
    /// Logo or icon URL.
    pub image: Option<String>,
    /// Language tag as the feed states it (e.g. `en-gb`).
    pub language: Option<String>,
    /// Minutes, from `<ttl>`.
    pub ttl: Option<i64>,
    /// Entries in document order (duplicates included; the store dedupes).
    pub entries: Vec<ParsedEntry>,
}

/// An entry as produced by the parser, ready to store.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ParsedEntry {
    /// The entry's id; falls back to its URL, then its title, then a hash
    /// of its content.
    pub guid: String,
    /// The entry's page.
    pub url: Option<String>,
    /// Plain-text title.
    pub title: Option<String>,
    /// First named author.
    pub author: Option<String>,
    /// Plain-text summary, at most 400 characters.
    pub description: Option<String>,
    /// Sanitised HTML body with absolute URLs.
    pub content_html: Option<String>,
    /// Milliseconds since the epoch; dates more than a day ahead become "now".
    pub published_at: Option<i64>,
    /// Images and videos (Media RSS, inline images and videos, artwork).
    pub media: Vec<Media>,
    /// Enclosures: podcast episodes, video files, torrents, transcripts.
    pub attachments: Vec<Attachment>,
    /// Category labels.
    pub categories: Vec<String>,
    /// The author's page (or a `mailto:` link).
    pub author_url: Option<String>,
    /// The author's avatar (JSON Feed).
    pub author_avatar: Option<String>,
    /// The entry's language, else the feed's.
    pub language: Option<String>,
    /// Related links (JSON Feed `_extra.links`).
    pub extra_links: Vec<ExtraLink>,
}

/// What a [`Media`] item is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MediaKind {
    /// A picture.
    Image,
    /// A video (file or embeddable page).
    Video,
    /// A sound file.
    Audio,
}

/// An image / video / audio item attached to an entry (Media RSS, inline images…).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Media {
    /// What it is.
    pub kind: MediaKind,
    /// Where it is.
    pub url: String,
    /// MIME type, when the feed says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mime: Option<String>,
    /// Width in pixels, when known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<u32>,
    /// Height in pixels, when known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<u32>,
    /// A thumbnail (e.g. a video's poster).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preview_url: Option<String>,
    /// Length in seconds, for videos.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_secs: Option<u64>,
    /// Placeholder computed server-side for images (never set by the parser).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blurhash: Option<String>,
}

impl Media {
    /// An image with nothing known but its URL.
    pub fn image(url: String) -> Self {
        Self {
            kind: MediaKind::Image,
            url,
            mime: None,
            width: None,
            height: None,
            preview_url: None,
            duration_secs: None,
            blurhash: None,
        }
    }
}

/// An enclosure (podcast episode, torrent, file…).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Attachment {
    /// Where the file is.
    pub url: String,
    /// MIME type, when the feed says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mime: Option<String>,
    /// Size in bytes, when the feed says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<u64>,
    /// A title for the file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// Length in seconds (Media RSS or `<itunes:duration>`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_secs: Option<u64>,
    /// What the file is for, when it isn't the entry's main enclosure:
    /// `"transcript"` (Podcasting 2.0 `<podcast:transcript>`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rel: Option<String>,
}

impl Attachment {
    /// A Podcasting 2.0 transcript.
    pub fn is_transcript(&self) -> bool {
        self.rel.as_deref() == Some("transcript")
    }
}

/// A related link attached to an entry (JSON Feed `_extra.links`): e.g. the
/// quoted post of a repost, with optional embedded (sanitised) HTML.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExtraLink {
    /// Where it points.
    pub url: String,
    /// What kind of link it is (e.g. `"quote"`).
    #[serde(default, rename = "type", skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    /// Sanitised HTML of the linked post, when the feed embeds it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content_html: Option<String>,
}

/// The document could not be read as a feed.
#[derive(Debug, Clone, thiserror::Error)]
#[error("could not parse feed: {0}")]
pub struct ParseError(String);

/// The lower-cased path of a URL, without query or fragment.
fn url_path(url: &str) -> String {
    url.split(['?', '#'])
        .next()
        .unwrap_or("")
        .to_ascii_lowercase()
}
/// `body` without the empty elements the parser refuses, or `None` when
/// there were none. Only used to retry a feed the parser refused.
///
/// - Empty, attribute-less namespaced elements
///   (`<itunes:summary></itunes:summary>`). Elements with attributes
///   (`<itunes:category text="News">`) carry their data there and are kept.
/// - Empty Atom text elements (`<summary type="html"><![CDATA[]]></summary>`,
///   `<content/>`, `<title></title>`), which Jekyll's feed writes for posts
///   without an excerpt. `<content src="…"/>` points at the content
///   elsewhere and is kept.
///
/// "Empty" means only white space and empty CDATA sections inside.
fn strip_empty_elements(body: &[u8]) -> Option<Vec<u8>> {
    use regex::bytes::{Captures, Regex};
    use std::sync::LazyLock;
    const EMPTY_INSIDE: &str = r"(?:\s|<!\[CDATA\[\]\]>)*";
    static EXTENSION: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(&format!(
            r"<([A-Za-z][\w.-]*:[\w.-]+)>{EMPTY_INSIDE}</([A-Za-z][\w.-]*:[\w.-]+)>"
        ))
        .expect("valid pattern")
    });
    // Open and close tags are matched by name separately (no backreferences
    // in `regex`), and compared below.
    static ATOM_TEXT: LazyLock<Regex> = LazyLock::new(|| {
        let name = r"((?:[A-Za-z][\w.-]*:)?(?:title|subtitle|summary|content|rights))";
        Regex::new(&format!(
            r"<{name}(\s[^>]*?)?(?:/>|>{EMPTY_INSIDE}</{name}>)"
        ))
        .expect("valid pattern")
    });
    let mut changed = false;
    let out = EXTENSION.replace_all(body, |c: &Captures| {
        if c[1] == c[2] {
            changed = true;
            Vec::new()
        } else {
            c[0].to_vec()
        }
    });
    let out = ATOM_TEXT.replace_all(&out, |c: &Captures| {
        let attrs = c.get(2).map_or(&b""[..], |m| m.as_bytes());
        let same_name = c.get(3).is_none_or(|close| close.as_bytes() == &c[1]);
        let points_elsewhere = attrs.windows(4).any(|w| w.eq_ignore_ascii_case(b"src="));
        if same_name && !points_elsewhere && !attrs.ends_with(b"/") {
            changed = true;
            Vec::new()
        } else {
            c[0].to_vec()
        }
    });
    changed.then(|| out.into_owned())
}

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
    let parse = |bytes: &[u8]| {
        feed_rs::parser::Builder::new()
            .base_uri(Some(feed_url))
            .sanitize_content(false) // we sanitise ourselves with a stricter policy
            // feed-rs's own ids for items without one (a hash of the link or
            // the title), but no random UUID for items with neither: those
            // get a hash of their content in `convert_entry`, so they keep
            // their id from one fetch to the next.
            .id_generator(|links, title, uri| {
                if links.is_empty() && title.is_none() {
                    String::new()
                } else {
                    feed_rs::parser::generate_id(links, title, uri)
                }
            })
            .build()
            .parse(bytes)
    };
    let feed = match parse(body) {
        Ok(feed) => feed,
        // feed-rs refuses some elements when they are empty
        // (`<itunes:summary></itunes:summary>` in large podcast feeds, an
        // Atom `<summary>` with nothing in it): drop them and try once more.
        Err(first) => match strip_empty_elements(body) {
            Some(cleaned) => parse(&cleaned).map_err(|_| ParseError(first.to_string()))?,
            None => return Err(ParseError(first.to_string())),
        },
    };

    let feed_base = Url::parse(feed_url).ok();
    let site_url = pick_alternate(&feed.links, feed_base.as_ref());
    let site_base = site_url
        .as_deref()
        .and_then(|s| Url::parse(s).ok())
        .or(feed_base.clone());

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
                let web =
                    |u: &Option<String>| u.as_deref().and_then(|u| resolve(u, site_base.as_ref()));
                ne.author_avatar = ne.author_avatar.or_else(|| web(&x.avatar));
                ne.author_url = ne.author_url.or_else(|| web(&x.author_url));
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
            .map(|d| truncate(&d, FEED_DESCRIPTION_CHARS)),
        image: feed
            .logo
            .as_ref()
            .or(feed.icon.as_ref())
            .and_then(|i| resolve(&i.uri, site_base.as_ref())),
        language: feed.language.clone(),
        ttl: feed.ttl.map(i64::from),
        site_url,
        entries,
    })
}

/// One feed-rs entry → [`ParsedEntry`], with HTML sanitised against the
/// entry's own URL (or the site) and inline images and videos collected as
/// media.
fn convert_entry(e: &model::Entry, site_base: Option<&Url>, now: i64) -> ParsedEntry {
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
        .as_ref()
        .or(e.updated.as_ref())
        .map(|d| d.timestamp().as_millisecond())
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
                media.push(Media::image(src));
            }
        }
        // A video keeps its poster as the preview; a poster without a
        // playable file is still the entry's picture.
        for v in extract_videos(html, MAX_INLINE_VIDEOS) {
            let item = match (v.src, v.poster) {
                (Some(url), poster) => Media {
                    kind: MediaKind::Video,
                    url,
                    mime: v.mime,
                    width: None,
                    height: None,
                    preview_url: poster,
                    duration_secs: None,
                    blurhash: None,
                },
                (None, Some(poster)) => Media::image(poster),
                (None, None) => continue,
            };
            if !media.iter().any(|m| m.url == item.url) {
                media.push(item);
            }
        }
    }

    let categories = e
        .categories
        .iter()
        .map(|c| c.label.clone().unwrap_or_else(|| c.term.clone()))
        .filter(|c| !c.trim().is_empty())
        .collect();

    ParsedEntry {
        guid: if e.id.trim().is_empty() {
            url.clone()
                .or_else(|| title.clone())
                .unwrap_or_else(|| content_id(e))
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

/// The id of an entry with no id, link or title: a hash of what the feed
/// says about it (text and media addresses, as given, before sanitising),
/// the same on every fetch. Dates are left out: some feeds stamp every item
/// with the time of the request.
fn content_id(e: &model::Entry) -> String {
    let mut h = Sha256::new();
    let mut part = |s: &str| {
        h.update(s.as_bytes());
        h.update([0u8]);
    };
    part(e.summary.as_ref().map_or("", |t| t.content.as_str()));
    part(
        e.content
            .as_ref()
            .and_then(|c| c.body.as_deref())
            .unwrap_or(""),
    );
    for obj in &e.media {
        for c in &obj.content {
            part(c.url.as_ref().map_or("", |u| u.as_str()));
        }
        for t in &obj.thumbnails {
            part(&t.image.uri);
        }
    }
    let digest = h.finalize();
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

/// Media RSS groups and `rel="enclosure"` links: images and videos become
/// [`Media`], everything that isn't an image also becomes an [`Attachment`].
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
            // Through `resolve` like every other address: Media RSS (and
            // RSS enclosures, which feed-rs reports as media) can name any
            // scheme, `javascript:` included.
            let Some(u) = c.url.as_ref().and_then(|u| resolve(u.as_str(), base)) else {
                continue;
            };
            had_content = true;
            let mime = c.content_type.as_ref().map(|m| m.to_string());
            let kind = media_kind(mime.as_deref(), &u);
            if let Some(kind @ (MediaKind::Image | MediaKind::Video)) = kind {
                media.push(Media {
                    kind,
                    url: u.clone(),
                    mime: mime.clone(),
                    width: c.width,
                    height: c.height,
                    preview_url: thumb.clone(),
                    duration_secs: c.duration.map(|d| d.as_secs()).or(duration),
                    blurhash: None,
                });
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
            media.push(Media::image(t));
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

/// Classify by MIME type, then by file extension, then by known video hosts.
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
    let path = url_path(url);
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

/// Make `href` absolute against `base`; `None` when empty or unresolvable.
pub fn resolve(href: &str, base: Option<&Url>) -> Option<String> {
    let href = href.trim();
    if href.is_empty() {
        return None;
    }
    let url = match Url::parse(href) {
        Ok(u) => u,
        Err(_) => base.and_then(|b| b.join(href).ok())?,
    };
    // Only web addresses: links from feeds end up in `href`s and players,
    // so `javascript:`, `data:` and the like are dropped here.
    matches!(url.scheme(), "http" | "https").then(|| url.to_string())
}

fn is_html(t: &Text) -> bool {
    let ct = t.content_type.to_string();
    ct.contains("html")
}

/// A feed-rs text as plain text.
fn text_plain(t: &Text) -> String {
    let s = if is_html(t) {
        html_to_text(&t.content)
    } else if t.content.contains('&') && !t.content.contains('<') {
        // Plain text with leftover entities (double-escaped feeds): decode them.
        html_to_text(&t.content)
    } else {
        t.content.trim().to_string()
    };
    collapse_ws(&s)
}

/// A feed-rs text as HTML (plain text is escaped and split into paragraphs).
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
/// URL, and `_extra.links`. Keyed by item id.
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

/// Append an entity reference (`&amp;`, `&#38;`) to `buf`, resolved; unknown
/// entities are kept as written.
pub(crate) fn push_entity(buf: &mut String, r: &quick_xml::events::BytesRef<'_>) {
    let name: &str = r;
    if let Ok(Some(c)) = r.resolve_char_ref() {
        buf.push(c);
    } else if let Some(v) = quick_xml::escape::resolve_predefined_entity(name) {
        buf.push_str(v);
    } else {
        buf.push('&');
        buf.push_str(name);
        buf.push(';');
    }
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
    let (mut in_item, mut field): (bool, Option<&'static str>) = (false, None);
    // Text of the open `<guid>` / `<itunes:duration>`, which arrives in
    // pieces (entity references are separate events).
    let mut buf = String::new();
    let (mut guid, mut enclosure, mut cur) =
        (None::<String>, None::<String>, ItunesItem::default());
    // Stops at EOF or at the first XML error (feed-rs already parsed what it could).
    while let Ok(ev) = r.read_event() {
        match ev {
            ref ev @ (Event::Start(ref e) | Event::Empty(ref e)) => {
                let is_start = matches!(ev, Event::Start(_));
                let qname = e.name();
                let name: &str = qname.as_ref();
                match name {
                    "item" => {
                        in_item = true;
                        (guid, enclosure, cur) = (None, None, ItunesItem::default());
                    }
                    "guid" if in_item && is_start => field = Some("guid"),
                    "itunes:duration" if in_item && is_start => field = Some("duration"),
                    "podcast:transcript" if in_item => {
                        if let Some(u) = xml_attr(e, "url") {
                            cur.transcripts.push((u, xml_attr(e, "type")));
                        }
                    }
                    "enclosure" | "itunes:image" if in_item => {
                        let attr = if name == "enclosure" { "url" } else { "href" };
                        let val = xml_attr(e, attr);
                        if name == "enclosure" {
                            enclosure = enclosure.or(val);
                        } else {
                            cur.image = val;
                        }
                    }
                    _ => {}
                }
                buf.clear();
            }
            Event::Text(t) if field.is_some() => buf.push_str(&t.xml10_content()),
            Event::CData(t) if field.is_some() => buf.push_str(t.as_ref()),
            Event::GeneralRef(r) if field.is_some() => push_entity(&mut buf, &r),
            Event::End(e) => {
                let v = buf.trim();
                match field.take() {
                    Some("guid") => guid = Some(v.to_string()),
                    Some("duration") => cur.duration_secs = parse_duration(v),
                    _ => {}
                }
                buf.clear();
                if e.name().as_ref() == "item" {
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
            }
            Event::Eof => break,
            _ => {}
        }
    }
    out
}

/// Merge the iTunes / Podcasting 2.0 extras found for this entry: episode
/// duration, a single transcript (timed formats first) and episode artwork.
fn apply_itunes(
    ne: &mut ParsedEntry,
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
        ne.media.insert(0, Media::image(img));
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

/// Average posts per week across the feed's dated entries.
pub fn updates_per_week(p: &ParsedFeed) -> Option<f64> {
    let mut ts: Vec<i64> = p.entries.iter().filter_map(|e| e.published_at).collect();
    if ts.len() < 2 {
        return None;
    }
    ts.sort_unstable();
    let span_weeks = (ts[ts.len() - 1] - ts[0]) as f64 / (7.0 * 86_400_000.0);
    if span_weeks <= 0.0 {
        return None;
    }
    Some(((ts.len() - 1) as f64 / span_weeks * 10.0).round() / 10.0)
}

/// Guess the best view from a feed's contents.
pub fn suggest_view(p: &ParsedFeed) -> ViewType {
    let n = p.entries.len().max(1);
    let most =
        |pred: &dyn Fn(&ParsedEntry) -> bool| p.entries.iter().filter(|e| pred(e)).count() * 2 > n;
    let host = p.site_url.as_deref().unwrap_or("");
    if host.contains("youtube.com") || host.contains("bilibili.com") || host.contains("vimeo.com") {
        return ViewType::Videos;
    }
    if most(&|e| {
        e.attachments
            .iter()
            .any(|a| a.mime.as_deref().is_some_and(|m| m.starts_with("audio/")))
    }) {
        return ViewType::Audio;
    }
    if most(&|e| e.media.iter().any(|m| m.kind == MediaKind::Video)) {
        return ViewType::Videos;
    }
    // Picture feeds: images and almost no text.
    if most(&|e| {
        e.media.iter().any(|m| m.kind == MediaKind::Image)
            && e.description.as_deref().map_or(0, |d| d.chars().count()) < 80
    }) {
        return ViewType::Pictures;
    }
    // Social: short posts, mostly no titles.
    if most(&|e| e.title.is_none() || e.title == e.description) {
        return ViewType::Social;
    }
    ViewType::Articles
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_are_web_addresses_only() {
        let base = Url::parse("https://blog.example/posts/").ok();
        assert_eq!(
            resolve("a.html", base.as_ref()).as_deref(),
            Some("https://blog.example/posts/a.html")
        );
        for bad in [
            "javascript:alert(1)",
            " JAVASCRIPT:alert(1)",
            "data:text/html,x",
            "file:///etc/passwd",
            "vbscript:x",
        ] {
            assert_eq!(resolve(bad, base.as_ref()), None, "{bad}");
        }
    }

    #[test]
    fn itunes_extras_survive_entities_in_guids() {
        let xml =
            br#"<rss xmlns:itunes="http://www.itunes.com/dtds/podcast-1.0.dtd"><channel><item>
            <guid isPermaLink="false">ep &amp; 1</guid>
            <itunes:duration> 1:00 </itunes:duration>
            <enclosure url="https://p.example/1.mp3" type="audio/mpeg"/>
            </item></channel></rss>"#;
        let map = itunes_item_extras(xml);
        assert_eq!(map.get("ep & 1").and_then(|i| i.duration_secs), Some(60));
        assert!(map.contains_key("https://p.example/1.mp3"));
    }
}
