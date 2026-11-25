//! HTTP fetching with conditional GET, size limits and cache hints.

use std::time::Duration;

use bytes::{Bytes, BytesMut};
use futures::StreamExt;
use lumen_db::settings::FetchSettings;
use reqwest::{Client, StatusCode, header};

pub const DEFAULT_USER_AGENT: &str = concat!(
    "Lumen/",
    env!("CARGO_PKG_VERSION"),
    " (+https://github.com/lumen-reader/lumen; RSS reader)"
);

/// Feeds and pages larger than this are rejected.
pub const MAX_BODY_BYTES: usize = 25 * 1024 * 1024;

#[derive(Debug, thiserror::Error)]
pub enum FetchError {
    #[error("HTTP {0}")]
    Status(StatusCode),
    #[error("response larger than {} MB", MAX_BODY_BYTES / 1024 / 1024)]
    TooLarge,
    #[error("{0}")]
    Request(String),
}

impl From<reqwest::Error> for FetchError {
    fn from(e: reqwest::Error) -> Self {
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
}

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
        .redirect(reqwest::redirect::Policy::limited(8));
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
    let mut req = client.get(url).header(
        header::ACCEPT,
        "application/rss+xml, application/atom+xml, application/feed+json, application/json;q=0.9, \
         application/xml;q=0.9, text/xml;q=0.9, text/html;q=0.8, */*;q=0.5",
    );
    if let Some(e) = etag {
        req = req.header(header::IF_NONE_MATCH, e);
    }
    if let Some(lm) = last_modified {
        req = req.header(header::IF_MODIFIED_SINCE, lm);
    }
    let resp = req.send().await?;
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
        return Err(FetchError::Status(status));
    }
    let final_url = resp.url().to_string();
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
    }))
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
}
