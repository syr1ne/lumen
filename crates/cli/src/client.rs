//! A thin HTTP client for the Lumen API. Responses come back as raw JSON so
//! `--json` can print exactly what the server sent.

use std::{fmt, time::Duration};

use anyhow::{Context, Result, bail};
use reqwest::{Method, RequestBuilder, header};
use serde_json::Value;
use url::Url;

/// An error response from the API (`{"error": "...", "message": "..."}`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApiError {
    pub status: u16,
    pub code: Option<String>,
    pub message: String,
}

impl fmt::Display for ApiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for ApiError {}

pub const NOT_SIGNED_IN: &str = "not signed in; run `lumen login`";

impl ApiError {
    /// Build the error for a failed request to `path`.
    pub fn from_response(status: u16, path: &str, body: &[u8]) -> Self {
        let parsed: Option<Value> = serde_json::from_slice(body).ok();
        let field = |k: &str| {
            parsed
                .as_ref()
                .and_then(|v| v.get(k))
                .and_then(Value::as_str)
                .map(str::to_string)
        };
        let code = field("error");
        // A 401 outside sign-in means the token is missing, wrong or revoked.
        let message = if status == 401 && !path.starts_with("/api/auth/") {
            NOT_SIGNED_IN.to_string()
        } else if let Some(m) = field("message").filter(|m| !m.is_empty()) {
            m
        } else {
            let text = String::from_utf8_lossy(body);
            let text = text.trim();
            if text.is_empty() || text.starts_with('<') {
                format!("the server answered HTTP {status}")
            } else {
                format!(
                    "the server answered HTTP {status}: {}",
                    crate::output::truncate(text, 200)
                )
            }
        };
        Self {
            status,
            code,
            message,
        }
    }
}

#[derive(Debug, Clone)]
pub struct Client {
    http: reqwest::Client,
    base: Url,
    token: Option<String>,
}

impl Client {
    pub fn new(server: &str, token: Option<String>) -> Result<Self> {
        // A trailing slash keeps a sub-path (`https://host/lumen/`) when joining.
        let base = format!("{}/", server.trim().trim_end_matches('/'));
        let base = Url::parse(&base).with_context(|| format!("invalid server URL `{server}`"))?;
        if !matches!(base.scheme(), "http" | "https") {
            bail!("the server URL must start with http:// or https://");
        }
        let http = reqwest::Client::builder()
            .user_agent(concat!("lumen-cli/", env!("CARGO_PKG_VERSION")))
            .connect_timeout(Duration::from_secs(15))
            // Full-text extraction and a waited refresh fetch remote pages.
            .timeout(Duration::from_secs(180))
            .build()?;
        Ok(Self { http, base, token })
    }

    pub fn server(&self) -> &str {
        self.base.as_str().trim_end_matches('/')
    }

    pub fn has_token(&self) -> bool {
        self.token.is_some()
    }

    fn request(&self, method: Method, path: &str) -> Result<RequestBuilder> {
        let url = self
            .base
            .join(path.trim_start_matches('/'))
            .with_context(|| format!("invalid API path {path}"))?;
        let mut rb = self.http.request(method, url);
        if let Some(t) = &self.token {
            rb = rb.bearer_auth(t);
        }
        Ok(rb)
    }

    async fn send(&self, rb: RequestBuilder, path: &str) -> Result<Vec<u8>> {
        let resp = rb
            .send()
            .await
            .with_context(|| format!("could not reach the Lumen server at {}", self.server()))?;
        let status = resp.status();
        let body = resp
            .bytes()
            .await
            .context("the server's response was cut off")?;
        if !status.is_success() {
            // Strip the query string so the auth check sees the bare path.
            let bare = path.split('?').next().unwrap_or(path);
            return Err(ApiError::from_response(status.as_u16(), bare, &body).into());
        }
        Ok(body.to_vec())
    }

    fn json(body: &[u8]) -> Result<Value> {
        if body.is_empty() {
            return Ok(Value::Null);
        }
        serde_json::from_slice(body).context("the server's response was not JSON")
    }

    pub async fn get(&self, path: &str) -> Result<Value> {
        let rb = self.request(Method::GET, path)?;
        Self::json(&self.send(rb, path).await?)
    }

    pub async fn get_text(&self, path: &str) -> Result<String> {
        let rb = self.request(Method::GET, path)?;
        let body = self.send(rb, path).await?;
        String::from_utf8(body).context("the server's response was not UTF-8")
    }

    pub async fn post(&self, path: &str, body: &Value) -> Result<Value> {
        let rb = self.request(Method::POST, path)?.json(body);
        Self::json(&self.send(rb, path).await?)
    }

    pub async fn post_raw(&self, path: &str, content_type: &str, body: String) -> Result<Value> {
        let rb = self
            .request(Method::POST, path)?
            .header(header::CONTENT_TYPE, content_type)
            .body(body);
        Self::json(&self.send(rb, path).await?)
    }

    pub async fn delete(&self, path: &str) -> Result<Value> {
        let rb = self.request(Method::DELETE, path)?;
        Self::json(&self.send(rb, path).await?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn api_message_is_used() {
        let e = ApiError::from_response(
            409,
            "/api/feeds",
            br#"{"error":"conflict","message":"already subscribed"}"#,
        );
        assert_eq!(e.to_string(), "already subscribed");
        assert_eq!(e.code.as_deref(), Some("conflict"));
        assert_eq!(e.status, 409);
    }

    #[test]
    fn unauthorized_means_not_signed_in_except_when_signing_in() {
        let body = br#"{"error":"unauthorized","message":"sign in first"}"#;
        assert_eq!(
            ApiError::from_response(401, "/api/tree", body).to_string(),
            NOT_SIGNED_IN
        );
        let body = br#"{"error":"unauthorized","message":"wrong email or password"}"#;
        assert_eq!(
            ApiError::from_response(401, "/api/auth/token", body).to_string(),
            "wrong email or password"
        );
    }

    #[test]
    fn non_json_errors_are_described() {
        let e = ApiError::from_response(502, "/api/tree", b"<html>Bad gateway</html>");
        assert_eq!(e.to_string(), "the server answered HTTP 502");
        let e = ApiError::from_response(500, "/api/tree", b"boom");
        assert_eq!(e.to_string(), "the server answered HTTP 500: boom");
    }

    #[test]
    fn base_url_keeps_sub_paths() {
        let c = Client::new("https://host.example/lumen/", None).unwrap();
        assert_eq!(c.server(), "https://host.example/lumen");
        let url = c
            .request(Method::GET, "/api/tree")
            .unwrap()
            .build()
            .unwrap();
        assert_eq!(url.url().as_str(), "https://host.example/lumen/api/tree");
        assert!(Client::new("ftp://host", None).is_err());
        assert!(Client::new("not a url", None).is_err());
    }

    #[test]
    fn bearer_token_is_sent() {
        let c = Client::new("http://127.0.0.1:1", Some("lmn_x".into())).unwrap();
        let req = c
            .request(Method::GET, "/api/tree")
            .unwrap()
            .build()
            .unwrap();
        assert_eq!(
            req.headers()
                .get(header::AUTHORIZATION)
                .unwrap()
                .to_str()
                .unwrap(),
            "Bearer lmn_x"
        );
    }
}
