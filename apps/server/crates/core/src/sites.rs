//! Popular sites without usable RSS (X, Instagram, Threads, TikTok, …).
//!
//! Their pages are sign-in walls or script-only apps with no feed links, so
//! discovery finds nothing. Known profile addresses are mapped here instead:
//! to the site's own feed when it has one (Bluesky, Reddit, Medium), or to a
//! route on the configured RSSHub instance. Nothing here contacts a new
//! service: native feeds are fetched like any other feed, and RSSHub routes
//! go through the existing RSSHub settings and the same network guard.

use url::Url;

use crate::{fetch::FetchError, rsshub};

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

/// Why RSSHub couldn't serve a route.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RsshubFailureKind {
    /// The account, channel or route doesn't exist (RSSHub's
    /// `NotFoundError`, or the site answered 404 to RSSHub).
    NotFound,
    /// The instance isn't set up for this route (no credentials for the
    /// site, `ConfigNotFoundError`).
    NeedsSetup,
    /// Anything else: the site refused or failed, RSSHub is down or slow.
    Unavailable,
    /// The public instance refused a feed reader ([`rsshub_blocked`]).
    Blocked,
}

/// RSSHub couldn't serve a route: what kind of failure, RSSHub's own short
/// explanation, and a full sentence for logs and API clients.
#[derive(Debug, Clone)]
pub struct RsshubFailure {
    /// What kind of failure.
    pub kind: RsshubFailureKind,
    /// What went wrong, briefly: RSSHub's words when it gave them
    /// (`Instagram user @x not found`), else the HTTP error.
    pub detail: String,
    /// The whole explanation, with what to do.
    pub message: String,
}

impl std::fmt::Display for RsshubFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

/// RSSHub's explanation without its error class (`NotFoundError: `) and,
/// when it says more, without its stock "route does not exist" sentence.
fn tidy_detail(detail: &str) -> String {
    let detail = match detail.split_once(": ") {
        Some((class, rest)) if class.ends_with("Error") && !class.contains(' ') => rest,
        _ => detail,
    };
    let stock = "The route does not exist or has been deleted.";
    match detail.strip_suffix(stock).map(str::trim_end) {
        Some(before) if !before.is_empty() => before.trim_end_matches('.').to_string(),
        _ => detail.to_string(),
    }
}

/// Whether `error` is the public instance's refusal of feed readers: a bare
/// 403 (its firewall's page, not RSSHub's error page) from an address on it.
pub fn rsshub_blocked(url: &str, error: &FetchError) -> bool {
    matches!(error, FetchError::Status { status, detail: None, .. } if status.as_u16() == 403)
        && rsshub::is_public_instance(url)
}

/// Explains why RSSHub couldn't serve `route` from `instance`.
pub fn rsshub_failure(route: &str, instance: &str, error: &FetchError) -> RsshubFailure {
    let (status, said) = match error {
        FetchError::Status { status, detail, .. } => (Some(status.as_u16()), detail.as_deref()),
        _ => (None, None),
    };
    let site = route_site(route);
    let needs_login = site.is_some_and(|(_, login)| login);
    let said_ = said.unwrap_or("");
    // RSSHub answers 503 when the site it asked answered 404.
    let site_404 =
        said_.contains("status code 404") || said_.ends_with(": 404") || said_.contains(": 404 ");
    let kind = if rsshub_blocked(instance, error) {
        RsshubFailureKind::Blocked
    } else if said_.starts_with("ConfigNotFoundError") {
        RsshubFailureKind::NeedsSetup
    } else if said_.starts_with("NotFoundError") || site_404 {
        RsshubFailureKind::NotFound
    } else if needs_login && said.is_none() && matches!(status, Some(401 | 403 | 404)) {
        // The public instance refuses these sites without explaining.
        RsshubFailureKind::NeedsSetup
    } else if status == Some(404) {
        RsshubFailureKind::NotFound
    } else {
        RsshubFailureKind::Unavailable
    };
    let detail = said.map_or_else(|| error.to_string(), tidy_detail);
    let message = match (kind, site) {
        (RsshubFailureKind::Blocked, _) => format!(
            "The public RSSHub instance ({instance}) refuses feed readers ({detail}). Set up \
             your own RSSHub instance and add it under Settings › Server › RSSHub."
        ),
        (RsshubFailureKind::NotFound, _) => format!(
            "RSSHub ({instance}) couldn't find this ({detail}). Check the username, channel or \
             address and try again."
        ),
        (RsshubFailureKind::NeedsSetup, Some((site, true))) => format!(
            "{site} has no RSS feed of its own, so Lumen asked RSSHub ({instance}), which \
             refused ({detail}). {site} feeds need an RSSHub instance with {site} credentials \
             set up; the public instance doesn't serve them. Add your own instance under \
             Settings › Feeds › RSSHub instance."
        ),
        (RsshubFailureKind::NeedsSetup, _) => format!(
            "RSSHub ({instance}) isn't set up for this route ({detail}). The route's page in \
             RSSHub's documentation lists what the instance needs."
        ),
        (RsshubFailureKind::Unavailable, Some((site, _))) => format!(
            "{site} has no RSS feed of its own, and RSSHub ({instance}) couldn't provide one \
             ({detail}). Check the username or address; if it is right, the site may be \
             refusing RSSHub: try again later, or use another instance under Settings › Feeds \
             › RSSHub instance."
        ),
        (RsshubFailureKind::Unavailable, None) => format!(
            "RSSHub ({instance}) couldn't provide this feed ({detail}). Check the address; if \
             it is right, try again later."
        ),
    };
    RsshubFailure {
        kind,
        detail,
        message,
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
    let with_scheme = crate::discover::assume_https(s);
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
            // Already one of Reddit's feeds (a subreddit's top posts, a
            // thread, a search, `/r/rust.rss`): followed as it is.
            if segs.iter().any(|s| s.ends_with(".rss")) {
                return None;
            }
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
            // Reddit's own feeds other than a subreddit's or a user's.
            "https://www.reddit.com/r/rust/top/.rss?t=week",
            "https://www.reddit.com/r/rust.rss",
            "https://www.reddit.com/r/rust/comments/abc123/a_thread/.rss",
            "https://old.reddit.com/user/spez/submitted.rss",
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
        use reqwest::StatusCode;
        let status = |code: u16, detail: Option<&str>| FetchError::Status {
            status: StatusCode::from_u16(code).unwrap(),
            retry_after: None,
            detail: detail.map(String::from),
        };
        let hub = "https://rsshub.app";
        // The public instance refuses X without saying why: credentials.
        let f = rsshub_failure("twitter/user/nasa", hub, &status(404, None));
        assert_eq!(f.kind, RsshubFailureKind::NeedsSetup);
        assert!(f.message.contains("X credentials"), "{f}");
        assert!(f.message.contains(hub));
        // An account that doesn't exist, as RSSHub says it.
        let f = rsshub_failure(
            "instagram/user/nobody",
            hub,
            &status(
                404,
                Some(
                    "NotFoundError: Instagram user @nobody not found. The route does not exist or has been deleted.",
                ),
            ),
        );
        assert_eq!(f.kind, RsshubFailureKind::NotFound);
        assert_eq!(f.detail, "Instagram user @nobody not found");
        assert!(!f.message.contains("credentials"), "{f}");
        // The site answered RSSHub 404 (RSSHub says 503).
        for said in [
            "FetchError: [GET] \"https://api.github.com\": 404",
            "Error: Request to https://www.youtube.com/youtubei/v1/x failed with status code 404",
        ] {
            let f = rsshub_failure("github/repos/nobody", hub, &status(503, Some(said)));
            assert_eq!(f.kind, RsshubFailureKind::NotFound, "{said}");
        }
        // A route RSSHub doesn't have.
        let f = rsshub_failure(
            "nosuch/route",
            hub,
            &status(
                404,
                Some("NotFoundError: The route does not exist or has been deleted."),
            ),
        );
        assert_eq!(f.kind, RsshubFailureKind::NotFound);
        assert_eq!(f.detail, "The route does not exist or has been deleted.");
        // The instance lacks a site's configuration.
        let f = rsshub_failure(
            "spotify/playlist/x",
            hub,
            &status(
                503,
                Some(
                    "ConfigNotFoundError: Spotify RSS is disabled due to the lack of relevant config",
                ),
            ),
        );
        assert_eq!(f.kind, RsshubFailureKind::NeedsSetup);
        // Anything else: try again later.
        let f = rsshub_failure(
            "threads/zuck",
            hub,
            &status(503, Some("Error: Failed to fetch thread data")),
        );
        assert_eq!(f.kind, RsshubFailureKind::Unavailable);
        assert!(
            f.message.contains("Threads") && !f.message.contains("credentials"),
            "{f}"
        );
        assert_eq!(f.detail, "Failed to fetch thread data");
        let f = rsshub_failure(
            "threads/zuck",
            hub,
            &FetchError::Request("timed out".into()),
        );
        assert_eq!(f.kind, RsshubFailureKind::Unavailable);
        // The public instance's firewall refuses feed readers (lu-tdu).
        for route in ["instagram/user/x", "picnob.info/user/x", ""] {
            let f = rsshub_failure(route, hub, &status(403, None));
            assert_eq!(f.kind, RsshubFailureKind::Blocked, "{route}");
            assert_eq!(f.detail, "HTTP 403 Forbidden");
            assert!(f.message.contains("your own RSSHub instance"), "{f}");
        }
        // Not when RSSHub itself explains, or on another instance.
        let f = rsshub_failure(
            "x/y",
            hub,
            &status(403, Some("Error: Authentication failed. Access denied.")),
        );
        assert_eq!(f.kind, RsshubFailureKind::Unavailable);
        let f = rsshub_failure("x/y", "https://hub.test", &status(403, None));
        assert_eq!(f.kind, RsshubFailureKind::Unavailable);
        assert!(!rsshub_blocked("https://rsshub.app/x", &status(503, None)));
        assert_eq!(route_site("instagram/user/x"), Some(("Instagram", true)));
        assert_eq!(route_site("github/repos/x"), None);
    }
}
