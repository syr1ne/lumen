//! RSSHub: the `rsshub://namespace/route` shorthand, instances with access
//! keys and fallbacks, and the route catalogue (`/api/namespace`).

use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::fetch::{Fetcher, MAX_BODY_BYTES};

/// How long a catalogue download may take (it is several MB).
const CATALOGUE_TIMEOUT: Duration = Duration::from_secs(40);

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

/// One allowed value of a route parameter.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct RouteOption {
    /// What goes in the path.
    pub value: String,
    /// What to show.
    pub label: String,
}

/// One parameter of an RSSHub route.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct RouteParam {
    /// The name in the path (`:user` → `user`).
    pub name: String,
    /// `false` for `:name?`.
    pub required: bool,
    /// What to put there.
    #[serde(default)]
    pub description: String,
    /// The value used when it is left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default: Option<String>,
    /// Allowed values, when the route lists them.
    #[serde(default)]
    pub options: Vec<RouteOption>,
}

/// A route from an instance's catalogue.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct RsshubRoute {
    /// Namespace key (`github`).
    pub namespace: String,
    /// Namespace display name (`GitHub`).
    pub namespace_name: String,
    /// Route path, e.g. `/github/issue/:user/:repo/:state?`.
    pub path: String,
    /// Route display name.
    pub name: String,
    /// An example path.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub example: Option<String>,
    /// The path's parameters.
    #[serde(default)]
    pub params: Vec<RouteParam>,
    /// Route maintainers.
    #[serde(default)]
    pub maintainers: Vec<String>,
    /// Categories (the namespace's when the route has none).
    #[serde(default)]
    pub categories: Vec<String>,
    /// Language of the source (`en`, `zh-CN`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lang: Option<String>,
    /// The source site.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    /// Description, at most 600 characters.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

/// A category and how many matching routes it has.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct CategoryCount {
    /// The category key (`programming`).
    pub name: String,
    /// Routes in it that match the search (before the category filter).
    pub count: usize,
}

/// A page of catalogue search results.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct RouteSearch {
    /// The first `limit` matches.
    pub routes: Vec<RsshubRoute>,
    /// How many routes matched.
    pub total: usize,
    /// Categories of the matching routes, most common first.
    pub categories: Vec<CategoryCount>,
}

/// The catalogue couldn't be downloaded or read.
#[derive(Debug, Clone, thiserror::Error)]
#[error("{0}")]
pub struct CatalogueError(String);

/// The public instance. It refuses feed readers (its firewall answers 403).
pub const PUBLIC_INSTANCE: &str = "https://rsshub.app";

/// Whether `url` is on the public instance.
pub fn is_public_instance(url: &str) -> bool {
    url::Url::parse(url.trim())
        .ok()
        .and_then(|u| u.host_str().map(|h| h.eq_ignore_ascii_case("rsshub.app")))
        .unwrap_or(false)
}

/// The route of an address on an RSSHub instance, the public one or one of
/// `s`'s (under its path, when it is mounted under one):
/// `https://rsshub.app/github/issue/a/b?limit=5` → `github/issue/a/b?limit=5`.
/// The query stays, without an access `key` or `code` (the instance's own
/// key is added when fetching). `None` for any other address and for an
/// instance's home page.
pub fn route_of_url(input: &str, s: &RsshubSettings) -> Option<String> {
    let u = url::Url::parse(input.trim()).ok()?;
    if !matches!(u.scheme(), "http" | "https") {
        return None;
    }
    let host = u.host_str()?;
    s.instance_urls()
        .chain([PUBLIC_INSTANCE])
        .find_map(|base| {
            let b = url::Url::parse(base.trim()).ok()?;
            if !b.host_str()?.eq_ignore_ascii_case(host) || b.port() != u.port() {
                return None;
            }
            let rest = u.path().strip_prefix(b.path().trim_end_matches('/'))?;
            let route = rest.strip_prefix('/')?.trim_start_matches('/');
            (!route.is_empty()).then_some(route)
        })
        .map(|route| {
            let query: Vec<&str> = u
                .query()
                .unwrap_or("")
                .split('&')
                .filter(|p| !p.is_empty() && !matches!(p.split('=').next(), Some("key" | "code")))
                .collect();
            if query.is_empty() {
                route.to_string()
            } else {
                format!("{route}?{}", query.join("&"))
            }
        })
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

/// RSSHub's own explanation on its error page: the text after "Error
/// Message:" (`NotFoundError: Instagram user @x not found`, `FetchError:
/// [GET] "https://api.github.com": 404`), on one line, at most 300
/// characters. `None` for any other page.
pub fn error_message(body: &[u8]) -> Option<String> {
    let page = String::from_utf8_lossy(body);
    let rest = &page[page.find("Error Message:")? + "Error Message:".len()..];
    // The message is the first <code> after the label.
    let code = &rest[rest.find("<code")?..];
    let text = &code[code.find('>')? + 1..];
    let text = &text[..text.find("</code>")?];
    let text = text
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&#x27;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&");
    // RSSHub appends its stock sentence without a space ("…not foundThe route…").
    let stock = "The route does not exist or has been deleted.";
    let text = match text.find(stock) {
        Some(i) if i > 0 && !text[..i].ends_with([' ', ':']) => {
            format!("{}. {}", text[..i].trim_end_matches('.'), &text[i..])
        }
        _ => text,
    };
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.is_empty() {
        return None;
    }
    Some(match text.char_indices().nth(300) {
        Some((i, _)) => format!("{}…", &text[..i]),
        None => text,
    })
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

/// The `:name` parameters of a route path, described from the route's
/// `parameters` metadata.
fn params_of(path: &str, meta: Option<&Value>) -> Vec<RouteParam> {
    path.split('/')
        .filter_map(|seg| seg.strip_prefix(':'))
        .map(|seg| {
            // `:name{regex}?` → name, optional.
            let required = !seg.ends_with('?');
            let name: String = seg
                .chars()
                .take_while(|c| c.is_alphanumeric() || *c == '_')
                .collect();
            let info = meta.and_then(|m| m.get(&name));
            let (description, default, options) = match info {
                Some(Value::String(d)) => (d.clone(), None, vec![]),
                Some(Value::Object(o)) => (
                    o.get("description")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string(),
                    o.get("default").and_then(|d| {
                        d.as_str()
                            .map(String::from)
                            .or_else(|| Some(d.to_string()).filter(|s| s != "null"))
                    }),
                    o.get("options")
                        .and_then(Value::as_array)
                        .map(|a| {
                            a.iter()
                                .filter_map(|x| {
                                    let v = x.get("value")?.as_str()?.to_string();
                                    let l = x
                                        .get("label")
                                        .and_then(Value::as_str)
                                        .unwrap_or(&v)
                                        .to_string();
                                    Some(RouteOption { value: v, label: l })
                                })
                                .collect()
                        })
                        .unwrap_or_default(),
                ),
                _ => (String::new(), None, vec![]),
            };
            RouteParam {
                name,
                required,
                description,
                default,
                options,
            }
        })
        .collect()
}

/// A JSON array of strings (other items skipped).
fn strings(v: Option<&Value>) -> Vec<String> {
    v.and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|x| x.as_str().map(String::from))
                .collect()
        })
        .unwrap_or_default()
}

/// Parse RSSHub's `/api/namespace` answer into a flat route list.
pub fn parse_catalogue(v: &Value) -> Vec<RsshubRoute> {
    let mut out = vec![];
    let Some(namespaces) = v.as_object() else {
        return out;
    };
    for (ns, info) in namespaces {
        let ns_name = info
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or(ns)
            .to_string();
        let lang = info.get("lang").and_then(Value::as_str).map(String::from);
        let ns_url = info.get("url").and_then(Value::as_str).map(String::from);
        let ns_categories = strings(info.get("categories"));
        let Some(routes) = info.get("routes").and_then(Value::as_object) else {
            continue;
        };
        for (key, r) in routes {
            let path = match r.get("path") {
                Some(Value::String(p)) => p.clone(),
                Some(Value::Array(a)) => {
                    a.first().and_then(Value::as_str).unwrap_or(key).to_string()
                }
                _ => key.clone(),
            };
            let full = format!("/{}/{}", ns, path.trim_start_matches('/'));
            let mut categories = strings(r.get("categories"));
            if categories.is_empty() {
                categories = ns_categories.clone();
            }
            out.push(RsshubRoute {
                namespace: ns.clone(),
                namespace_name: ns_name.clone(),
                params: params_of(&full, r.get("parameters")),
                path: full,
                name: r
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or(key)
                    .to_string(),
                example: r.get("example").and_then(Value::as_str).map(String::from),
                maintainers: strings(r.get("maintainers")),
                categories,
                lang: lang.clone(),
                url: r
                    .get("url")
                    .and_then(Value::as_str)
                    .map(String::from)
                    .or_else(|| ns_url.clone()),
                description: r
                    .get("description")
                    .and_then(Value::as_str)
                    .map(|d| d.chars().take(600).collect()),
            });
        }
    }
    out.sort_by(|a, b| {
        a.namespace_name
            .to_lowercase()
            .cmp(&b.namespace_name.to_lowercase())
            .then(a.name.cmp(&b.name))
    });
    out
}

/// Filter the catalogue: words match namespace, name, path or example;
/// `lang` matches the language prefix (`en` matches `en-US`).
pub fn search(
    all: &[RsshubRoute],
    q: &str,
    category: Option<&str>,
    lang: Option<&str>,
    limit: usize,
) -> RouteSearch {
    let words: Vec<String> = q.split_whitespace().map(str::to_lowercase).collect();
    let lang = lang
        .filter(|l| !l.is_empty() && *l != "all")
        .map(str::to_lowercase);
    let matching: Vec<&RsshubRoute> = all
        .iter()
        .filter(|r| {
            lang.as_ref().is_none_or(|l| {
                r.lang
                    .as_deref()
                    .is_some_and(|x| x.to_lowercase().starts_with(l.as_str()))
            })
        })
        .filter(|r| {
            words.iter().all(|w| {
                r.namespace.to_lowercase().contains(w)
                    || r.namespace_name.to_lowercase().contains(w)
                    || r.name.to_lowercase().contains(w)
                    || r.path.to_lowercase().contains(w)
                    || r.url
                        .as_deref()
                        .is_some_and(|u| u.to_lowercase().contains(w))
            })
        })
        .collect();
    let mut counts: std::collections::HashMap<&str, usize> = std::collections::HashMap::new();
    for r in &matching {
        for c in &r.categories {
            *counts.entry(c.as_str()).or_default() += 1;
        }
    }
    let mut categories: Vec<CategoryCount> = counts
        .into_iter()
        .map(|(k, v)| CategoryCount {
            name: k.to_string(),
            count: v,
        })
        .collect();
    categories.sort_by(|a, b| b.count.cmp(&a.count).then(a.name.cmp(&b.name)));
    let in_cat: Vec<&RsshubRoute> = matching
        .into_iter()
        .filter(|r| category.is_none_or(|c| c.is_empty() || r.categories.iter().any(|x| x == c)))
        .collect();
    RouteSearch {
        total: in_cat.len(),
        routes: in_cat.into_iter().take(limit).cloned().collect(),
        categories,
    }
}

/// Download and parse the primary instance's route catalogue. Callers cache
/// it (it changes rarely and is several MB).
pub async fn fetch_catalogue(
    fetcher: &Fetcher,
    settings: &RsshubSettings,
) -> Result<Vec<RsshubRoute>, CatalogueError> {
    let url = route_url_with_key(&settings.url, "api/namespace", settings.key.as_deref());
    let page = fetcher
        .get(&url, MAX_BODY_BYTES, Some(CATALOGUE_TIMEOUT))
        .await
        .map_err(|e| {
            CatalogueError(format!(
                "couldn't get the route list from RSSHub at {} ({e}; very old instances don't have one)",
                settings.url
            ))
        })?;
    let v: Value = serde_json::from_slice(&page.body)
        .map_err(|e| CatalogueError(format!("RSSHub's route list isn't valid JSON: {e}")))?;
    Ok(parse_catalogue(&v))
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
    fn reads_rsshubs_error_page() {
        let page = |msg: &str| {
            format!(
                "<html><body><p class=\"message\">Error Message:<br/><code class=\"mt-2 block\">{msg}</code></p>\
                 <p class=\"message\">Route: <code class=\"ml-2\">/instagram/:category/:key</code></p></body></html>"
            )
        };
        assert_eq!(
            error_message(page("NotFoundError: Instagram user @nobody not foundThe route does not exist or has been deleted.").as_bytes()).as_deref(),
            Some("NotFoundError: Instagram user @nobody not found. The route does not exist or has been deleted.")
        );
        assert_eq!(
            error_message(
                page("NotFoundError: The route does not exist or has been deleted.").as_bytes()
            )
            .as_deref(),
            Some("NotFoundError: The route does not exist or has been deleted.")
        );
        assert_eq!(
            error_message(
                page("FetchError: [GET] &quot;https://api.github.com&quot;: 404").as_bytes()
            )
            .as_deref(),
            Some("FetchError: [GET] \"https://api.github.com\": 404")
        );
        assert_eq!(error_message(b"<html><body>Not Found</body></html>"), None);
        assert_eq!(error_message(page("").as_bytes()), None);
        let long = error_message(page(&"x".repeat(1000)).as_bytes()).unwrap();
        assert_eq!(long.chars().count(), 301);
    }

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
    fn instance_addresses_become_routes() {
        let s = RsshubSettings {
            url: "https://hub.test".into(),
            key: Some("k".into()),
            fallbacks: vec![RsshubInstance {
                url: "http://10.0.0.2:1200/rsshub/".into(),
                key: None,
            }],
        };
        let route = |u: &str| route_of_url(u, &s);
        // The public instance, whatever the configured one is.
        assert_eq!(
            route(" https://rsshub.app/picnob.info/user/xlisa_olivex ").as_deref(),
            Some("picnob.info/user/xlisa_olivex")
        );
        assert_eq!(
            route("http://RSSHub.app/github/issue/a/b?limit=5&key=x&code=y").as_deref(),
            Some("github/issue/a/b?limit=5")
        );
        assert_eq!(route("https://hub.test/x/y?key=k").as_deref(), Some("x/y"));
        // A fallback mounted under a path, on its port.
        assert_eq!(
            route("http://10.0.0.2:1200/rsshub/a/b#top").as_deref(),
            Some("a/b")
        );
        assert_eq!(route("http://10.0.0.2:1200/a/b"), None, "outside its path");
        assert_eq!(
            route("http://10.0.0.2:1201/rsshub/a/b"),
            None,
            "another port"
        );
        assert_eq!(route("http://10.0.0.2:1200/rsshubx/a"), None);
        // Home pages and other sites stay addresses.
        assert_eq!(route("https://rsshub.app/"), None);
        assert_eq!(route("http://10.0.0.2:1200/rsshub"), None);
        assert_eq!(route("https://docs.rsshub.app/routes/x"), None);
        assert_eq!(route("https://blog.example/feed"), None);
        assert_eq!(route("rsshub://a/b"), None);
        assert!(is_public_instance("https://rsshub.app/a"));
        assert!(!is_public_instance("https://hub.test/a"));
    }

    #[test]
    fn instance_validation() {
        assert!(validate_instance("https://rsshub.example.com").is_ok());
        assert!(validate_instance("https://user:pw@rsshub.example.com").is_err());
        assert!(validate_instance("https://rsshub.example.com/?key=1").is_err());
        assert!(validate_instance("https://rsshub.example.com/#x").is_err());
        assert!(validate_instance("ftp://rsshub.example.com").is_err());
    }

    #[test]
    fn catalogue_parsing_and_search() {
        let v: Value = serde_json::from_str(r#"{
            "github": {"name": "GitHub", "url": "github.com", "lang": "en", "routes": {
                "/issue/:user/:repo/:state?/:labels?": {"path": "/issue/:user/:repo/:state?/:labels?", "name": "Repo Issues",
                    "example": "/github/issue/DIYgod/RSSHub/open", "maintainers": ["HenryQW"], "categories": ["programming"],
                    "parameters": {"user": "GitHub username", "state": {"description": "the state", "default": "open",
                        "options": [{"value": "open", "label": "Open"}, {"value": "closed", "label": "Closed"}]}}}}},
            "bilibili": {"name": "哔哩哔哩", "lang": "zh-CN", "categories": ["social-media"], "routes": {
                "/user/video/:uid/:embed?": {"path": "/user/video/:uid/:embed?", "name": "UP 主投稿"}}}
        }"#).unwrap();
        let all = parse_catalogue(&v);
        assert_eq!(all.len(), 2);
        let gh = all.iter().find(|r| r.namespace == "github").unwrap();
        assert_eq!(gh.path, "/github/issue/:user/:repo/:state?/:labels?");
        assert_eq!(
            gh.params
                .iter()
                .map(|p| (p.name.as_str(), p.required))
                .collect::<Vec<_>>(),
            vec![
                ("user", true),
                ("repo", true),
                ("state", false),
                ("labels", false)
            ]
        );
        assert_eq!(gh.params[2].default.as_deref(), Some("open"));
        assert_eq!(gh.params[2].options.len(), 2);
        let bili = all.iter().find(|r| r.namespace == "bilibili").unwrap();
        assert_eq!(
            bili.categories,
            vec!["social-media"],
            "namespace categories are inherited"
        );

        assert_eq!(
            search(&all, "github pulls", None, None, 10).total,
            0,
            "every word must match"
        );
        assert_eq!(search(&all, "github issue", None, None, 10).total, 1);
        assert_eq!(
            search(&all, "", None, Some("zh"), 10).routes[0].namespace,
            "bilibili"
        );
        let r = search(&all, "", Some("programming"), None, 10);
        assert_eq!((r.total, r.categories.len()), (1, 2));
    }
}
