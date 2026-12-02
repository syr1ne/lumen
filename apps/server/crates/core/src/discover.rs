//! Feed auto-discovery: from a page's `<link rel="alternate">` tags, or by
//! probing common feed paths when the page has none.

use std::sync::LazyLock;

use scraper::{Html, Selector};
use serde::{Deserialize, Serialize};
use url::Url;

use crate::{
    fetch::{FetchError, FetchOutcome, Fetcher, Validators},
    parse::{looks_like_feed, resolve},
    sanitize::collapse_ws,
};

static SELECT_ALT: LazyLock<Selector> = LazyLock::new(|| {
    Selector::parse(r#"link[rel~="alternate"][href], link[rel~="feed"][href]"#).unwrap()
});
static SELECT_TITLE: LazyLock<Selector> = LazyLock::new(|| Selector::parse("title").unwrap());

/// `type` attributes of `<link>` tags that point at feeds.
const FEED_TYPES: &[&str] = &[
    "application/rss+xml",
    "application/atom+xml",
    "application/feed+json",
    "application/json",
    "application/rdf+xml",
    "application/xml",
    "text/xml",
];

/// Paths tried when a page links no feed.
const COMMON_PATHS: &[&str] = &[
    "/feed",
    "/rss",
    "/rss.xml",
    "/atom.xml",
    "/feed.xml",
    "/index.xml",
    "/feed.json",
    "/feed/atom",
    "/?feed=rss2",
    "/blog/feed",
    "/blog/rss.xml",
];

/// A feed found by discovery.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Candidate {
    /// The feed's address (a URL, or an `rsshub://` route).
    pub url: String,
    /// The link's title, else the page's title.
    pub title: Option<String>,
}

/// Why discovery failed.
#[derive(Debug, thiserror::Error)]
pub enum DiscoverError {
    /// The input isn't a usable http(s) address.
    #[error("{0}")]
    InvalidInput(String),
    /// The page couldn't be fetched.
    #[error(transparent)]
    Fetch(#[from] FetchError),
}

/// Find feeds for `input` (a page or feed address). If it is itself a feed,
/// returns just that.
pub async fn discover(fetcher: &Fetcher, input: &str) -> Result<Vec<Candidate>, DiscoverError> {
    let url = normalize_input(input)?;
    let FetchOutcome::Fetched(page) = fetcher.fetch(url.as_str(), &Validators::default()).await?
    else {
        return Ok(vec![]);
    };
    if looks_like_feed(&page.body) {
        return Ok(vec![Candidate {
            url: page.final_url,
            title: None,
        }]);
    }
    let base =
        Url::parse(&page.final_url).map_err(|e| DiscoverError::InvalidInput(e.to_string()))?;
    // Parsing a large page is CPU-heavy: off the async workers. The page is
    // read in its own charset (header, then `<meta>`), so the titles of a
    // Shift_JIS or GBK page aren't garbled.
    let body = page.body.clone();
    let content_type = page.content_type.clone();
    let page_base = base.clone();
    let (mut found, page_title) = tokio::task::spawn_blocking(move || {
        let html = crate::scrape::decode(&body, content_type.as_deref(), "");
        links_in_html(&html, &page_base)
    })
    .await
    .unwrap_or_default();
    if found.is_empty() {
        found = probe_common_paths(fetcher, &base).await;
    }
    for c in &mut found {
        if c.title.is_none() {
            c.title.clone_from(&page_title);
        }
    }
    Ok(found)
}

/// Accept bare domains (`example.com`) and `feed:` addresses as well as full
/// URLs; only http(s) is allowed.
pub fn normalize_input(input: &str) -> Result<Url, DiscoverError> {
    let s = input.trim();
    let s = s
        .strip_prefix("feed:")
        .map(|r| r.trim_start_matches("//"))
        .unwrap_or(s);
    let with_scheme = assume_https(s);
    let u = Url::parse(&with_scheme)
        .map_err(|e| DiscoverError::InvalidInput(format!("that isn't a valid address ({e})")))?;
    if !matches!(u.scheme(), "http" | "https") {
        return Err(DiscoverError::InvalidInput(
            "only http(s) URLs are supported".into(),
        ));
    }
    Ok(u)
}

/// Feed links in a page (relative to its `<base href>`), and the page's
/// title.
fn links_in_html(html: &str, page: &Url) -> (Vec<Candidate>, Option<String>) {
    let doc = Html::parse_document(html);
    let base = &crate::scrape::document_base(&doc, page);
    let title = doc
        .select(&SELECT_TITLE)
        .next()
        .map(|t| collapse_ws(&t.text().collect::<String>()))
        .filter(|t| !t.is_empty());
    let mut out: Vec<Candidate> = vec![];
    for el in doc.select(&SELECT_ALT) {
        let v = el.value();
        let ty = v.attr("type").unwrap_or("").to_ascii_lowercase();
        if !FEED_TYPES.iter().any(|t| ty.starts_with(t)) {
            continue;
        }
        let Some(href) = v.attr("href").and_then(|h| resolve(h, Some(base))) else {
            continue;
        };
        if out.iter().any(|c| c.url == href) {
            continue;
        }
        out.push(Candidate {
            url: href,
            // A blank `title=""` leaves the page's title to name it.
            title: v.attr("title").map(collapse_ws).filter(|t| !t.is_empty()),
        });
    }
    (out, title)
}

/// Bytes of each probe read: [`looks_like_feed`] looks at the first 2 KB.
const PROBE_BYTES: usize = 4096;

/// Try [`COMMON_PATHS`] on the page's site, in parallel, reading only the
/// start of each answer.
async fn probe_common_paths(fetcher: &Fetcher, base: &Url) -> Vec<Candidate> {
    let probes = COMMON_PATHS
        .iter()
        .filter_map(|p| base.join(p).ok())
        .map(|u| async move {
            match fetcher.sniff(u.as_str(), PROBE_BYTES).await {
                Ok(f) if looks_like_feed(&f.body) => Some(f.final_url),
                _ => None,
            }
        });
    let mut out: Vec<Candidate> = vec![];
    for url in futures::future::join_all(probes)
        .await
        .into_iter()
        .flatten()
    {
        if !out.iter().any(|c| c.url == url) {
            out.push(Candidate { url, title: None });
        }
    }
    out
}

/// An address someone typed, with `https://` added when it names no scheme.
pub fn assume_https(input: &str) -> String {
    if input.contains("://") {
        input.to_owned()
    } else {
        format!("https://{input}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_alternate_links() {
        let base = Url::parse("https://site.test/blog/").unwrap();
        let html = r#"<html><head><title> My  Blog </title>
            <link rel="alternate" type="application/rss+xml" title="RSS" href="/feed.xml">
            <link rel="alternate" type="application/atom+xml" href="atom.xml">
            <link rel="alternate" type="text/html" href="/other">
            <link rel="stylesheet" href="/s.css"></head></html>"#;
        let (c, title) = links_in_html(html, &base);
        assert_eq!(title.as_deref(), Some("My Blog"));
        assert_eq!(c.len(), 2);
        assert_eq!(c[0].url, "https://site.test/feed.xml");
        assert_eq!(c[1].url, "https://site.test/blog/atom.xml");
    }

    #[test]
    fn links_resolve_against_the_pages_base() {
        let page = Url::parse("https://site.test/blog/post").unwrap();
        let html = r#"<head><base href="https://cdn.test/feeds/">
            <link rel="alternate" type="application/rss+xml" href="rss.xml"></head>"#;
        let (c, _) = links_in_html(html, &page);
        assert_eq!(c[0].url, "https://cdn.test/feeds/rss.xml");
    }

    #[test]
    fn blank_link_titles_are_no_titles() {
        let base = Url::parse("https://site.test/").unwrap();
        let html = r#"<title>Blog</title>
            <link rel="alternate" type="application/rss+xml" title="  " href="/rss">
            <link rel="alternate" type="application/atom+xml" title=" Atom
              feed " href="/atom">"#;
        let (c, _) = links_in_html(html, &base);
        assert_eq!(c[0].title, None, "the page's title names it");
        assert_eq!(c[1].title.as_deref(), Some("Atom feed"));
    }

    #[test]
    fn normalizes_input() {
        assert_eq!(
            normalize_input("example.com").unwrap().as_str(),
            "https://example.com/"
        );
        assert_eq!(
            normalize_input("feed://example.com/rss").unwrap().as_str(),
            "https://example.com/rss"
        );
        assert!(normalize_input("file:///etc/passwd").is_err());
    }
}
