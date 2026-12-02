//! Full-text ("readability") extraction: keep the article body of a web
//! page. Ported from legacy `crates/core/src/fulltext.rs`. The caller fetches
//! the page through the [`Fetcher`](crate::Fetcher) and sanitises the result.

use std::time::Duration;

use crate::{FetchError, Fetcher, sanitize::sanitize_html};

/// Shorter results usually mean extraction failed (a paywall, an app shell).
const MIN_ARTICLE_CHARS: usize = 140;

/// When the page's `<article>` holds this much more paragraph text than
/// readability kept, readability picked one block of a split-up article
/// (news sites interleave text and picture blocks) and the container wins.
const CONTAINER_WINS_RATIO: f64 = 1.4;

/// The container also wins when it holds about the same text as readability
/// kept and more than twice the pictures (readability cleaned them away).
const SAME_TEXT_RATIO: f64 = 0.85;

/// Elements that are never part of an article body.
const CHROME: &str = "script, style, noscript, template, nav, aside, footer, form, button, \
                      dialog, [hidden], [aria-hidden=\"true\"], [role=\"navigation\"], \
                      [role=\"complementary\"]";

/// Lazy-loading attributes that carry the real image URL.
const LAZY_SRC: [&str; 4] = ["data-src", "data-lazy-src", "data-original", "data-url"];

/// Runs readability over `html` from `url` and returns the article body,
/// sanitised, or `None` when no article was found. CPU-bound: call it from a
/// blocking task.
pub fn extract(html: &str, url: &str) -> Option<String> {
    let readable = dom_smoothie::Readability::new(html, Some(url), None)
        .ok()
        .and_then(|mut r| r.parse().ok())
        .map(|a| (a.content.to_string(), a.length));
    let container = article_container(html);
    let content = match (readable, container) {
        (Some((body, len)), Some(c)) if c.text >= MIN_ARTICLE_CHARS && c.beats(&body, len) => {
            c.html
        }
        (Some((body, len)), _) if len >= MIN_ARTICLE_CHARS => body,
        (None, Some(c)) if c.text >= MIN_ARTICLE_CHARS => c.html,
        _ => return None,
    };
    let base = url::Url::parse(url).ok();
    Some(sanitize_html(&content, base.as_ref()))
}

/// The page's own article element, cleaned up.
struct Container {
    html: String,
    /// Characters of paragraph text.
    text: usize,
    images: usize,
}

impl Container {
    /// Whether the container is a better article than readability's `body`
    /// (`len` characters of text): readability kept one block of an article
    /// split into many, or kept the text but cleaned the pictures away.
    fn beats(&self, body: &str, len: usize) -> bool {
        let (text, len) = (self.text as f64, len as f64);
        text > len * CONTAINER_WINS_RATIO
            || (self.images > body.matches("<img").count() * 2
                && text >= len * SAME_TEXT_RATIO
                && text <= len * CONTAINER_WINS_RATIO)
    }
}

/// The page's main `<article>` (or `articleBody`) with navigation, link
/// lists and lazy-image placeholders cleaned up. `None` when the page marks
/// no article.
fn article_container(html: &str) -> Option<Container> {
    let doc = dom_query::Document::from(html);
    doc.select(CHROME).remove();
    // Lists of links (related stories, topics, share bars) aren't the article.
    for block in doc.select("ul, ol, section, div").iter() {
        let text = block.text().split_whitespace().map(str::len).sum::<usize>();
        let links = block
            .select("a")
            .text()
            .split_whitespace()
            .map(str::len)
            .sum::<usize>();
        if text > 0 && block.select("p").length() < 3 && links * 2 > text {
            block.remove();
        }
    }
    let best = doc
        .select("article, [itemprop=\"articleBody\"]")
        .iter()
        .map(|c| (paragraph_chars(&c), c))
        .max_by_key(|(chars, _)| *chars)?;
    let (chars, container) = best;
    // The reader shows the title already.
    container.select("h1").remove();
    for img in container.select("img").iter() {
        let src = img.attr("src").map(|s| s.to_string()).unwrap_or_default();
        if (src.is_empty() || src.starts_with("data:"))
            && let Some(real) = LAZY_SRC.iter().find_map(|a| img.attr(a))
        {
            img.set_attr("src", &real);
        }
    }
    Some(Container {
        html: container.inner_html().to_string(),
        text: chars,
        images: container.select("img").length(),
    })
}

/// Characters of paragraph text (whitespace collapsed) under `node`.
fn paragraph_chars(node: &dom_query::Selection) -> usize {
    node.select("p")
        .iter()
        .map(|p| {
            let text = p.text();
            text.split_whitespace().map(|w| w.len() + 1).sum::<usize>()
        })
        .sum()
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
    // In the page's own charset (header, then `<meta>`), not as UTF-8:
    // the result is stored on the shared entry.
    let html = crate::scrape::decode(&page.body, page.content_type.as_deref(), "");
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

    /// News sites (the BBC) split an article into text and picture blocks;
    /// readability alone kept the largest text block and no pictures.
    fn split_article(lazy: bool) -> String {
        let block = |n: usize, words: usize| {
            format!(
                "<div class=\"wrap\"><div class=\"spacer\"><div data-block=\"text\">{}</div></div></div>",
                (0..n)
                    .map(|i| format!(
                        "<p>Paragraph {i} of a block. {}</p>",
                        "Plenty of words here. ".repeat(words)
                    ))
                    .collect::<String>()
            )
        };
        let picture = |i: usize| {
            let img = if lazy {
                format!(
                    "<img src=\"data:image/gif;base64,R0lGOD\" data-src=\"/pic{i}.jpg\" alt=\"Picture {i}\">"
                )
            } else {
                format!(
                    "<picture><source srcset=\"/pic{i}.webp 800w\" type=\"image/webp\"><img src=\"/pic{i}.jpg\" alt=\"Picture {i}\"></picture>"
                )
            };
            format!(
                "<div class=\"wrap-img\"><div class=\"spacer\"><figure>{img}<figcaption>Caption {i}</figcaption></figure></div></div>"
            )
        };
        format!(
            "<html><head><title>News</title></head><body><nav><a href=\"/\">Home</a></nav>\
             <article><div class=\"stack\"><header><h1>News</h1></header>{}{}{}{}{}{}\
             <div class=\"wrap\"><ul><li><a href=\"/a\">Related story one</a></li><li><a href=\"/b\">Related story two</a></li></ul></div>\
             </div></article><footer>Copyright</footer></body></html>",
            picture(0),
            block(2, 6),
            picture(1),
            block(8, 6),
            picture(2),
            block(3, 6),
        )
    }

    #[test]
    fn keeps_every_block_and_picture_of_a_split_article() {
        let out = extract(&split_article(false), "https://news.example/story").unwrap();
        for i in 0..3 {
            assert!(
                out.contains(&format!("https://news.example/pic{i}.jpg")),
                "picture {i}: {out}"
            );
            assert!(out.contains(&format!("Caption {i}")), "caption {i}");
        }
        assert_eq!(out.matches("of a block").count(), 13, "{out}");
        assert!(
            !out.contains("Related story"),
            "link lists are left out: {out}"
        );
        assert!(!out.contains("Home") && !out.contains("Copyright"));
        assert!(!out.contains("<h1"), "the title is shown by the reader");
    }

    #[test]
    fn lazy_images_get_their_real_address() {
        let out = extract(&split_article(true), "https://news.example/story").unwrap();
        for i in 0..3 {
            assert!(
                out.contains(&format!("src=\"https://news.example/pic{i}.jpg\"")),
                "picture {i}: {out}"
            );
        }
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
