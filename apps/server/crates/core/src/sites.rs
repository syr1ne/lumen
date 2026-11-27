//! Popular sites without usable RSS (X, Instagram, Threads, TikTok, …).
//!
//! Their pages are sign-in walls or script-only apps with no feed links, so
//! discovery finds nothing. Known profile addresses are mapped here instead:
//! to the site's own feed when it has one (Bluesky, Reddit, Medium), or to a
//! route on the configured RSSHub instance. Nothing here contacts a new
//! service: native feeds are fetched like any other feed, and RSSHub routes
//! go through the existing RSSHub settings and the same network guard.

use url::Url;

/// What a site address maps to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SiteFeed {
    /// The site's own feed.
    Native {
        /// The site's name (`"Reddit"`).
        site: &'static str,
        /// The feed URL.
        url: String,
    },
    /// A route on the RSSHub instance (without the `rsshub://` prefix).
    Rsshub {
        /// The site's name (`"X"`).
        site: &'static str,
        /// The route (`"twitter/user/NASA"`).
        route: String,
    },
    /// No feed and no working route: say why instead of failing obscurely.
    Unsupported {
        /// The site's name (`"Facebook"`).
        site: &'static str,
    },
}

/// RSSHub route prefixes for sites whose routes only work on an instance
/// that has the site's credentials configured. The public instance refuses
/// them (X answers 404, Instagram 403).
const NEEDS_LOGIN: &[(&str, &str)] = &[("twitter/", "X"), ("instagram/", "Instagram")];

/// Other routes this module produces, for clearer error messages.
const ROUTE_SITES: &[(&str, &str)] = &[
    ("threads/", "Threads"),
    ("tiktok/", "TikTok"),
    ("telegram/", "Telegram"),
];

/// The site an RSSHub route belongs to, and whether it needs credentials on
/// the instance.
pub fn route_site(route: &str) -> Option<(&'static str, bool)> {
    let route = route.trim_start_matches('/');
    NEEDS_LOGIN
        .iter()
        .find(|(p, _)| route.starts_with(p))
        .map(|(_, s)| (*s, true))
        .or_else(|| {
            ROUTE_SITES
                .iter()
                .find(|(p, _)| route.starts_with(p))
                .map(|(_, s)| (*s, false))
        })
}

/// The message shown when RSSHub can't serve a route.
pub fn rsshub_failure(route: &str, instance: &str, error: &str) -> String {
    match route_site(route) {
        Some((site, true)) => format!(
            "{site} has no RSS feed of its own, so Lumen asked RSSHub ({instance}), which \
             refused ({error}). {site} feeds need an RSSHub instance with {site} credentials \
             set up; the public instance doesn't serve them. Add your own instance under \
             Settings › Feeds › RSSHub instance."
        ),
        Some((site, false)) => format!(
            "{site} has no RSS feed of its own, and RSSHub ({instance}) couldn't provide one \
             ({error}). Try again later, or use another instance under Settings › Feeds › \
             RSSHub instance."
        ),
        None => format!("RSSHub ({instance}) couldn't provide this feed ({error})."),
    }
}

impl SiteFeed {
    /// What to fetch or subscribe to: a feed URL or an `rsshub://` address.
    pub fn address(&self) -> Option<String> {
        match self {
            SiteFeed::Native { url, .. } => Some(url.clone()),
            SiteFeed::Rsshub { route, .. } => Some(format!("rsshub://{route}")),
            SiteFeed::Unsupported { .. } => None,
        }
    }

    /// The site's display name.
    pub fn site(&self) -> &'static str {
        match self {
            SiteFeed::Native { site, .. }
            | SiteFeed::Rsshub { site, .. }
            | SiteFeed::Unsupported { site } => site,
        }
    }

    /// A short label for the discovery result.
    pub fn label(&self) -> String {
        match self {
            SiteFeed::Native { site, .. } => format!("{site} feed"),
            SiteFeed::Rsshub { site, .. } => format!("{site} (via RSSHub)"),
            SiteFeed::Unsupported { site } => site.to_string(),
        }
    }

    /// Why a site can't be followed.
    pub fn unsupported_message(site: &str) -> String {
        format!(
            "{site} can't be followed: it publishes no feeds, blocks feed readers, and RSSHub \
             has no route that works without signing in."
        )
    }
}

/// A user name or handle: letters, digits and `._-` only (no paths, no
/// query strings slipping into the route).
fn handle(s: &str) -> Option<&str> {
    let ok = !s.is_empty()
        && s.len() <= 100
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-'));
    ok.then_some(s)
}

/// Map a page address on a known site to a feed. `None` for anything else
/// (including addresses on these sites that aren't profiles).
pub fn map(input: &str) -> Option<SiteFeed> {
    let s = input.trim();
    if s.starts_with("rsshub://") {
        return None;
    }
    let with_scheme = if s.contains("://") {
        s.to_string()
    } else {
        format!("https://{s}")
    };
    let u = Url::parse(&with_scheme).ok()?;
    if !matches!(u.scheme(), "http" | "https") {
        return None;
    }
    let host = u.host_str()?.to_ascii_lowercase();
    let host = host
        .strip_prefix("www.")
        .or_else(|| host.strip_prefix("mobile."))
        .or_else(|| host.strip_prefix("m."))
        .unwrap_or(&host);
    let segs: Vec<&str> = u
        .path_segments()
        .map(|p| p.filter(|s| !s.is_empty()).collect())
        .unwrap_or_default();
    let first = segs.first().copied();

    match host {
        "x.com" | "twitter.com" => {
            const RESERVED: &[&str] = &[
                "home",
                "explore",
                "i",
                "search",
                "settings",
                "notifications",
                "messages",
                "hashtag",
                "intent",
                "share",
                "login",
                "signup",
                "compose",
                "tos",
                "privacy",
            ];
            let user =
                handle(first?).filter(|u| !RESERVED.contains(&u.to_ascii_lowercase().as_str()))?;
            Some(SiteFeed::Rsshub {
                site: "X",
                route: format!("twitter/user/{user}"),
            })
        }
        "instagram.com" => {
            const RESERVED: &[&str] = &[
                "p", "reel", "reels", "explore", "accounts", "stories", "direct", "tv",
            ];
            let user =
                handle(first?).filter(|u| !RESERVED.contains(&u.to_ascii_lowercase().as_str()))?;
            Some(SiteFeed::Rsshub {
                site: "Instagram",
                route: format!("instagram/user/{user}"),
            })
        }
        "threads.net" | "threads.com" => {
            let user = handle(first?.strip_prefix('@')?)?;
            Some(SiteFeed::Rsshub {
                site: "Threads",
                route: format!("threads/{user}"),
            })
        }
        "tiktok.com" => {
            let user = handle(first?.strip_prefix('@')?)?;
            Some(SiteFeed::Rsshub {
                site: "TikTok",
                route: format!("tiktok/user/@{user}"),
            })
        }
        "t.me" | "telegram.me" => {
            let name = match (first?, segs.get(1)) {
                ("s", Some(n)) => *n,
                (n, _) => n,
            };
            let name =
                handle(name).filter(|n| !["joinchat", "addstickers", "share"].contains(n))?;
            Some(SiteFeed::Rsshub {
                site: "Telegram",
                route: format!("telegram/channel/{name}"),
            })
        }
        "bsky.app" => match (first?, segs.get(1)) {
            ("profile", Some(h)) => {
                let h = handle(h)?;
                Some(SiteFeed::Native {
                    site: "Bluesky",
                    url: format!("https://bsky.app/profile/{h}/rss"),
                })
            }
            _ => None,
        },
        "reddit.com" | "old.reddit.com" => {
            let path = match (first?, segs.get(1)) {
                ("r", Some(sub)) => format!("r/{}", handle(sub)?),
                ("user" | "u", Some(user)) => format!("user/{}", handle(user)?),
                _ => return None,
            };
            Some(SiteFeed::Native {
                site: "Reddit",
                url: format!("https://www.reddit.com/{path}/.rss"),
            })
        }
        "medium.com" => {
            let user = handle(first?.strip_prefix('@')?)?;
            Some(SiteFeed::Native {
                site: "Medium",
                url: format!("https://medium.com/feed/@{user}"),
            })
        }
        "facebook.com" | "fb.com" => Some(SiteFeed::Unsupported { site: "Facebook" }),
        "linkedin.com" => Some(SiteFeed::Unsupported { site: "LinkedIn" }),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn route(input: &str) -> Option<String> {
        match map(input)? {
            SiteFeed::Rsshub { route, .. } => Some(route),
            _ => None,
        }
    }

    #[test]
    fn maps_profiles_to_rsshub_routes() {
        assert_eq!(
            route("https://x.com/NASA").as_deref(),
            Some("twitter/user/NASA")
        );
        assert_eq!(
            route("twitter.com/nasa?lang=en").as_deref(),
            Some("twitter/user/nasa")
        );
        assert_eq!(
            route("https://mobile.twitter.com/nasa/").as_deref(),
            Some("twitter/user/nasa")
        );
        assert_eq!(
            route("https://www.instagram.com/nasa/").as_deref(),
            Some("instagram/user/nasa")
        );
        assert_eq!(
            route("https://www.threads.net/@zuck").as_deref(),
            Some("threads/zuck")
        );
        assert_eq!(
            route("https://www.tiktok.com/@linustech").as_deref(),
            Some("tiktok/user/@linustech")
        );
        assert_eq!(
            route("https://t.me/s/durov").as_deref(),
            Some("telegram/channel/durov")
        );
        assert_eq!(
            route("t.me/durov").as_deref(),
            Some("telegram/channel/durov")
        );
    }

    #[test]
    fn prefers_native_feeds() {
        let native = |i: &str| match map(i) {
            Some(SiteFeed::Native { url, .. }) => Some(url),
            _ => None,
        };
        assert_eq!(
            native("https://bsky.app/profile/jay.bsky.team").as_deref(),
            Some("https://bsky.app/profile/jay.bsky.team/rss")
        );
        assert_eq!(
            native("https://www.reddit.com/r/rust/").as_deref(),
            Some("https://www.reddit.com/r/rust/.rss")
        );
        assert_eq!(
            native("https://old.reddit.com/u/spez").as_deref(),
            Some("https://www.reddit.com/user/spez/.rss")
        );
        assert_eq!(
            native("medium.com/@someone").as_deref(),
            Some("https://medium.com/feed/@someone")
        );
    }

    #[test]
    fn leaves_other_pages_alone() {
        for i in [
            "https://x.com/home",
            "https://x.com/i/flow/login",
            "https://x.com/",
            "https://www.instagram.com/p/Cabc123/",
            "https://www.threads.net/",
            "https://example.com/x.com/nasa",
            "https://www.reddit.com/",
            "rsshub://twitter/user/nasa",
            "https://x.com/na%2Fsa",
            "ftp://x.com/nasa",
        ] {
            assert_eq!(map(i), None, "{i}");
        }
        assert_eq!(
            map("https://www.facebook.com/nasa"),
            Some(SiteFeed::Unsupported { site: "Facebook" })
        );
    }

    #[test]
    fn explains_rsshub_failures() {
        let m = rsshub_failure(
            "twitter/user/nasa",
            "https://rsshub.app",
            "HTTP 404 Not Found",
        );
        assert!(m.contains("X credentials"), "{m}");
        assert!(m.contains("https://rsshub.app"));
        let m = rsshub_failure("threads/zuck", "https://rsshub.app", "HTTP 503");
        assert!(m.contains("Threads") && !m.contains("credentials"), "{m}");
        assert_eq!(route_site("instagram/user/x"), Some(("Instagram", true)));
        assert_eq!(route_site("github/repos/x"), None);
    }
}
