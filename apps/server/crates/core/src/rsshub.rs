//! RSSHub: the `rsshub://namespace/route` shorthand, and instances with
//! access keys and fallbacks.

use serde::{Deserialize, Serialize};

/// Where `rsshub://` routes are fetched (admin settings).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct RsshubSettings {
    /// Base URL of the primary instance.
    pub url: String,
    /// Access key for the primary instance (`ACCESS_KEY` on self-hosted RSSHub).
    pub key: Option<String>,
    /// Instances tried in order when the primary one fails; empty means
    /// "use only the primary".
    pub fallbacks: Vec<RsshubInstance>,
}

impl Default for RsshubSettings {
    fn default() -> Self {
        Self {
            url: "https://rsshub.app".into(),
            key: None,
            fallbacks: vec![],
        }
    }
}

impl RsshubSettings {
    /// Every instance base URL, primary first (for [`crate::net::Guard::set_rsshub_instances`]).
    pub fn instance_urls(&self) -> impl Iterator<Item = &str> {
        std::iter::once(self.url.as_str()).chain(self.fallbacks.iter().map(|i| i.url.as_str()))
    }
}

/// An extra RSSHub instance.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RsshubInstance {
    /// Base URL.
    pub url: String,
    /// Access key, if the instance needs one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
}

/// If `input` is an `rsshub://` URL, return the route path (without leading slash).
pub fn parse_shorthand(input: &str) -> Option<String> {
    let rest = input.trim().strip_prefix("rsshub://")?;
    let route = rest.trim_start_matches('/');
    (!route.is_empty()).then(|| route.to_string())
}

/// Build the fetch URL for `route` on an instance, adding its access key.
pub fn route_url_with_key(instance: &str, route: &str, key: Option<&str>) -> String {
    let base = format!(
        "{}/{}",
        instance.trim_end_matches('/'),
        route.trim_start_matches('/')
    );
    match key.map(str::trim).filter(|k| !k.is_empty()) {
        Some(k) => {
            let sep = if base.contains('?') { '&' } else { '?' };
            format!("{base}{sep}key={}", encode_component(k))
        }
        None => base,
    }
}

/// Build the fetch URL for `route` on an instance, without a key (for
/// display and exports: keys stay on the server).
pub fn route_url(instance: &str, route: &str) -> String {
    route_url_with_key(instance, route, None)
}

/// Every URL to try for a route: the primary instance, then the fallbacks.
pub fn candidate_urls(s: &RsshubSettings, route: &str) -> Vec<String> {
    std::iter::once(route_url_with_key(&s.url, route, s.key.as_deref()))
        .chain(
            s.fallbacks
                .iter()
                .map(|i| route_url_with_key(&i.url, route, i.key.as_deref())),
        )
        .collect()
}

/// An instance address must be a plain http(s) base URL.
pub fn validate_instance(url: &str) -> Result<(), String> {
    let u = url::Url::parse(url.trim()).map_err(|_| format!("“{url}” is not a valid address"))?;
    if !matches!(u.scheme(), "http" | "https") {
        return Err("RSSHub addresses must start with http:// or https://".into());
    }
    if !u.username().is_empty() || u.password().is_some() {
        return Err("put the access key in its own field, not in the address".into());
    }
    if u.query().is_some() || u.fragment().is_some() {
        return Err("RSSHub addresses can't have a query (?…) or fragment (#…)".into());
    }
    Ok(())
}

/// Percent-encode everything but unreserved characters (RFC 3986), like
/// JavaScript's `encodeURIComponent` but stricter.
fn encode_component(s: &str) -> String {
    use std::fmt::Write as _;
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            _ => {
                let _ = write!(out, "%{b:02X}");
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shorthand_and_urls() {
        assert_eq!(
            parse_shorthand("rsshub://github/issue/rust-lang/rust").as_deref(),
            Some("github/issue/rust-lang/rust")
        );
        assert_eq!(parse_shorthand("https://x"), None);
        assert_eq!(parse_shorthand("rsshub://"), None);
        assert_eq!(
            route_url("https://rsshub.app/", "/a/b"),
            "https://rsshub.app/a/b"
        );
        assert_eq!(
            route_url_with_key("https://hub.test", "a?limit=5", Some("k y")),
            "https://hub.test/a?limit=5&key=k%20y"
        );
        let s = RsshubSettings {
            url: "https://one.test".into(),
            key: Some("k1".into()),
            fallbacks: vec![RsshubInstance {
                url: "https://two.test/".into(),
                key: None,
            }],
        };
        assert_eq!(
            s.instance_urls().collect::<Vec<_>>(),
            vec!["https://one.test", "https://two.test/"]
        );
        assert_eq!(
            candidate_urls(&s, "x/y"),
            vec!["https://one.test/x/y?key=k1", "https://two.test/x/y"]
        );
    }

    #[test]
    fn instance_validation() {
        assert!(validate_instance("https://rsshub.example.com").is_ok());
        assert!(validate_instance("https://user:pw@rsshub.example.com").is_err());
        assert!(validate_instance("https://rsshub.example.com/?key=1").is_err());
        assert!(validate_instance("https://rsshub.example.com/#x").is_err());
        assert!(validate_instance("ftp://rsshub.example.com").is_err());
    }
}
