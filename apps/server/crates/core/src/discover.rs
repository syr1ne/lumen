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
    "application/rdf+xml",
];

/// `type`s some sites give their feed links that other links have too
/// (every WordPress page links its REST API as `application/json`): such a
/// link is offered only when its address answers with a feed. So is a
/// `rel="feed"` link without a type.
const MAYBE_FEED_TYPES: &[&str] = &["application/json", "application/xml", "text/xml"];

/// Unsure links checked on one page at most.
const MAX_UNSURE_LINKS: usize = 4;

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
    let (links, page_title) = tokio::task::spawn_blocking(move || {
        let html = crate::scrape::decode(&body, content_type.as_deref(), "");
        links_in_html(&html, &page_base)
    })
    .await
    .unwrap_or_default();
    let mut found = confirm_links(fetcher, links).await;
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
    let with_scheme = assume_https(without_feed_scheme(input));
    let u = Url::parse(&with_scheme)
        .map_err(|e| DiscoverError::InvalidInput(format!("that isn't a valid address ({e})")))?;
    if !matches!(u.scheme(), "http" | "https") {
        return Err(DiscoverError::InvalidInput(
            "only http(s) URLs are supported".into(),
        ));
    }
    Ok(u)
}

/// `input` (trimmed) without the `feed:` pseudo-scheme some sites and
/// readers put before feed addresses: `feed://example.com/rss` and
/// `feed:https://example.com/rss` are `example.com/rss` and
/// `https://example.com/rss`.
pub fn without_feed_scheme(input: &str) -> &str {
    let s = input.trim();
    s.strip_prefix("feed:")
        .map(|r| r.trim_start_matches("//"))
        .unwrap_or(s)
}

/// A feed link found in a page; `unsure` when its type doesn't say it is a
/// feed ([`MAYBE_FEED_TYPES`]).
#[derive(Debug)]
struct FeedLink {
    candidate: Candidate,
    unsure: bool,
}

/// Feed links in a page (relative to its `<base href>`), and the page's
/// title.
fn links_in_html(html: &str, page: &Url) -> (Vec<FeedLink>, Option<String>) {
    let doc = Html::parse_document(html);
    let base = &crate::scrape::document_base(&doc, page);
    let title = doc
        .select(&SELECT_TITLE)
        .next()
        .map(|t| collapse_ws(&t.text().collect::<String>()))
        .filter(|t| !t.is_empty());
    let mut out: Vec<FeedLink> = vec![];
    for el in doc.select(&SELECT_ALT) {
        let v = el.value();
        // The type exactly, parameters aside: `application/json+oembed` and
        // `text/xml+oembed` are embeds, not feeds.
        let ty = v.attr("type").unwrap_or("").split(';').next().unwrap_or("");
        let ty = ty.trim().to_ascii_lowercase();
        let rel_feed = v.attr("rel").is_some_and(|r| {
            r.split_ascii_whitespace()
                .any(|r| r.eq_ignore_ascii_case("feed"))
        });
        let unsure = MAYBE_FEED_TYPES.contains(&ty.as_str()) || (ty.is_empty() && rel_feed);
        if !unsure && !FEED_TYPES.contains(&ty.as_str()) {
            continue;
        }
        let Some(href) = v.attr("href").and_then(|h| resolve(h, Some(base))) else {
            continue;
        };
        if out.iter().any(|l| l.candidate.url == href) {
            continue;
        }
        out.push(FeedLink {
            candidate: Candidate {
                url: href,
                // A blank `title=""` leaves the page's title to name it.
                title: v.attr("title").map(collapse_ws).filter(|t| !t.is_empty()),
            },
            unsure,
        });
    }
    (out, title)
}

/// The page's feed links, unsure ones only when their address answers with
/// a feed (the first [`MAX_UNSURE_LINKS`] of them, each read for its first
/// [`PROBE_BYTES`], all at once).
async fn confirm_links(fetcher: &Fetcher, links: Vec<FeedLink>) -> Vec<Candidate> {
    let mut unsure = 0;
    let checks: Vec<_> = links
        .into_iter()
        .filter(|l| {
            unsure += usize::from(l.unsure);
            !l.unsure || unsure <= MAX_UNSURE_LINKS
        })
        .map(|l| async move {
            if !l.unsure {
                return Some(l.candidate);
            }
            match fetcher.sniff(&l.candidate.url, PROBE_BYTES).await {
                Ok(f) if looks_like_feed(&f.body) => Some(l.candidate),
                _ => None,
            }
        })
        .collect();
    futures::future::join_all(checks)
        .await
        .into_iter()
        .flatten()
        .collect()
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
        assert_eq!(c[0].candidate.url, "https://site.test/feed.xml");
        assert_eq!(c[1].candidate.url, "https://site.test/blog/atom.xml");
        assert!(!c[0].unsure && !c[1].unsure);
    }

    /// A WordPress page's REST and oEmbed links aren't feeds; a plain JSON
    /// or XML link, or a `rel="feed"` without a type, may be one.
    #[test]
    fn embeds_are_not_feeds_and_plain_types_are_unsure() {
        let base = Url::parse("https://site.test/post/").unwrap();
        let html = r#"<head>
            <link rel="alternate" type="application/rss+xml; charset=UTF-8" href="/feed/">
            <link rel="alternate" title="JSON" type="application/json" href="/wp-json/wp/v2/posts/2">
            <link rel="alternate" title="oEmbed (JSON)" type="application/json+oembed" href="/wp-json/oembed/1.0/embed">
            <link rel="alternate" title="oEmbed (XML)" type="text/xml+oembed" href="/wp-json/oembed/1.0/embed?format=xml">
            <link rel="alternate" type="TEXT/XML" href="/rss.xml">
            <link rel="alternate" hreflang="fr" href="/fr/">
            <link rel="Feed" href="/updates"></head>"#;
        let (c, _) = links_in_html(html, &base);
        let got: Vec<(&str, bool)> = c
            .iter()
            .map(|l| (l.candidate.url.as_str(), l.unsure))
            .collect();
        assert_eq!(
            got,
            vec![
                ("https://site.test/feed/", false),
                ("https://site.test/wp-json/wp/v2/posts/2", true),
                ("https://site.test/rss.xml", true),
                ("https://site.test/updates", true),
            ]
        );
    }

    #[test]
    fn links_resolve_against_the_pages_base() {
        let page = Url::parse("https://site.test/blog/post").unwrap();
        let html = r#"<head><base href="https://cdn.test/feeds/">
            <link rel="alternate" type="application/rss+xml" href="rss.xml"></head>"#;
        let (c, _) = links_in_html(html, &page);
        assert_eq!(c[0].candidate.url, "https://cdn.test/feeds/rss.xml");
    }

    #[test]
    fn blank_link_titles_are_no_titles() {
        let base = Url::parse("https://site.test/").unwrap();
        let html = r#"<title>Blog</title>
            <link rel="alternate" type="application/rss+xml" title="  " href="/rss">
            <link rel="alternate" type="application/atom+xml" title=" Atom
              feed " href="/atom">"#;
        let (c, _) = links_in_html(html, &base);
        assert_eq!(c[0].candidate.title, None, "the page's title names it");
        assert_eq!(c[1].candidate.title.as_deref(), Some("Atom feed"));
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
