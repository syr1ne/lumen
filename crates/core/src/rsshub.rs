//! RSSHub: the `rsshub://namespace/route` shorthand, instances with access
//! keys and fallbacks, and the route catalogue (`/api/namespace`).

use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use lumen_types::{FetchSettings, RouteParam, RouteSearch, RsshubRoute};
use serde_json::Value;

use crate::{Engine, EngineError, EngineResult};

/// How long a downloaded catalogue is reused.
const CATALOGUE_TTL: Duration = Duration::from_secs(12 * 3600);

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
            format!("{base}{sep}key={}", lumen_types::encode_component(k))
        }
        None => base,
    }
}

pub fn route_url(instance: &str, route: &str) -> String {
    route_url_with_key(instance, route, None)
}

/// Every URL to try for a route: the primary instance, then the fallbacks.
pub fn candidate_urls(s: &FetchSettings, route: &str) -> Vec<String> {
    std::iter::once(route_url_with_key(
        &s.rsshub_url,
        route,
        s.rsshub_key.as_deref(),
    ))
    .chain(
        s.rsshub_fallbacks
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
                                    Some((v, l))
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
    let mut categories: Vec<(String, usize)> = counts
        .into_iter()
        .map(|(k, v)| (k.to_string(), v))
        .collect();
    categories.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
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

impl Engine {
    /// The route catalogue of the primary RSSHub instance (cached 12 h).
    pub async fn rsshub_catalogue(&self) -> EngineResult<Arc<Vec<RsshubRoute>>> {
        if let Some((at, list)) = self.0.rsshub_catalogue.lock().unwrap().clone()
            && at.elapsed() < CATALOGUE_TTL
        {
            return Ok(list);
        }
        let (settings, client) = self.media_client().await?;
        let url = route_url_with_key(
            &settings.rsshub_url,
            "api/namespace",
            settings.rsshub_key.as_deref(),
        );
        let resp = client
            .get(&url)
            .timeout(Duration::from_secs(40))
            .send()
            .await
            .map_err(|e| {
                EngineError::Invalid(format!(
                    "couldn't reach RSSHub at {}: {e}",
                    settings.rsshub_url
                ))
            })?;
        if !resp.status().is_success() {
            return Err(EngineError::Invalid(format!(
                "RSSHub at {} answered {} for its route list (very old instances don't have one)",
                settings.rsshub_url,
                resp.status()
            )));
        }
        let body = resp
            .bytes()
            .await
            .map_err(|e| EngineError::Invalid(e.to_string()))?;
        let list = tokio::task::spawn_blocking(move || {
            serde_json::from_slice::<Value>(&body).map(|v| parse_catalogue(&v))
        })
        .await
        .map_err(|e| EngineError::Other(e.into()))?
        .map_err(|e| EngineError::Invalid(format!("RSSHub's route list isn't valid JSON: {e}")))?;
        let list = Arc::new(list);
        *self.0.rsshub_catalogue.lock().unwrap() = Some((Instant::now(), list.clone()));
        Ok(list)
    }

    /// Download an OPML document (at most 5 MB).
    pub async fn fetch_opml(&self, url: &str) -> EngineResult<String> {
        let u = url::Url::parse(url.trim())
            .map_err(|_| EngineError::Invalid("that isn't a valid address".into()))?;
        if !matches!(u.scheme(), "http" | "https") {
            return Err(EngineError::Invalid("use an http(s) address".into()));
        }
        // A public list page: fetch its OPML version.
        let target = if u.path().starts_with("/public/lists/") && !u.path().ends_with(".opml") {
            let mut v = u.clone();
            let p = v
                .path()
                .trim_end_matches(['/'])
                .trim_end_matches(".rss")
                .trim_end_matches(".json")
                .to_string();
            v.set_path(&format!("{p}.opml"));
            v
        } else {
            u
        };
        let (_, client) = self.media_client().await?;
        let resp = client
            .get(target.as_str())
            .timeout(Duration::from_secs(30))
            .send()
            .await
            .map_err(|e| EngineError::Invalid(format!("couldn't download it: {e}")))?;
        if !resp.status().is_success() {
            return Err(EngineError::Invalid(format!(
                "the server answered {}",
                resp.status()
            )));
        }
        if resp.content_length().is_some_and(|l| l > 5 * 1024 * 1024) {
            return Err(EngineError::Invalid("that file is too large".into()));
        }
        let text = crate::net::text_limited(resp, 5 * 1024 * 1024)
            .await
            .map_err(|e| EngineError::Invalid(e.to_string()))?;
        if !text.contains("<opml") {
            return Err(EngineError::Invalid(
                "that address doesn't serve an OPML file".into(),
            ));
        }
        Ok(text)
    }

    pub fn forget_rsshub_catalogue(&self) {
        *self.0.rsshub_catalogue.lock().unwrap() = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lumen_types::RsshubInstance;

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
        let s = FetchSettings {
            rsshub_url: "https://one.test".into(),
            rsshub_key: Some("k1".into()),
            rsshub_fallbacks: vec![RsshubInstance {
                url: "https://two.test/".into(),
                key: None,
            }],
            ..Default::default()
        };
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
