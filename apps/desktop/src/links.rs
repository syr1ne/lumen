//! Deep links (ported from legacy `crates/desktop/src/links.rs`):
//! `lumen://subscribe?url=…`, `lumen://entry/{id}`, and `feed:` URLs
//! (`feed://example.com/rss`, `feed:https://example.com/rss`). They reach
//! the page as `lumen://deeplink` events; the page decides what to do.

use serde::Serialize;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum DeepLink {
    Subscribe { url: String },
    Entry { id: i64 },
}

fn web_url(s: &str) -> Option<String> {
    let u = url::Url::parse(s).ok()?;
    matches!(u.scheme(), "http" | "https").then(|| u.to_string())
}

pub fn parse(u: &url::Url) -> Option<DeepLink> {
    match u.scheme() {
        "feed" => {
            let rest = u.as_str().strip_prefix("feed:")?;
            let rest = rest.strip_prefix("//").unwrap_or(rest);
            let target = if rest.starts_with("http://") || rest.starts_with("https://") {
                rest.to_owned()
            } else {
                format!("https://{rest}")
            };
            web_url(&target).map(|url| DeepLink::Subscribe { url })
        }
        "lumen" => match u.host_str()? {
            "subscribe" => u
                .query_pairs()
                .find(|(k, _)| k == "url")
                .and_then(|(_, v)| web_url(&v))
                .map(|url| DeepLink::Subscribe { url }),
            "entry" => u
                .path_segments()?
                .find(|s| !s.is_empty())?
                .parse()
                .ok()
                .filter(|id: &i64| *id > 0)
                .map(|id| DeepLink::Entry { id }),
            _ => None,
        },
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(s: &str) -> Option<DeepLink> {
        parse(&url::Url::parse(s).unwrap())
    }

    #[test]
    fn parses_links() {
        let sub = |u: &str| Some(DeepLink::Subscribe { url: u.into() });
        assert_eq!(
            p("lumen://subscribe?url=https%3A%2F%2Fblog.example.com%2Ffeed.xml"),
            sub("https://blog.example.com/feed.xml")
        );
        assert_eq!(p("lumen://entry/42"), Some(DeepLink::Entry { id: 42 }));
        assert_eq!(p("feed://example.com/rss"), sub("https://example.com/rss"));
        assert_eq!(
            p("feed:https://example.com/a.xml"),
            sub("https://example.com/a.xml")
        );
        assert_eq!(p("lumen://subscribe?url=javascript:alert(1)"), None);
        assert_eq!(p("lumen://subscribe?url=file:///etc/passwd"), None);
        assert_eq!(p("lumen://entry/abc"), None);
        assert_eq!(p("lumen://entry/-1"), None);
        assert_eq!(p("lumen://nope"), None);
    }
}
