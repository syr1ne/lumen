//! HTTP fetching with conditional GET, size limits and cache hints.

use std::time::Duration;

use bytes::{Bytes, BytesMut};
use futures::StreamExt;
use lumen_db::settings::FetchSettings;
use reqwest::{Client, StatusCode, header};

pub const DEFAULT_USER_AGENT: &str = concat!(
    "Lumen/",
    env!("CARGO_PKG_VERSION"),
    " (+https://github.com/S1ngularitarians/lumen; RSS reader)"
);

/// Feeds and pages larger than this are rejected.
pub const MAX_BODY_BYTES: usize = 25 * 1024 * 1024;

#[derive(Debug, thiserror::Error)]
pub enum FetchError {
    /// Non-success status. `retry_after` is in seconds (from `Retry-After`).
    #[error("HTTP {status}")]
    Status {
        status: StatusCode,
        retry_after: Option<i64>,
    },
    #[error("too many redirects")]
    TooManyRedirects,
    #[error("response larger than {} MB", MAX_BODY_BYTES / 1024 / 1024)]
    TooLarge,
    #[error("{0}")]
    Request(String),
}

impl From<reqwest::Error> for FetchError {
    fn from(e: reqwest::Error) -> Self {
        // Without the URL: it can carry an RSSHub access key, and errors are
        // shown to users (feed health, previews).
        let e = e.without_url();
        // Walk the source chain for a useful message (DNS, TLS, timeout…).
        let mut msg = e.to_string();
        let mut src = std::error::Error::source(&e);
        while let Some(s) = src {
            msg = format!("{msg}: {s}");
            src = s.source();
        }
        if e.is_timeout() {
            msg = "request timed out".into();
        }
        FetchError::Request(msg)
    }
}

#[derive(Debug)]
pub enum FetchOutcome {
    NotModified { max_age: Option<i64> },
    Fetched(Fetched),
}

#[derive(Debug)]
pub struct Fetched {
    pub body: Bytes,
    pub final_url: String,
    pub content_type: Option<String>,
    pub etag: Option<String>,
    pub last_modified: Option<String>,
    /// Seconds from `Cache-Control: max-age`.
    pub max_age: Option<i64>,
    /// Set when every redirect hop was permanent (301/308): the feed has moved.
    pub moved_permanently_to: Option<String>,
}

const MAX_REDIRECTS: usize = 8;

pub fn build_client(s: &FetchSettings) -> anyhow::Result<Client> {
    let mut b = Client::builder()
        .user_agent(
            s.user_agent
                .clone()
                .unwrap_or_else(|| DEFAULT_USER_AGENT.to_string()),
        )
        .timeout(Duration::from_secs(s.request_timeout_secs.max(5)))
        .connect_timeout(Duration::from_secs(10))
        .pool_idle_timeout(Duration::from_secs(30))
        // Redirects are followed manually in `fetch` to detect permanent moves.
        .redirect(reqwest::redirect::Policy::none())
        .dns_resolver(crate::net::resolver());
    if let Some(p) = s.proxy.as_deref().filter(|p| !p.is_empty()) {
        b = b.proxy(reqwest::Proxy::all(p)?);
    }
    Ok(b.build()?)
}

pub async fn fetch(
    client: &Client,
    url: &str,
    etag: Option<&str>,
    last_modified: Option<&str>,
) -> Result<FetchOutcome, FetchError> {
    let mut current = url::Url::parse(url).map_err(|e| FetchError::Request(e.to_string()))?;
    let mut all_permanent = true;
    let mut hops = 0;
    let resp = loop {
        crate::net::check_url(&current).map_err(FetchError::Request)?;
        let mut req = client.get(current.clone()).header(
            header::ACCEPT,
            "application/rss+xml, application/atom+xml, application/feed+json, application/json;q=0.9, \
             application/xml;q=0.9, text/xml;q=0.9, text/html;q=0.8, */*;q=0.5",
        );
        // Validators only apply to the URL they were issued for.
        if hops == 0 {
            if let Some(e) = etag {
                req = req.header(header::IF_NONE_MATCH, e);
            }
            if let Some(lm) = last_modified {
                req = req.header(header::IF_MODIFIED_SINCE, lm);
            }
        }
        let resp = req.send().await?;
        let status = resp.status();
        if !status.is_redirection() || status == StatusCode::NOT_MODIFIED {
            break resp;
        }
        let Some(next) = resp
            .headers()
            .get(header::LOCATION)
            .and_then(|v| v.to_str().ok())
            .and_then(|l| current.join(l).ok())
        else {
            break resp;
        };
        if !matches!(next.scheme(), "http" | "https") {
            return Err(FetchError::Request(format!(
                "redirect to unsupported URL scheme: {}",
                next.scheme()
            )));
        }
        hops += 1;
        if hops > MAX_REDIRECTS {
            return Err(FetchError::TooManyRedirects);
        }
        all_permanent &= matches!(
            status,
            StatusCode::MOVED_PERMANENTLY | StatusCode::PERMANENT_REDIRECT
        );
        current = next;
    };
    let status = resp.status();
    let headers = resp.headers().clone();
    let max_age = headers
        .get(header::CACHE_CONTROL)
        .and_then(|v| v.to_str().ok())
        .and_then(parse_max_age);
    if status == StatusCode::NOT_MODIFIED {
        return Ok(FetchOutcome::NotModified { max_age });
    }
    if !status.is_success() {
        let retry_after = headers
            .get(header::RETRY_AFTER)
            .and_then(|v| v.to_str().ok())
            .and_then(parse_retry_after);
        return Err(FetchError::Status {
            status,
            retry_after,
        });
    }
    let final_url = resp.url().to_string();
    let final_url_for_move = final_url.clone();
    if resp
        .content_length()
        .is_some_and(|l| l as usize > MAX_BODY_BYTES)
    {
        return Err(FetchError::TooLarge);
    }
    let mut body = BytesMut::new();
    let mut stream = resp.bytes_stream();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk?;
        if body.len() + chunk.len() > MAX_BODY_BYTES {
            return Err(FetchError::TooLarge);
        }
        body.extend_from_slice(&chunk);
    }
    let header_str = |h: header::HeaderName| {
        headers
            .get(h)
            .and_then(|v| v.to_str().ok())
            .map(String::from)
    };
    Ok(FetchOutcome::Fetched(Fetched {
        body: body.freeze(),
        final_url,
        content_type: header_str(header::CONTENT_TYPE),
        etag: header_str(header::ETAG),
        last_modified: header_str(header::LAST_MODIFIED),
        max_age,
        moved_permanently_to: (hops > 0 && all_permanent).then_some(final_url_for_move),
    }))
}

/// `Retry-After: 120` or an HTTP date → seconds from now (never negative).
fn parse_retry_after(v: &str) -> Option<i64> {
    let v = v.trim();
    if let Ok(secs) = v.parse::<i64>() {
        return Some(secs.max(0));
    }
    let when = chrono::DateTime::parse_from_rfc2822(v).ok()?;
    Some((when.timestamp() - chrono::Utc::now().timestamp()).max(0))
}

fn parse_max_age(cc: &str) -> Option<i64> {
    cc.split(',').find_map(|d| {
        let d = d.trim();
        d.strip_prefix("max-age=")
            .or_else(|| d.strip_prefix("s-maxage="))
            .and_then(|v| v.parse().ok())
    })
}

#[cfg(test)]
mod tests {
    #[test]
    fn max_age() {
        assert_eq!(super::parse_max_age("public, max-age=600"), Some(600));
        assert_eq!(super::parse_max_age("no-cache"), None);
    }

    #[test]
    fn retry_after() {
        assert_eq!(super::parse_retry_after("120"), Some(120));
        assert_eq!(
            super::parse_retry_after("Wed, 21 Oct 2015 07:28:00 GMT"),
            Some(0)
        );
        let future = (chrono::Utc::now() + chrono::Duration::seconds(3600)).to_rfc2822();
        let secs = super::parse_retry_after(&future).unwrap();
        assert!((3590..=3600).contains(&secs));
        assert_eq!(super::parse_retry_after("soon"), None);
    }
}
