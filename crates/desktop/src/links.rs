//! Deep links: `lumen://subscribe?url=…`, `lumen://entry/{id}` and `feed:`
//! URLs (ADR 0010).

use serde::Serialize;
use tauri::AppHandle;
use tauri_plugin_deep_link::DeepLinkExt as _;

#[derive(Debug, Clone, PartialEq, Serialize)]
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
        // feed://example.com/rss, feed:https://example.com/rss
        "feed" => {
            let rest = u.as_str().strip_prefix("feed:")?;
            let rest = rest.strip_prefix("//").unwrap_or(rest);
            let target = if rest.starts_with("http://") || rest.starts_with("https://") {
                rest.to_string()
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
                .map(|id| DeepLink::Entry { id }),
            _ => None,
        },
        _ => None,
    }
}

pub fn install(app: &AppHandle) {
    let dl = app.deep_link();
    // Bundles register the schemes at install time; this covers Linux and
    // Windows builds run without an installer.
    #[cfg(any(target_os = "linux", target_os = "windows"))]
    if let Err(e) = dl.register_all() {
        tracing::debug!(error = %e, "couldn't register the link schemes");
    }
    let handle = app.clone();
    dl.on_open_url(move |event| {
        for u in event.urls() {
            if let Some(link) = parse(&u) {
                crate::deliver_link(&handle, link);
            }
        }
    });
    if let Ok(Some(urls)) = dl.get_current() {
        for u in urls {
            if let Some(link) = parse(&u) {
                crate::deliver_link(app, link);
            }
        }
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
        assert_eq!(p("lumen://entry/abc"), None);
        assert_eq!(p("lumen://nope"), None);
    }
}
