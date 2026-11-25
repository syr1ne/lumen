//! Feed auto-discovery from any URL.

use std::sync::LazyLock;

use reqwest::Client;
use scraper::{Html, Selector};
use serde::Serialize;
use url::Url;

use crate::{
    fetch::{FetchOutcome, fetch},
    parse::{looks_like_feed, resolve},
};

static SELECT_ALT: LazyLock<Selector> = LazyLock::new(|| {
    Selector::parse(r#"link[rel~="alternate"][href], link[rel~="feed"][href]"#).unwrap()
});
static SELECT_TITLE: LazyLock<Selector> = LazyLock::new(|| Selector::parse("title").unwrap());

const FEED_TYPES: &[&str] = &[
    "application/rss+xml",
    "application/atom+xml",
    "application/feed+json",
    "application/json",
    "application/rdf+xml",
    "application/xml",
    "text/xml",
];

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

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct Candidate {
    pub url: String,
    pub title: Option<String>,
}

/// Find feeds for `input`. If it is itself a feed, returns just that.
pub async fn discover(client: &Client, input: &str) -> anyhow::Result<Vec<Candidate>> {
    let url = normalize_input(input)?;
    let FetchOutcome::Fetched(page) = fetch(client, url.as_str(), None, None).await? else {
        return Ok(vec![]);
    };
    if looks_like_feed(&page.body) {
        return Ok(vec![Candidate {
            url: page.final_url,
            title: None,
        }]);
    }
    let base = Url::parse(&page.final_url)?;
    let html = String::from_utf8_lossy(&page.body).into_owned();
    let (mut found, page_title) = links_in_html(&html, &base);
    if found.is_empty() {
        found = probe_common_paths(client, &base).await;
    }
    for c in &mut found {
        if c.title.is_none() {
            c.title.clone_from(&page_title);
        }
    }
    Ok(found)
}

/// Accept bare domains ("example.com") as well as full URLs.
pub fn normalize_input(input: &str) -> anyhow::Result<Url> {
    let s = input.trim();
    let s = s
        .strip_prefix("feed:")
        .map(|r| r.trim_start_matches("//"))
        .unwrap_or(s);
    let with_scheme = if s.contains("://") {
        s.to_string()
    } else {
        format!("https://{s}")
    };
    let u = Url::parse(&with_scheme)?;
    anyhow::ensure!(
        matches!(u.scheme(), "http" | "https"),
        "only http(s) URLs are supported"
    );
    Ok(u)
}

fn links_in_html(html: &str, base: &Url) -> (Vec<Candidate>, Option<String>) {
    let doc = Html::parse_document(html);
    let title = doc
        .select(&SELECT_TITLE)
        .next()
        .map(|t| crate::sanitize::collapse_ws(&t.text().collect::<String>()))
        .filter(|t| !t.is_empty());
    let mut out: Vec<Candidate> = vec![];
    for el in doc.select(&SELECT_ALT) {
        let v = el.value();
        let ty = v.attr("type").unwrap_or("").to_ascii_lowercase();
        if !FEED_TYPES.iter().any(|t| ty.starts_with(t)) {
            continue;
        }
        // Skip comment feeds when the page also has a main feed.
        let Some(href) = v.attr("href").and_then(|h| resolve(h, Some(base))) else {
            continue;
        };
        if out.iter().any(|c| c.url == href) {
            continue;
        }
        out.push(Candidate {
            url: href,
            title: v.attr("title").map(String::from),
        });
    }
    (out, title)
}

async fn probe_common_paths(client: &Client, base: &Url) -> Vec<Candidate> {
    let probes = COMMON_PATHS
        .iter()
        .filter_map(|p| base.join(p).ok())
        .map(|u| async move {
            match fetch(client, u.as_str(), None, None).await {
                Ok(FetchOutcome::Fetched(f)) if looks_like_feed(&f.body) => Some(f.final_url),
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
