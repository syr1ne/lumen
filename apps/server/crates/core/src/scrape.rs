//! Page to feed: turn a web page without a feed into entries with CSS
//! selectors (item, title, link, description, date, body).
//!
//! [`validate`] checks a configuration before it is used or stored;
//! [`scrape`] runs it over a page that was fetched through the SSRF guard.
//! The body HTML is sanitised like any feed's, links are resolved against
//! the page and kept only when they are web addresses, and at most
//! [`MAX_ITEMS`] items are read from at most [`MAX_PAGE_BYTES`] of page.

use chrono::{DateTime, NaiveDate, NaiveDateTime, TimeZone, Utc};
use scraper::{ElementRef, Html, Selector};
use serde::{Deserialize, Serialize};
use url::Url;

use crate::{
    parse::{Media, ParsedEntry, ParsedFeed, resolve},
    sanitize::{collapse_ws, extract_images, html_to_text, sanitize_html, truncate},
};

/// Items taken from one page at most.
pub const MAX_ITEMS: usize = 100;
/// Largest page read, in bytes.
pub const MAX_PAGE_BYTES: usize = 5 * 1024 * 1024;
/// Longest selector accepted, in characters.
pub const MAX_SELECTOR_CHARS: usize = 300;
const TITLE_CHARS: usize = 300;
const DESCRIPTION_CHARS: usize = 400;
const MAX_INLINE_IMAGES: usize = 12;

/// How to turn a page into entries. Empty fields are unused.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(default)]
pub struct ScrapeConfig {
    /// CSS selector matching each item (required).
    pub item: String,
    /// Selector inside an item for the title; empty: the item's own text.
    pub title: String,
    /// Read the title from this attribute instead of the text.
    pub title_attr: String,
    /// Selector for the link; empty: the item itself.
    pub link: String,
    /// The link's attribute; empty: `href`.
    pub link_attr: String,
    /// Selector for a plain-text summary.
    pub description: String,
    /// Read the summary from this attribute instead of the text.
    pub description_attr: String,
    /// Selector for the date.
    pub date: String,
    /// Read the date from this attribute (e.g. `datetime`).
    pub date_attr: String,
    /// Selector whose HTML becomes the entry's body (sanitised).
    pub content: String,
    /// Character encoding label (`utf-8`, `shift_jis`…); empty: detect.
    pub encoding: String,
}

impl ScrapeConfig {
    /// The same configuration with surrounding spaces removed, so equal
    /// configurations compare (and hash) equal.
    pub fn trimmed(&self) -> Self {
        let t = |s: &str| s.trim().to_string();
        Self {
            item: t(&self.item),
            title: t(&self.title),
            title_attr: t(&self.title_attr),
            link: t(&self.link),
            link_attr: t(&self.link_attr),
            description: t(&self.description),
            description_attr: t(&self.description_attr),
            date: t(&self.date),
            date_attr: t(&self.date_attr),
            content: t(&self.content),
            encoding: t(&self.encoding).to_ascii_lowercase(),
        }
    }
}

/// Why a configuration or a page can't be used. The message is for people.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct ScrapeError(pub String);

fn err(m: impl Into<String>) -> ScrapeError {
    ScrapeError(m.into())
}

/// Parsed selectors of a valid configuration.
struct Selectors {
    item: Selector,
    title: Option<Selector>,
    link: Option<Selector>,
    description: Option<Selector>,
    date: Option<Selector>,
    content: Option<Selector>,
}

fn selector(s: &str, what: &str) -> Result<Option<Selector>, ScrapeError> {
    let s = s.trim();
    if s.is_empty() {
        return Ok(None);
    }
    if s.chars().count() > MAX_SELECTOR_CHARS {
        return Err(err(format!(
            "the {what} selector is too long (at most {MAX_SELECTOR_CHARS} characters)"
        )));
    }
    Selector::parse(s)
        .map(Some)
        .map_err(|e| err(format!("the {what} selector “{s}” isn't valid CSS: {e}")))
}

fn attribute(a: &str, what: &str) -> Result<(), ScrapeError> {
    let a = a.trim();
    let ok = a.len() <= 64
        && a.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | ':' | '.'));
    if ok {
        Ok(())
    } else {
        Err(err(format!(
            "the {what} attribute “{a}” isn't an attribute name"
        )))
    }
}

fn selectors(cfg: &ScrapeConfig) -> Result<Selectors, ScrapeError> {
    for (a, what) in [
        (&cfg.title_attr, "title"),
        (&cfg.link_attr, "link"),
        (&cfg.description_attr, "description"),
        (&cfg.date_attr, "date"),
    ] {
        attribute(a, what)?;
    }
    let enc = cfg.encoding.trim();
    if !enc.is_empty() && encoding_rs::Encoding::for_label(enc.as_bytes()).is_none() {
        return Err(err(format!("“{enc}” isn't a character encoding")));
    }
    Ok(Selectors {
        item: selector(&cfg.item, "item")?.ok_or_else(|| err("set a selector for the items"))?,
        title: selector(&cfg.title, "title")?,
        link: selector(&cfg.link, "link")?,
        description: selector(&cfg.description, "description")?,
        date: selector(&cfg.date, "date")?,
        content: selector(&cfg.content, "body")?,
    })
}

/// Checks a configuration: valid selectors and attribute names, a known
/// encoding, an item selector.
pub fn validate(cfg: &ScrapeConfig) -> Result<(), ScrapeError> {
    selectors(cfg).map(|_| ())
}

/// The page as text: the configured encoding, else the `Content-Type`
/// charset, else a `<meta charset>` near the top, else UTF-8 (a byte order
/// mark wins over all of them). A `<meta>` that could be read as ASCII
/// can't be right about UTF-16: such a page is read as UTF-8, as browsers
/// do. Also used for full-text pages.
pub(crate) fn decode(body: &[u8], content_type: Option<&str>, label: &str) -> String {
    let declared = (!label.trim().is_empty())
        .then(|| from_label(label))
        .flatten()
        .or_else(|| header_charset(content_type))
        .or_else(|| {
            let head = String::from_utf8_lossy(&body[..body.len().min(4096)]).to_ascii_lowercase();
            let i = head.find("charset=")?;
            let rest = head[i + 8..].trim_start_matches(['"', '\'']);
            let end = rest
                .find(|c: char| !(c.is_ascii_alphanumeric() || c == '-' || c == '_'))
                .unwrap_or(rest.len());
            from_label(&rest[..end]).map(encoding_rs::Encoding::output_encoding)
        })
        .unwrap_or(encoding_rs::UTF_8);
    declared.decode(body).0.into_owned()
}

fn from_label(label: &str) -> Option<&'static encoding_rs::Encoding> {
    encoding_rs::Encoding::for_label(label.trim().as_bytes())
}

/// The encoding a `Content-Type` header names in its `charset`.
pub(crate) fn header_charset(content_type: Option<&str>) -> Option<&'static encoding_rs::Encoding> {
    let ct = content_type?.to_ascii_lowercase();
    let c = ct.split("charset=").nth(1)?;
    from_label(c.split(';').next().unwrap_or(c).trim_matches('"'))
}

/// The address a page's relative links resolve against, as a browser
/// resolves them: its first `<base href>` (itself relative to the page)
/// when that is a web address, else the page's own.
pub(crate) fn document_base(doc: &Html, page: &Url) -> Url {
    static BASE: std::sync::LazyLock<Selector> =
        std::sync::LazyLock::new(|| Selector::parse("base[href]").expect("valid selector"));
    doc.select(&BASE)
        .next()
        .and_then(|b| b.value().attr("href"))
        .and_then(|href| page.join(href.trim()).ok())
        .filter(|u| matches!(u.scheme(), "http" | "https"))
        .unwrap_or_else(|| page.clone())
}

/// The text of the first element matching `sel` inside `item` (or of
/// `item` itself), or its `attr` attribute when one is named.
fn pick(item: ElementRef, sel: &Option<Selector>, attr: &str) -> Option<String> {
    let el = match sel {
        Some(s) => item.select(s).next()?,
        None => item,
    };
    let v = if attr.trim().is_empty() {
        collapse_ws(&el.text().collect::<Vec<_>>().join(" "))
    } else {
        collapse_ws(el.value().attr(attr.trim())?)
    };
    (!v.is_empty()).then_some(v)
}

/// Dates in common formats: RFC 3339, RFC 2822, `2026-01-02 03:04`,
/// `2026-01-02`, `02.01.2026`, `March 5, 2026`… (UTC when no zone is given).
pub fn parse_date(s: &str) -> Option<i64> {
    let s = s.trim();
    if let Ok(d) = DateTime::parse_from_rfc3339(s) {
        return Some(d.timestamp_millis());
    }
    if let Ok(d) = DateTime::parse_from_rfc2822(s) {
        return Some(d.timestamp_millis());
    }
    for f in [
        "%Y-%m-%d %H:%M:%S",
        "%Y-%m-%d %H:%M",
        "%Y-%m-%dT%H:%M:%S",
        "%Y-%m-%dT%H:%M",
        "%Y/%m/%d %H:%M",
    ] {
        if let Ok(d) = NaiveDateTime::parse_from_str(s, f) {
            return Some(Utc.from_utc_datetime(&d).timestamp_millis());
        }
    }
    for f in [
        "%Y-%m-%d",
        "%Y/%m/%d",
        "%d.%m.%Y",
        "%B %d, %Y",
        "%b %d, %Y",
        "%d %B %Y",
        "%d %b %Y",
    ] {
        if let Ok(d) = NaiveDate::parse_from_str(s, f) {
            return Some(
                Utc.from_utc_datetime(&d.and_hms_opt(0, 0, 0)?)
                    .timestamp_millis(),
            );
        }
    }
    None
}

/// Run a configuration over a page. Fails when the configuration is
/// invalid or no item has a title or a link.
pub fn scrape(
    body: &[u8],
    content_type: Option<&str>,
    page_url: &str,
    cfg: &ScrapeConfig,
) -> Result<ParsedFeed, ScrapeError> {
    let sel = selectors(cfg)?;
    let body = &body[..body.len().min(MAX_PAGE_BYTES)];
    let html = decode(body, content_type, &cfg.encoding);
    let doc = Html::parse_document(&html);
    let page = Url::parse(page_url).ok();
    // Links and pictures resolve against the page's `<base href>`.
    let base = page.as_ref().map(|p| document_base(&doc, p));
    let page_title = Selector::parse("title")
        .ok()
        .and_then(|s| doc.select(&s).next())
        .map(|t| collapse_ws(&t.text().collect::<String>()))
        .filter(|t| !t.is_empty())
        .map(|t| truncate(&t, TITLE_CHARS));
    let link_attr = if cfg.link_attr.trim().is_empty() {
        "href"
    } else {
        cfg.link_attr.trim()
    };
    let now = Utc::now().timestamp_millis();
    let mut entries: Vec<ParsedEntry> = vec![];
    for item in doc.select(&sel.item).take(MAX_ITEMS) {
        let title = pick(item, &sel.title, &cfg.title_attr).map(|t| truncate(&t, TITLE_CHARS));
        // Web addresses only: `javascript:` and the like are dropped.
        let url = pick(item, &sel.link, link_attr).and_then(|l| resolve(&l, base.as_ref()));
        let content_html = sel
            .content
            .as_ref()
            .and_then(|s| item.select(s).next())
            .map(|el| sanitize_html(&el.inner_html(), base.as_ref()))
            .filter(|h| !h.trim().is_empty());
        let description = if sel.description.is_some() || !cfg.description_attr.trim().is_empty() {
            pick(item, &sel.description, &cfg.description_attr)
        } else {
            content_html.as_deref().map(html_to_text)
        }
        .filter(|d| !d.is_empty())
        .map(|d| truncate(&d, DESCRIPTION_CHARS));
        let published_at = if sel.date.is_some() || !cfg.date_attr.trim().is_empty() {
            pick(item, &sel.date, &cfg.date_attr)
                .and_then(|d| parse_date(&d))
                // Bad clocks: far-future dates become "now".
                .map(|t| if t > now + 86_400_000 { now } else { t })
        } else {
            None
        };
        if title.is_none() && url.is_none() {
            continue;
        }
        let guid = match (&url, &title) {
            (Some(u), _) => u.clone(),
            (None, Some(t)) => format!("scrape:{t}"),
            (None, None) => continue,
        };
        // The same link twice on a page is one entry.
        if entries.iter().any(|e| e.guid == guid) {
            continue;
        }
        let media = content_html
            .as_deref()
            .map(|h| {
                extract_images(h, MAX_INLINE_IMAGES)
                    .into_iter()
                    .map(Media::image)
                    .collect()
            })
            .unwrap_or_default();
        entries.push(ParsedEntry {
            guid,
            url,
            title,
            description,
            content_html,
            published_at,
            media,
            ..Default::default()
        });
    }
    if entries.is_empty() {
        return Err(err(
            "no items matched; check the item selector (it must match each entry's element) \
             and that each item has a title or a link",
        ));
    }
    Ok(ParsedFeed {
        title: page_title,
        site_url: page.map(|p| p.to_string()),
        entries,
        ..Default::default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const PAGE: &str = r#"<html><head><title>Blog news</title></head><body>
        <ul class="posts">
          <li class="post"><a class="t" href="/p/1">First <b>post</b></a><time datetime="2026-01-02T10:00:00Z">Jan 2</time><p class="sum">Hello <i>there</i></p>
            <div class="body"><p onclick="x()">Body <script>alert(1)</script><img src="/a.png"></p></div></li>
          <li class="post"><a class="t" href="https://other.test/2">Second</a><span class="d">2026-01-01</span></li>
          <li class="post"><a class="t" href="javascript:alert(1)">Third</a></li>
          <li class="post"><span>no link or title selector match</span></li>
        </ul></body></html>"#;

    fn cfg() -> ScrapeConfig {
        ScrapeConfig {
            item: "li.post".into(),
            title: "a.t".into(),
            link: "a.t".into(),
            description: "p.sum".into(),
            date: "time".into(),
            date_attr: "datetime".into(),
            content: ".body".into(),
            ..Default::default()
        }
    }

    #[test]
    fn scrapes_items() {
        let f = scrape(
            PAGE.as_bytes(),
            Some("text/html"),
            "https://blog.test/news",
            &cfg(),
        )
        .unwrap();
        assert_eq!(f.title.as_deref(), Some("Blog news"));
        assert_eq!(f.site_url.as_deref(), Some("https://blog.test/news"));
        assert_eq!(
            f.entries.len(),
            3,
            "items without a title or a link are skipped"
        );
        let a = &f.entries[0];
        assert_eq!(a.title.as_deref(), Some("First post"));
        assert_eq!(a.url.as_deref(), Some("https://blog.test/p/1"));
        assert_eq!(a.guid, "https://blog.test/p/1");
        assert_eq!(a.description.as_deref(), Some("Hello there"));
        assert_eq!(a.published_at, Some(1_767_348_000_000));
        let body = a.content_html.as_deref().unwrap();
        assert!(
            !body.contains("script") && !body.contains("onclick"),
            "{body}"
        );
        assert_eq!(a.media[0].url, "https://blog.test/a.png");
        assert_eq!(f.entries[1].url.as_deref(), Some("https://other.test/2"));
        assert_eq!(
            f.entries[1].published_at, None,
            "the date selector doesn't match the second item"
        );
        let third = &f.entries[2];
        assert_eq!(third.url, None, "javascript: links are dropped");
        assert_eq!(third.guid, "scrape:Third");
    }

    #[test]
    fn errors_are_helpful() {
        let bad = ScrapeConfig {
            item: "li[".into(),
            ..Default::default()
        };
        assert!(validate(&bad).unwrap_err().0.contains("isn't valid CSS"));
        assert!(
            validate(&ScrapeConfig::default())
                .unwrap_err()
                .0
                .contains("selector for the items")
        );
        let attr = ScrapeConfig {
            item: "li".into(),
            date_attr: "x onload=y".into(),
            ..Default::default()
        };
        assert!(validate(&attr).is_err());
        let enc = ScrapeConfig {
            item: "li".into(),
            encoding: "klingon".into(),
            ..Default::default()
        };
        assert!(validate(&enc).is_err());
        let long = ScrapeConfig {
            item: "li ".repeat(200),
            ..Default::default()
        };
        assert!(validate(&long).unwrap_err().0.contains("too long"));
        let none = ScrapeConfig {
            item: "article".into(),
            ..Default::default()
        };
        assert!(
            scrape(PAGE.as_bytes(), None, "https://x.test", &none)
                .unwrap_err()
                .0
                .contains("no items")
        );
    }

    #[test]
    fn links_resolve_against_the_pages_base() {
        let page = r#"<html><head><base href="/blog/"></head><body>
            <li><a href="posts/1">One</a><div class="b"><img src="img/1.png"></div></li>
            <li><a href="/top">Two</a></li></body></html>"#;
        let c = ScrapeConfig {
            item: "li".into(),
            title: "a".into(),
            link: "a".into(),
            content: ".b".into(),
            ..Default::default()
        };
        let f = scrape(page.as_bytes(), None, "https://x.test/news/today", &c).unwrap();
        assert_eq!(
            f.entries[0].url.as_deref(),
            Some("https://x.test/blog/posts/1")
        );
        assert_eq!(f.entries[0].media[0].url, "https://x.test/blog/img/1.png");
        assert_eq!(f.entries[1].url.as_deref(), Some("https://x.test/top"));
        assert_eq!(
            f.site_url.as_deref(),
            Some("https://x.test/news/today"),
            "the site is still the page"
        );
        // A base that isn't a web address is ignored.
        let bad = page.replace("/blog/", "javascript:alert(1)");
        let f = scrape(bad.as_bytes(), None, "https://x.test/news/today", &c).unwrap();
        assert_eq!(
            f.entries[0].url.as_deref(),
            Some("https://x.test/news/posts/1")
        );
    }

    #[test]
    fn caps_items_and_dedupes_links() {
        let page = format!(
            "<ul>{}<li><a href='/1'>dup</a></li></ul>",
            (0..150)
                .map(|n| format!("<li><a href='/{n}'>Item {n}</a></li>"))
                .collect::<String>()
        );
        let c = ScrapeConfig {
            item: "li".into(),
            title: "a".into(),
            link: "a".into(),
            ..Default::default()
        };
        let f = scrape(page.as_bytes(), None, "https://x.test/", &c).unwrap();
        assert_eq!(f.entries.len(), MAX_ITEMS);
    }

    #[test]
    fn decodes_declared_charsets() {
        let (bytes, _, _) = encoding_rs::SHIFT_JIS
            .encode("<li class='post'><a class='t' href='/a'>日本語</a></li>");
        let f = scrape(
            &bytes,
            Some("text/html; charset=shift_jis"),
            "https://x.test",
            &cfg(),
        )
        .unwrap();
        assert_eq!(f.entries[0].title.as_deref(), Some("日本語"));
        // A `<meta>` saying UTF-16 on a page it was read from as ASCII.
        let page = "<meta charset=\"utf-16\"><li class='post'><a class='t' href='/a'>Café</a></li>";
        let f = scrape(page.as_bytes(), None, "https://x.test", &cfg()).unwrap();
        assert_eq!(f.entries[0].title.as_deref(), Some("Café"));
        assert_eq!(parse_date("March 5, 2026"), Some(1_772_668_800_000));
        assert_eq!(parse_date("05.03.2026"), Some(1_772_668_800_000));
        assert_eq!(parse_date("soon"), None);
    }

    #[test]
    fn trimmed_configs_compare_equal() {
        let a = ScrapeConfig {
            item: " li ".into(),
            encoding: "UTF-8".into(),
            ..Default::default()
        };
        let b = ScrapeConfig {
            item: "li".into(),
            encoding: "utf-8".into(),
            ..Default::default()
        };
        assert_eq!(a.trimmed(), b.trimmed());
    }
}
