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
    /// carries no access key (safe to show); without an instance, it is the
    /// `rsshub://` address.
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
/// routes point at the primary instance. With an instance (`rsshub`), an
/// address on it, a fallback or the public instance is its route too
/// ([`rsshub::route_of_url`]), so the instances are tried in turn.
pub fn resolve_input(
    input: &str,
    rsshub: Option<&RsshubSettings>,
) -> Result<ResolvedInput, SourceError> {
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
    let route = rsshub::parse_shorthand(input)
        .or_else(|| rsshub.and_then(|s| rsshub::route_of_url(input, s)));
    Ok(match route {
        Some(route) => ResolvedInput {
            url: match rsshub {
                Some(s) => rsshub::route_url(&s.url, &route),
                None => format!("rsshub://{route}"),
            },
            route: Some(route),
        },
        None => ResolvedInput {
            url: input.trim().to_string(),
            route: None,
        },
    })
}

/// Feeds for any input: an `rsshub://` route (or an address on an RSSHub
/// instance) as its route, a popular-site profile as its mapped feed,
/// anything else by [`discover::discover`].
pub async fn discover_input(
    fetcher: &Fetcher,
    input: &str,
    rsshub: Option<&RsshubSettings>,
) -> Result<Vec<Candidate>, SourceError> {
    if rsshub::parse_shorthand(input).is_some()
        || rsshub.is_some_and(|s| rsshub::route_of_url(input, s).is_some())
    {
        let resolved = resolve_input(input, rsshub)?;
        return Ok(vec![Candidate {
            url: resolved.stored_url(),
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
/// Instagram need credentials on the instance, the public instance refuses
/// feed readers). Without an instance, routes are refused. Parsing runs on
/// a blocking thread.
pub async fn fetch_feed(
    fetcher: &Fetcher,
    input: &str,
    rsshub: Option<&RsshubSettings>,
) -> Result<FetchedFeed, SourceError> {
    let resolved = resolve_input(input, rsshub)?;
    // Each URL with the instance it is on (for explaining a failure).
    let candidates: Vec<(String, String)> = match (&resolved.route, rsshub) {
        (Some(r), Some(s)) => rsshub::candidate_urls(s, r)
            .into_iter()
            .zip(s.instance_urls().map(String::from))
            .collect(),
        (Some(_), None) => {
            return Err(SourceError::InvalidInput(
                "this server has no RSSHub instance, so rsshub:// feeds can't be followed".into(),
            ));
        }
        (None, _) => {
            let url = discover::normalize_input(&resolved.url)?.to_string();
            vec![(url.clone(), url)]
        }
    };
    let mut last_err: Option<(FetchError, String)> = None;
    for (url, instance) in candidates {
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
                if !last_err.as_ref().is_some_and(|(e, _)| explained(e)) || explained(&e) {
                    last_err = Some((e, instance));
                }
            }
        }
    }
    Err(match (last_err, &resolved.route) {
        (Some((e, instance)), Some(r)) => {
            SourceError::Rsshub(sites::rsshub_failure(r, &instance, &e))
        }
        // An address on the public instance, followed as a plain feed.
        (Some((e, url)), None) if sites::rsshub_blocked(&url, &e) => {
            SourceError::Rsshub(sites::rsshub_failure("", rsshub::PUBLIC_INSTANCE, &e))
        }
        (Some((e, _)), None) => SourceError::Fetch(e),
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
        let r = resolve_input("https://x.com/NASA", Some(&hub)).unwrap();
        assert_eq!(r.route.as_deref(), Some("twitter/user/NASA"));
        assert_eq!(r.url, "https://hub.test/twitter/user/NASA", "no key");
        assert_eq!(r.stored_url(), "rsshub://twitter/user/NASA");

        let r = resolve_input("  https://blog.example/feed ", Some(&hub)).unwrap();
        assert_eq!(
            (r.url.as_str(), r.route),
            ("https://blog.example/feed", None)
        );

        let r = resolve_input("https://www.reddit.com/r/rust/", Some(&hub)).unwrap();
        assert_eq!(r.stored_url(), "https://www.reddit.com/r/rust/.rss");

        let err = resolve_input("https://www.facebook.com/nasa", Some(&hub)).unwrap_err();
        assert!(err.to_string().contains("Facebook can't be followed"));
    }

    /// An address on an RSSHub instance (lu-1z4) is its route, so the
    /// configured instance and fallbacks serve it, not the one in the address.
    #[test]
    fn instance_addresses_resolve_to_routes() {
        let hub = RsshubSettings {
            url: "https://hub.test/rsshub".into(),
            key: Some("secret".into()),
            fallbacks: vec![],
        };
        let r = resolve_input(
            "https://rsshub.app/picnob.info/user/xlisa_olivex",
            Some(&hub),
        )
        .unwrap();
        assert_eq!(r.stored_url(), "rsshub://picnob.info/user/xlisa_olivex");
        assert_eq!(
            r.url,
            "https://hub.test/rsshub/picnob.info/user/xlisa_olivex"
        );
        let r = resolve_input(
            "https://hub.test/rsshub/github/issue/a/b?limit=5&key=secret",
            Some(&hub),
        )
        .unwrap();
        assert_eq!(r.stored_url(), "rsshub://github/issue/a/b?limit=5");

        // Without an instance, the address is fetched as it is.
        let r = resolve_input("https://rsshub.app/picnob.info/user/xlisa_olivex", None).unwrap();
        assert_eq!(
            (r.url.as_str(), r.route),
            ("https://rsshub.app/picnob.info/user/xlisa_olivex", None)
        );
        assert_eq!(
            resolve_input("rsshub://a/b", None).unwrap().url,
            "rsshub://a/b"
        );
    }
}
