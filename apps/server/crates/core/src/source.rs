//! From what a user typed to a feed: popular-site mapping, the `rsshub://`
//! shorthand with fallback instances, discovery, and the fetch-and-parse
//! used to preview or subscribe.

use crate::{
    discover::{self, Candidate, DiscoverError},
    fetch::{FetchError, FetchOutcome, Fetched, Fetcher, Validators},
    parse::{ParseError, ParsedFeed, parse_feed},
    rsshub::{self, RsshubSettings},
    sites::{self, RsshubFailure, SiteFeed},
};

/// User input resolved to something fetchable.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedInput {
    /// The URL to fetch. For RSSHub routes it is on the primary instance and
    /// carries no access key (safe to show).
    pub url: String,
    /// The RSSHub route, when the input was (or mapped to) one.
    pub route: Option<String>,
}

impl ResolvedInput {
    /// The address to store for a subscription: `rsshub://route` for RSSHub
    /// routes (so the instance can change later), else the URL.
    pub fn stored_url(&self) -> String {
        match &self.route {
            Some(r) => format!("rsshub://{r}"),
            None => self.url.clone(),
        }
    }
}

/// Why input couldn't be turned into a feed.
#[derive(Debug, thiserror::Error)]
pub enum SourceError {
    /// A known site that publishes no feeds and has no working RSSHub route.
    #[error("{0}")]
    Unsupported(String),
    /// The input isn't a usable address.
    #[error("{0}")]
    InvalidInput(String),
    /// Every RSSHub instance failed; the message explains what to do.
    #[error("{0}")]
    Rsshub(RsshubFailure),
    /// The request failed.
    #[error(transparent)]
    Fetch(#[from] FetchError),
    /// The response isn't a feed.
    #[error(transparent)]
    Parse(#[from] ParseError),
}

impl From<DiscoverError> for SourceError {
    fn from(e: DiscoverError) -> Self {
        match e {
            DiscoverError::InvalidInput(m) => SourceError::InvalidInput(m),
            DiscoverError::Fetch(e) => SourceError::Fetch(e),
        }
    }
}

/// Resolve input: profile addresses on popular sites without RSS map to the
/// site's own feed or an RSSHub route (see [`sites`]), and `rsshub://`
/// routes point at the primary instance.
pub fn resolve_input(input: &str, rsshub: &RsshubSettings) -> Result<ResolvedInput, SourceError> {
    let mapped = match sites::map(input) {
        Some(SiteFeed::Unsupported { site }) => {
            return Err(SourceError::Unsupported(SiteFeed::unsupported_message(
                site,
            )));
        }
        Some(m) => m.address(),
        None => None,
    };
    let input = mapped.as_deref().unwrap_or(input);
    Ok(match rsshub::parse_shorthand(input) {
        Some(route) => ResolvedInput {
            url: rsshub::route_url(&rsshub.url, &route),
            route: Some(route),
        },
        None => ResolvedInput {
            url: input.trim().to_string(),
            route: None,
        },
    })
}

/// Feeds for any input: an `rsshub://` route as is, a popular-site profile
/// as its mapped feed, anything else by [`discover::discover`].
pub async fn discover_input(
    fetcher: &Fetcher,
    input: &str,
    rsshub: &RsshubSettings,
) -> Result<Vec<Candidate>, SourceError> {
    if rsshub::parse_shorthand(input).is_some() {
        let resolved = resolve_input(input, rsshub)?;
        return Ok(vec![Candidate {
            url: input.trim().into(),
            title: Some(resolved.url),
        }]);
    }
    match sites::map(input) {
        Some(SiteFeed::Unsupported { site }) => Err(SourceError::Unsupported(
            SiteFeed::unsupported_message(site),
        )),
        Some(m) => Ok(vec![Candidate {
            url: m.address().unwrap_or_default(),
            title: Some(m.label()),
        }]),
        None => Ok(discover::discover(fetcher, input).await?),
    }
}

/// A fetched and parsed feed.
#[derive(Debug, Clone)]
pub struct FetchedFeed {
    /// What the input resolved to.
    pub input: ResolvedInput,
    /// The parsed document.
    pub parsed: ParsedFeed,
    /// The response it came from (validators, final URL, cache hints).
    pub fetched: Fetched,
}

/// Fetch and parse a feed unconditionally (preview). RSSHub routes try the
/// primary instance, then the fallbacks, and a failure is explained (X and
/// Instagram need credentials on the instance). Parsing runs on a blocking
/// thread.
pub async fn fetch_feed(
    fetcher: &Fetcher,
    input: &str,
    rsshub: &RsshubSettings,
) -> Result<FetchedFeed, SourceError> {
    let resolved = resolve_input(input, rsshub)?;
    let candidates = match &resolved.route {
        Some(r) => rsshub::candidate_urls(rsshub, r),
        None => vec![discover::normalize_input(&resolved.url)?.to_string()],
    };
    let mut last_err = None;
    for url in candidates {
        match fetcher.fetch(&url, &Validators::default()).await {
            Ok(FetchOutcome::Fetched(fetched)) => {
                // Parsing a large feed is CPU work: off the async threads.
                let (body, base) = (fetched.body.clone(), fetched.final_url.clone());
                let parsed = tokio::task::spawn_blocking(move || parse_feed(&body, &base))
                    .await
                    .map_err(|e| SourceError::InvalidInput(format!("the parser crashed: {e}")))??;
                return Ok(FetchedFeed {
                    input: resolved,
                    parsed,
                    fetched,
                });
            }
            Ok(FetchOutcome::NotModified { .. }) => {
                return Err(SourceError::InvalidInput(
                    "the server answered 304 to an unconditional request".into(),
                ));
            }
            // RSSHub's explanation (an instance that says the account
            // doesn't exist) wins over a fallback's bare failure.
            Err(e) => {
                let explained = |e: &FetchError| {
                    matches!(
                        e,
                        FetchError::Status {
                            detail: Some(_),
                            ..
                        }
                    )
                };
                if !last_err.as_ref().is_some_and(explained) || explained(&e) {
                    last_err = Some(e);
                }
            }
        }
    }
    Err(match (last_err, &resolved.route) {
        (Some(e), Some(r)) => SourceError::Rsshub(sites::rsshub_failure(r, &rsshub.url, &e)),
        (Some(e), None) => SourceError::Fetch(e),
        (None, _) => SourceError::InvalidInput("nothing to fetch".into()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_sites_routes_and_urls() {
        let hub = RsshubSettings {
            url: "https://hub.test".into(),
            key: Some("secret".into()),
            fallbacks: vec![],
        };
        let r = resolve_input("https://x.com/NASA", &hub).unwrap();
        assert_eq!(r.route.as_deref(), Some("twitter/user/NASA"));
        assert_eq!(r.url, "https://hub.test/twitter/user/NASA", "no key");
        assert_eq!(r.stored_url(), "rsshub://twitter/user/NASA");

        let r = resolve_input("  https://blog.example/feed ", &hub).unwrap();
        assert_eq!(
            (r.url.as_str(), r.route),
            ("https://blog.example/feed", None)
        );

        let r = resolve_input("https://www.reddit.com/r/rust/", &hub).unwrap();
        assert_eq!(r.stored_url(), "https://www.reddit.com/r/rust/.rss");

        let err = resolve_input("https://www.facebook.com/nasa", &hub).unwrap_err();
        assert!(err.to_string().contains("Facebook can't be followed"));
    }
}
