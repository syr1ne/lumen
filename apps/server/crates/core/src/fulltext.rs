//! Full-text ("readability") extraction: keep the article body of a web
//! page. Ported from legacy `crates/core/src/fulltext.rs`. The caller fetches
//! the page through the [`Fetcher`](crate::Fetcher) and sanitises the result.

use std::time::Duration;

use crate::{FetchError, Fetcher, sanitize::sanitize_html};

/// Shorter results usually mean extraction failed (a paywall, an app shell).
const MIN_ARTICLE_CHARS: usize = 140;

/// Runs readability over `html` from `url` and returns the article body,
/// sanitised, or `None` when no article was found. CPU-bound: call it from a
/// blocking task.
pub fn extract(html: &str, url: &str) -> Option<String> {
    let mut readability = dom_smoothie::Readability::new(html, Some(url), None).ok()?;
    let article = readability.parse().ok()?;
    if article.length < MIN_ARTICLE_CHARS {
        return None;
    }
    let base = url::Url::parse(url).ok();
    Some(sanitize_html(&article.content, base.as_ref()))
}

/// Fetches `url` through the SSRF-guarded fetcher (at most `max_bytes`,
/// within `timeout`) and extracts its article. `Ok(None)` when the page has
/// no article.
pub async fn fetch_article(
    fetcher: &Fetcher,
    url: &str,
    max_bytes: usize,
    timeout: Duration,
) -> Result<Option<String>, FetchError> {
    let page = fetcher.get(url, max_bytes, Some(timeout)).await?;
    let html = String::from_utf8_lossy(&page.body).into_owned();
    let base = page.final_url.clone();
    Ok(tokio::task::spawn_blocking(move || extract(&html, &base))
        .await
        .ok()
        .flatten())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_the_article_and_drops_the_chrome() {
        let paragraph = "Feeds are a simple way to follow many sites without visiting each one. ";
        let html = format!(
            "<html><head><title>Post</title></head><body>\
             <nav><a href=\"/\">Home</a><a href=\"/about\">About</a></nav>\
             <article><h1>Post</h1><p>{}</p><p>{}</p><img src=\"/pic.png\" onerror=\"x()\"></article>\
             <footer>Copyright</footer><script>track()</script></body></html>",
            paragraph.repeat(4),
            paragraph.repeat(3)
        );
        let out = extract(&html, "https://blog.example.com/post").unwrap();
        assert!(out.contains("simple way to follow"));
        assert!(!out.contains("track()"));
        assert!(!out.contains("onerror"));
        assert!(out.contains("https://blog.example.com/pic.png"), "{out}");
    }

    #[test]
    fn short_pages_are_not_articles() {
        assert_eq!(
            extract(
                "<html><body><p>Sign in.</p></body></html>",
                "https://x.example/"
            ),
            None
        );
    }
}
