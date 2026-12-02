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

/// Most links kept while the page isn't listening (the oldest go first).
const MAX_PENDING: usize = 32;

/// Deep links on their way to the page. One lock covers both whether the
/// page listens and the links kept for it, so a link that arrives while
/// the page is taking the kept ones lands on one side or the other, never
/// in between. A page that (re)loads stops listening until it asks again
/// (`take_deep_links`): a link emitted to it while it loads would be lost.
#[derive(Debug, Default)]
pub struct Inbox {
    listening: bool,
    pending: Vec<DeepLink>,
}

impl Inbox {
    /// A link arrived: returned to be sent now if the page listens, else
    /// kept for [`Self::take`].
    pub fn arrive(&mut self, link: DeepLink) -> Option<DeepLink> {
        if self.listening {
            return Some(link);
        }
        if self.pending.len() >= MAX_PENDING {
            self.pending.remove(0);
        }
        self.pending.push(link);
        None
    }

    /// The page listens: the links kept for it.
    pub fn take(&mut self) -> Vec<DeepLink> {
        self.listening = true;
        std::mem::take(&mut self.pending)
    }

    /// The page started loading (a reload, switching servers): keep links
    /// until it asks for them.
    pub fn page_loading(&mut self) {
        self.listening = false;
    }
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

    fn entry(id: i64) -> DeepLink {
        DeepLink::Entry { id }
    }

    /// Links are kept until the page asks, then sent straight on; after a
    /// reload they are kept again until the new page asks.
    #[test]
    fn links_wait_for_the_page_again_after_a_reload() {
        let mut inbox = Inbox::default();
        assert_eq!(inbox.arrive(entry(1)), None);
        assert_eq!(inbox.take(), [entry(1)]);
        assert_eq!(inbox.arrive(entry(2)), Some(entry(2)));
        inbox.page_loading();
        assert_eq!(inbox.arrive(entry(3)), None);
        assert_eq!(inbox.take(), [entry(3)]);
        assert!(inbox.take().is_empty());
    }

    #[test]
    fn a_page_that_never_asks_keeps_only_the_latest_links() {
        let mut inbox = Inbox::default();
        for id in 1..=100 {
            assert_eq!(inbox.arrive(entry(id)), None);
        }
        let kept = inbox.take();
        assert_eq!(kept.len(), MAX_PENDING);
        assert_eq!(kept.first(), Some(&entry(100 - MAX_PENDING as i64 + 1)));
        assert_eq!(kept.last(), Some(&entry(100)));
    }
}
