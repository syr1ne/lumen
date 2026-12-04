//! The connection to the Lumen server. The web view sends every API call
//! through the `api_request` command; this module performs it with the
//! device token, which only Rust ever holds:
//!
//! - Only `/api/v1/…` paths, standard methods and content headers pass;
//!   cookies or `Authorization` from the page are dropped.
//! - Sign-in and sign-up get a `device_name`, and the token in the reply is
//!   moved to the keychain and blanked before the page sees the body.
//! - Signing out, or a 401 `unauthorized` on a request that carried the
//!   token (revoked elsewhere), forgets the token.
//! - Nothing goes to a server over plain `http://` on another computer (an
//!   address an older version saved): no token, no password (lu-2ly).

use std::{collections::HashMap, sync::Arc, time::Duration};

use reqwest::{Client, Method, StatusCode, header};
use serde::{Deserialize, Serialize};
use tokio::sync::RwLock;

use crate::{config, keychain::TokenStore};

/// Largest response passed to the page.
const MAX_BODY: usize = 32 * 1024 * 1024;

/// How long the shell's own calls (unread count, OPML export) may take.
const GET_TIMEOUT: Duration = Duration::from_secs(30);
/// For files the shell saves (a picture's original, up to 64 MB), and for
/// the account's data export to start arriving.
const FILE_TIMEOUT: Duration = Duration::from_secs(300);

const LOGIN: &str = "/api/v1/auth/login";
const SIGNUP: &str = "/api/v1/auth/signup";
const LOGOUT: &str = "/api/v1/auth/logout";

#[derive(Debug, Clone, Deserialize)]
pub struct ShellRequest {
    pub method: String,
    pub path: String,
    #[serde(default)]
    pub headers: HashMap<String, String>,
    pub body: Option<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct ShellResponse {
    pub status: u16,
    pub headers: HashMap<String, String>,
    pub body: String,
}

/// What a request changed about the sign-in state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuthChange {
    None,
    SignedIn,
    SignedOut,
}

pub struct Connection {
    base: url::Url,
    /// `https://`, or plain `http://` to this computer
    /// ([`config::is_secure`]). Otherwise nothing is sent.
    secure: bool,
    http: Client,
    store: Arc<dyn TokenStore>,
    token: RwLock<Option<String>>,
}

/// A client with sane timeouts; redirects aren't followed (an API never
/// redirects, and following one could carry the token elsewhere).
pub fn http_client() -> Client {
    Client::builder()
        .user_agent(concat!("Lumen-Desktop/", env!("CARGO_PKG_VERSION")))
        .connect_timeout(Duration::from_secs(10))
        // Finds dead connections (after sleep, or a network change) sooner.
        .tcp_keepalive(Duration::from_secs(30))
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .expect("the HTTP client builds")
}

/// Checks a server answers like Lumen (`GET /api/v1/meta`, API version 1)
/// and returns its meta document.
pub async fn check_server(http: &Client, base: &url::Url) -> Result<serde_json::Value, String> {
    let url = base.join("api/v1/meta").expect("static path");
    let resp = http
        .get(url)
        .timeout(Duration::from_secs(15))
        .send()
        .await
        .map_err(|e| format!("couldn't reach the server: {}", without_url(&e)))?;
    if !resp.status().is_success() {
        return Err(format!(
            "that address isn't a Lumen server (it answered {})",
            resp.status()
        ));
    }
    let meta: serde_json::Value = resp
        .json()
        .await
        .map_err(|_| "that address isn't a Lumen server".to_string())?;
    match meta.get("api_version").and_then(serde_json::Value::as_u64) {
        Some(1) => Ok(meta),
        Some(v) => Err(format!(
            "this app speaks API v1 but the server speaks v{v}; update the app"
        )),
        None => Err("that address isn't a Lumen server".into()),
    }
}

fn without_url(e: &reqwest::Error) -> String {
    let e = e.to_string();
    // reqwest appends " for url (…)"; the address is already on screen.
    e.split(" for url").next().unwrap_or(&e).to_owned()
}

/// Is this a path the page may call? No route takes text in its path, so a
/// percent-escape before the query is refused: a proxy that decodes paths
/// could otherwise turn `%2f`/`%2e` into another route, and an encoded
/// `logi%6E` would slip past the sign-in and sign-out handling.
pub fn allowed_path(path: &str) -> bool {
    let route = path.split_once('?').map_or(path, |(route, _)| route);
    path.starts_with("/api/v1/")
        && !route.contains('%')
        && !path.contains("..")
        && !path.contains("//")
        && !path.contains('\\')
        && !path.contains('#')
        && path.chars().all(|c| c.is_ascii_graphic())
}

/// Resolves an allowed path against the server's base URL. The `url` crate
/// turns `%2e%2e` into `..`, so the result is checked again: same origin,
/// still under `/api/v1/`.
fn api_url(base: &url::Url, path: &str) -> Result<url::Url, String> {
    let url = base
        .join(path.trim_start_matches('/'))
        .map_err(|_| "bad path".to_string())?;
    let prefix = base.join("api/v1/").expect("static path");
    if url.origin() != base.origin() || !url.path().starts_with(prefix.path()) {
        return Err("the app only talks to /api/v1 on your server".into());
    }
    Ok(url)
}

/// `path` is the parsed URL's path (no query).
fn is_sign_in(method: &Method, path: &str) -> bool {
    method == Method::POST && (path == LOGIN || path == SIGNUP)
}

/// Is this 401 the server saying the token is no good (rather than, say, a
/// wrong current password)?
fn token_rejected(status: StatusCode, body: &str) -> bool {
    status == StatusCode::UNAUTHORIZED
        && serde_json::from_str::<serde_json::Value>(body)
            .ok()
            .and_then(|v| v.get("error")?.as_str().map(|e| e == "unauthorized"))
            .unwrap_or(false)
}

impl Connection {
    pub fn new(base: url::Url, http: Client, store: Arc<dyn TokenStore>) -> Self {
        let secure = config::is_secure(&base);
        // The keychain entry stays where it is; it just isn't used.
        let token = if secure {
            store.get(&origin(&base))
        } else {
            None
        };
        Self {
            base,
            secure,
            http,
            store,
            token: RwLock::new(token),
        }
    }

    #[cfg(test)]
    pub fn base(&self) -> &url::Url {
        &self.base
    }

    pub async fn signed_in(&self) -> bool {
        self.token.read().await.is_some()
    }

    pub async fn forget_token(&self) {
        *self.token.write().await = None;
        if self.secure {
            self.store.delete(&origin(&self.base));
        }
    }

    /// Forgets `rejected` if it is still the token in use. A request that
    /// was sent before a new sign-in and comes back 401 mustn't take the
    /// new token with it.
    async fn forget_rejected(&self, rejected: &str) -> bool {
        let mut token = self.token.write().await;
        if token.as_deref() != Some(rejected) {
            return false;
        }
        *token = None;
        drop(token);
        self.store.delete(&origin(&self.base));
        true
    }

    /// After a 401 to one of the shell's own requests (sent with `used`):
    /// forgets the token when the server says it is no good, as
    /// `api_request` does, rather than for any 401 (a proxy's, say).
    async fn on_unauthorized(&self, used: &str, resp: reqwest::Response) -> String {
        let body = read_capped(resp, 64 * 1024).await.unwrap_or_default();
        if token_rejected(StatusCode::UNAUTHORIZED, &String::from_utf8_lossy(&body)) {
            self.forget_rejected(used).await;
        }
        "signed out".into()
    }

    async fn bearer(&self) -> Option<String> {
        if !self.secure {
            return None;
        }
        self.token.read().await.clone()
    }

    /// Performs a request for the page.
    pub async fn request(
        &self,
        req: ShellRequest,
        device_name: &str,
    ) -> Result<(ShellResponse, AuthChange), String> {
        if !self.secure {
            return Err(config::NEEDS_HTTPS.into());
        }
        if !allowed_path(&req.path) {
            return Err("the app only talks to /api/v1 on your server".into());
        }
        let method = match req.method.to_ascii_uppercase().as_str() {
            "GET" => Method::GET,
            "POST" => Method::POST,
            "PUT" => Method::PUT,
            "PATCH" => Method::PATCH,
            "DELETE" => Method::DELETE,
            other => return Err(format!("method {other} isn't allowed")),
        };
        let url = api_url(&self.base, &req.path)?;
        let sign_in = is_sign_in(&method, url.path());
        let sign_out = method == Method::POST && url.path() == LOGOUT;
        let mut body = req.body;
        // The account signing in: the server knows devices per account, so
        // the keychain keeps one key per server and username.
        let key_entry = if sign_in {
            sign_in_username(body.as_deref()).map(|u| device_key_entry(&self.base, &u))
        } else {
            None
        };
        if sign_in {
            let key = key_entry.as_deref().and_then(|e| self.store.get(e));
            body = Some(with_device_name(
                body.as_deref(),
                device_name,
                key.as_deref(),
            )?);
        }
        let mut builder = self.http.request(method.clone(), url);
        for (name, value) in &req.headers {
            let lower = name.to_ascii_lowercase();
            if matches!(
                lower.as_str(),
                "content-type" | "accept" | "accept-language"
            ) {
                builder = builder.header(lower, value);
            }
        }
        let token = if sign_in { None } else { self.bearer().await };
        if let Some(t) = &token {
            builder = builder.bearer_auth(t);
        }
        if let Some(b) = body {
            builder = builder.body(b);
        }
        // Event streams go through `events.rs`, not here.
        let resp = builder
            .timeout(Duration::from_secs(120))
            .send()
            .await
            .map_err(|e| format!("couldn't reach the server: {}", without_url(&e)))?;
        let status = resp.status();
        let mut headers = HashMap::new();
        for name in [header::CONTENT_TYPE, header::CONTENT_DISPOSITION] {
            if let Some(v) = resp.headers().get(&name).and_then(|v| v.to_str().ok()) {
                headers.insert(name.as_str().to_owned(), v.to_owned());
            }
        }
        let bytes = read_capped(resp, MAX_BODY).await?;
        let mut text = String::from_utf8_lossy(&bytes).into_owned();
        let mut change = AuthChange::None;

        if sign_in && status.is_success() {
            let mut json: serde_json::Value =
                serde_json::from_str(&text).map_err(|_| "unexpected sign-in answer".to_string())?;
            let new_token = json
                .get("token")
                .and_then(serde_json::Value::as_str)
                .map(str::to_owned)
                .ok_or("the server didn't issue a device token")?;
            self.store.set(&origin(&self.base), &new_token)?;
            *self.token.write().await = Some(new_token);
            json["token"] = serde_json::Value::Null;
            // This computer's known-device key for the account: kept (also
            // after signing out) so a later sign-in isn't stopped by a lock
            // strangers' guesses put on the account. Never shown to the page.
            if let Some(key) = json.get("device_key").and_then(serde_json::Value::as_str)
                && let Some(entry) = &key_entry
                && let Err(e) = self.store.set(entry, key)
            {
                tracing::warn!(error = %e, "couldn't save the device key");
            }
            json["device_key"] = serde_json::Value::Null;
            text = json.to_string();
            change = AuthChange::SignedIn;
        } else if sign_out {
            self.forget_token().await;
            change = AuthChange::SignedOut;
        } else if let Some(used) = &token
            && token_rejected(status, &text)
            && self.forget_rejected(used).await
        {
            // Revoked from another device, or the account was disabled.
            change = AuthChange::SignedOut;
        }
        Ok((
            ShellResponse {
                status: status.as_u16(),
                headers,
                body: text,
            },
            change,
        ))
    }

    /// `GET` an API path with the token (used by the shell itself). The
    /// timeout covers reading the body too.
    pub async fn get(&self, path: &str) -> Result<reqwest::Response, String> {
        let token = self.bearer().await.ok_or("not signed in")?;
        let url = api_url(&self.base, path)?;
        self.http
            .get(url)
            .bearer_auth(token)
            .timeout(GET_TIMEOUT)
            .send()
            .await
            .map_err(|e| without_url(&e))
    }

    /// `GET` a file (a picture's original to save) with the token: a longer
    /// timeout than [`Self::get`], for large files. A 401 that rejects the
    /// token signs out.
    pub async fn get_file(&self, path: &str) -> Result<reqwest::Response, String> {
        let url = api_url(&self.base, path)?;
        self.send_authed(self.http.get(url).timeout(FILE_TIMEOUT))
            .await
    }

    /// `GET` a large file to stream to disk (the account's data): the server
    /// has up to [`FILE_TIMEOUT`] to start answering, and the body has no
    /// overall limit (the caller reads it with a stall timeout). A 401 that
    /// rejects the token signs out.
    pub async fn get_download(&self, path: &str) -> Result<reqwest::Response, String> {
        let url = api_url(&self.base, path)?;
        tokio::time::timeout(FILE_TIMEOUT, self.send_authed(self.http.get(url)))
            .await
            .map_err(|_| "the server took too long to answer".to_string())?
    }

    /// `POST` JSON to an API path with the token (the tray's "Refresh all").
    pub async fn post_json(
        &self,
        path: &str,
        body: &serde_json::Value,
    ) -> Result<reqwest::Response, String> {
        let url = api_url(&self.base, path)?;
        self.send_authed(self.http.post(url).json(body).timeout(GET_TIMEOUT))
            .await
    }

    /// Sends one of the shell's own requests with the token. A 401 is an
    /// error (see [`Self::on_unauthorized`]).
    async fn send_authed(
        &self,
        builder: reqwest::RequestBuilder,
    ) -> Result<reqwest::Response, String> {
        let token = self.bearer().await.ok_or("not signed in")?;
        let resp = builder
            .bearer_auth(&token)
            .send()
            .await
            .map_err(|e| without_url(&e))?;
        if resp.status() == StatusCode::UNAUTHORIZED {
            return Err(self.on_unauthorized(&token, resp).await);
        }
        Ok(resp)
    }

    /// Asks the server to fetch every feed now (`POST /api/v1/refresh`);
    /// returns how many it queued. New entries arrive as live events.
    pub async fn refresh_all(&self) -> Result<u64, String> {
        let resp = self
            .post_json("/api/v1/refresh", &serde_json::json!({}))
            .await?;
        if !resp.status().is_success() {
            return Err(format!("the server answered {}", resp.status()));
        }
        let v: serde_json::Value = resp.json().await.map_err(|e| without_url(&e))?;
        Ok(v.get("queued")
            .and_then(serde_json::Value::as_u64)
            .unwrap_or(0))
    }

    /// The live event stream (no overall timeout: it stays open).
    pub async fn open_events(&self) -> Result<reqwest::Response, String> {
        let url = self.base.join("api/v1/events").expect("static path");
        let resp = self
            .send_authed(
                self.http
                    .get(url)
                    .header(header::ACCEPT, "text/event-stream"),
            )
            .await?;
        if !resp.status().is_success() {
            return Err(format!("the server answered {}", resp.status()));
        }
        Ok(resp)
    }

    /// Total unread entries across the library (for the tray and badge).
    pub async fn unread_total(&self) -> Result<u32, String> {
        #[derive(Deserialize)]
        struct Sub {
            unread_count: u64,
        }
        #[derive(Deserialize)]
        struct Library {
            subscriptions: Vec<Sub>,
        }
        let url = api_url(&self.base, "/api/v1/library")?;
        let resp = self
            .send_authed(self.http.get(url).timeout(GET_TIMEOUT))
            .await?;
        if !resp.status().is_success() {
            return Err(format!("the server answered {}", resp.status()));
        }
        let lib: Library = resp.json().await.map_err(|e| without_url(&e))?;
        let total: u64 = lib.subscriptions.iter().map(|s| s.unread_count).sum();
        Ok(u32::try_from(total).unwrap_or(u32::MAX))
    }
}

/// Reads a body of at most `max` bytes, without holding more than that in
/// memory if the server sends more.
pub async fn read_capped(mut resp: reqwest::Response, max: usize) -> Result<Vec<u8>, String> {
    if resp.content_length().is_some_and(|n| n > max as u64) {
        return Err("the server's answer is too large".into());
    }
    let mut body = Vec::new();
    while let Some(chunk) = resp
        .chunk()
        .await
        .map_err(|e| format!("the server's answer broke off: {}", without_url(&e)))?
    {
        if body.len() + chunk.len() > max {
            return Err("the server's answer is too large".into());
        }
        body.extend_from_slice(&chunk);
    }
    Ok(body)
}

/// The server's origin as the keychain account name.
pub fn origin(base: &url::Url) -> String {
    base.origin().ascii_serialization()
}

/// The keychain entry holding this computer's known-device key for one
/// account on a server (usernames compare case-insensitively).
fn device_key_entry(base: &url::Url, username: &str) -> String {
    format!(
        "{} device-key {}",
        origin(base),
        username.trim().to_lowercase()
    )
}

/// The username a sign-in or sign-up form names, if any.
fn sign_in_username(body: Option<&str>) -> Option<String> {
    let json: serde_json::Value = serde_json::from_str(body?).ok()?;
    let name = json.get("username")?.as_str()?.trim();
    (!name.is_empty()).then(|| name.to_owned())
}

/// The sign-in form as sent: with this computer's name and its known-device
/// key (only the shell's own; the page can't supply one).
fn with_device_name(
    body: Option<&str>,
    device_name: &str,
    device_key: Option<&str>,
) -> Result<String, String> {
    let mut json: serde_json::Value = serde_json::from_str(body.unwrap_or("{}"))
        .map_err(|_| "the sign-in form was malformed".to_string())?;
    let obj = json
        .as_object_mut()
        .ok_or("the sign-in form was malformed")?;
    obj.insert("device_name".into(), device_name.into());
    match device_key {
        Some(key) => obj.insert("device_key".into(), key.into()),
        None => obj.remove("device_key"),
    };
    Ok(json.to_string())
}

/// What this computer is called in the account's device list.
pub fn device_name() -> String {
    let os = match std::env::consts::OS {
        "macos" => "macOS",
        "windows" => "Windows",
        "linux" => "Linux",
        other => other,
    };
    format!("Lumen desktop ({os})")
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use wiremock::{
        Mock, MockServer, ResponseTemplate,
        matchers::{body_partial_json, header, header_exists, method, path},
    };

    use super::*;
    use crate::keychain::MemoryStore;

    fn req(m: &str, p: &str, body: Option<serde_json::Value>) -> ShellRequest {
        ShellRequest {
            method: m.into(),
            path: p.into(),
            headers: HashMap::from([
                ("content-type".into(), "application/json".into()),
                ("cookie".into(), "lumen_session=stolen".into()),
                ("authorization".into(), "Bearer from-page".into()),
            ]),
            body: body.map(|b| b.to_string()),
        }
    }

    async fn setup() -> (MockServer, Connection, Arc<MemoryStore>) {
        let server = MockServer::start().await;
        let base = url::Url::parse(&format!("{}/", server.uri())).unwrap();
        let store = Arc::new(MemoryStore::default());
        let conn = Connection::new(base, http_client(), store.clone());
        (server, conn, store)
    }

    #[test]
    fn path_guard() {
        assert!(allowed_path("/api/v1/entries?unread=true"));
        assert!(allowed_path("/api/v1/entries?q=caf%C3%A9%20au%20lait"));
        for bad in [
            "/api/v2/x",
            "/api/v1/../admin",
            "https://evil.example/api/v1/x",
            "//evil.example/api/v1/",
            "/api/v1/x\\y",
            "/api/v1/x y",
            "/other",
            "/api/v1/%2e%2e%2f%2e%2e%2fadmin",
            "/api/v1/auth/logi%6E",
        ] {
            assert!(!allowed_path(bad), "{bad}");
        }
    }

    #[test]
    fn encoded_dots_cant_leave_the_api() {
        let base = url::Url::parse("https://reader.example/").unwrap();
        for bad in [
            "/api/v1/%2e%2e/%2e%2e/admin",
            "/api/v1/%2E%2E/%2E%2E/admin",
            "/api/v1/.%2e/x",
            "/api/v1/%2e%2E/",
        ] {
            assert!(!allowed_path(bad), "{bad}");
            assert!(api_url(&base, bad).is_err(), "{bad}");
        }
        assert_eq!(
            api_url(&base, "/api/v1/entries?unread=true")
                .unwrap()
                .as_str(),
            "https://reader.example/api/v1/entries?unread=true"
        );
        // Dots that stay inside the API are harmless.
        assert_eq!(
            api_url(&base, "/api/v1/x/%2e%2e/meta").unwrap().path(),
            "/api/v1/meta"
        );
    }

    #[tokio::test]
    async fn encoded_dots_never_carry_the_token() {
        let (server, conn, store) = setup().await;
        store.set(&origin(conn.base()), "lmn_kept").unwrap();
        let conn = Connection::new(conn.base().clone(), http_client(), store.clone());
        Mock::given(wiremock::matchers::any())
            .respond_with(ResponseTemplate::new(200))
            .expect(0)
            .mount(&server)
            .await;
        for p in ["/api/v1/%2e%2e/%2e%2e/admin", "/api/v1/%2E%2E/%2E%2E/admin"] {
            assert!(conn.request(req("GET", p, None), "d").await.is_err(), "{p}");
        }
    }

    /// A proxy that decodes paths before routing would send these to the
    /// server's sign-in and sign-out, which the shell (comparing the path
    /// as written) wouldn't recognise: a sign-in's token would reach the
    /// page, a sign-out would leave the token in use (lu-f9x).
    #[tokio::test]
    async fn escaped_sign_in_and_sign_out_never_leave_the_shell() {
        let (server, conn, store) = setup().await;
        store.set(&origin(conn.base()), "lmn_kept").unwrap();
        let conn = Connection::new(conn.base().clone(), http_client(), store.clone());
        Mock::given(wiremock::matchers::any())
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({"token": "lmn_secret"})))
            .expect(0)
            .mount(&server)
            .await;
        for p in [
            "/api/v1/auth/%6cogin",
            "/api/v1/auth/%6Cogin",
            "/api/v1/auth/logi%6e",
            "/api/v1/auth/%73ignup",
            "/api/v1/%61uth/login",
            "/api/v1/auth/logou%74",
            "/api/v1/auth/logout%2F",
            "/api/v1/auth/login%3Fx",
        ] {
            let form = Some(json!({"username": "alpha", "password": "pw"}));
            assert!(
                conn.request(req("POST", p, form), "d").await.is_err(),
                "{p}"
            );
        }
        assert!(conn.signed_in().await);
        assert_eq!(store.get(&origin(conn.base())).as_deref(), Some("lmn_kept"));
    }

    #[tokio::test]
    async fn sign_in_with_a_query_is_still_sign_in() {
        let (server, conn, store) = setup().await;
        store.set(&origin(conn.base()), "lmn_old").unwrap();
        let conn = Connection::new(conn.base().clone(), http_client(), store.clone());
        // Sign-in must not carry the old token.
        Mock::given(header_exists("authorization"))
            .respond_with(ResponseTemplate::new(500))
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path("/api/v1/auth/login"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(json!({"user": {"id": 1}, "token": "lmn_secret"})),
            )
            .mount(&server)
            .await;
        let (resp, change) = conn
            .request(
                req(
                    "POST",
                    "/api/v1/auth/login?x",
                    Some(json!({"username": "alpha"})),
                ),
                "d",
            )
            .await
            .unwrap();
        assert_eq!(resp.status, 200, "{}", resp.body);
        assert_eq!(change, AuthChange::SignedIn);
        assert!(!resp.body.contains("lmn_secret"));
        assert_eq!(
            store.get(&origin(conn.base())).as_deref(),
            Some("lmn_secret")
        );
    }

    #[tokio::test]
    async fn sign_out_with_a_query_is_still_sign_out() {
        let (server, conn, store) = setup().await;
        store.set(&origin(conn.base()), "lmn_old").unwrap();
        let conn = Connection::new(conn.base().clone(), http_client(), store.clone());
        Mock::given(path("/api/v1/auth/logout"))
            .respond_with(ResponseTemplate::new(204))
            .mount(&server)
            .await;
        let (_, change) = conn
            .request(req("POST", "/api/v1/auth/logout?x", None), "d")
            .await
            .unwrap();
        assert_eq!(change, AuthChange::SignedOut);
        assert!(!conn.signed_in().await);
        assert!(store.get(&origin(conn.base())).is_none());
    }

    #[tokio::test]
    async fn a_wrong_current_password_keeps_the_token() {
        let (server, conn, store) = setup().await;
        store.set(&origin(conn.base()), "lmn_kept").unwrap();
        let conn = Connection::new(conn.base().clone(), http_client(), store.clone());
        Mock::given(path("/api/v1/account/password"))
            .respond_with(ResponseTemplate::new(401).set_body_json(
                json!({"error": "bad_credentials", "message": "the current password is wrong"}),
            ))
            .mount(&server)
            .await;
        let (resp, change) = conn
            .request(
                req(
                    "POST",
                    "/api/v1/account/password",
                    Some(json!({"current": "x", "new": "y"})),
                ),
                "d",
            )
            .await
            .unwrap();
        assert_eq!(resp.status, 401);
        assert_eq!(change, AuthChange::None);
        assert!(conn.signed_in().await);
        assert_eq!(store.get(&origin(conn.base())).as_deref(), Some("lmn_kept"));
    }

    #[tokio::test]
    async fn sign_in_keeps_the_token_out_of_the_page() {
        let (server, conn, store) = setup().await;
        Mock::given(method("POST"))
            .and(path("/api/v1/auth/login"))
            .and(body_partial_json(
                json!({"device_name": device_name(), "username": "alpha"}),
            ))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(json!({"user": {"id": 1}, "token": "lmn_secret"})),
            )
            .mount(&server)
            .await;
        let (resp, change) = conn
            .request(
                req(
                    "POST",
                    "/api/v1/auth/login",
                    Some(json!({"username": "alpha", "password": "x"})),
                ),
                &device_name(),
            )
            .await
            .unwrap();
        assert_eq!(change, AuthChange::SignedIn);
        assert!(!resp.body.contains("lmn_secret"));
        let body: serde_json::Value = serde_json::from_str(&resp.body).unwrap();
        assert!(body["token"].is_null());
        assert_eq!(body["user"]["id"], 1);
        assert_eq!(
            store.get(&origin(conn.base())).as_deref(),
            Some("lmn_secret")
        );
        assert!(conn.signed_in().await);
    }

    #[tokio::test]
    async fn device_key_is_kept_out_of_the_page_and_sent_on_the_next_sign_in() {
        let (server, conn, store) = setup().await;
        // First sign-in: no key yet, and one the page made up isn't sent.
        Mock::given(method("POST"))
            .and(path("/api/v1/auth/login"))
            .and(|r: &wiremock::Request| {
                let b: serde_json::Value = serde_json::from_slice(&r.body).unwrap();
                b.get("device_key").is_none()
            })
            .respond_with(ResponseTemplate::new(200).set_body_json(
                json!({"user": {"id": 1}, "token": "lmn_one", "device_key": "lmd_key"}),
            ))
            .up_to_n_times(1)
            .mount(&server)
            .await;
        let (resp, _) = conn
            .request(
                req(
                    "POST",
                    "/api/v1/auth/login",
                    Some(json!({"username": "alpha", "password": "x", "device_key": "forged"})),
                ),
                &device_name(),
            )
            .await
            .unwrap();
        assert!(!resp.body.contains("lmd_key"));
        let entry = device_key_entry(conn.base(), "alpha");
        assert_eq!(store.get(&entry).as_deref(), Some("lmd_key"));

        // Signing out keeps the device key.
        Mock::given(method("POST"))
            .and(path("/api/v1/auth/logout"))
            .respond_with(ResponseTemplate::new(204))
            .mount(&server)
            .await;
        conn.request(req("POST", "/api/v1/auth/logout", None), &device_name())
            .await
            .unwrap();
        assert!(!conn.signed_in().await);
        assert_eq!(store.get(&entry).as_deref(), Some("lmd_key"));

        // The next sign-in sends it.
        Mock::given(method("POST"))
            .and(path("/api/v1/auth/login"))
            .and(body_partial_json(json!({"device_key": "lmd_key"})))
            .respond_with(ResponseTemplate::new(200).set_body_json(
                json!({"user": {"id": 1}, "token": "lmn_two", "device_key": "lmd_key"}),
            ))
            .mount(&server)
            .await;
        let (_, change) = conn
            .request(
                req(
                    "POST",
                    "/api/v1/auth/login",
                    Some(json!({"username": "ALPHA", "password": "x"})),
                ),
                &device_name(),
            )
            .await
            .unwrap();
        assert_eq!(change, AuthChange::SignedIn);

        // Another account on the same server gets none of alpha's key.
        server.reset().await;
        Mock::given(method("POST"))
            .and(path("/api/v1/auth/login"))
            .and(|r: &wiremock::Request| {
                let b: serde_json::Value = serde_json::from_slice(&r.body).unwrap();
                b.get("device_key").is_none() && b["username"] == "bravo"
            })
            .respond_with(ResponseTemplate::new(200).set_body_json(
                json!({"user": {"id": 2}, "token": "lmn_b", "device_key": "lmd_bravo"}),
            ))
            .expect(1)
            .mount(&server)
            .await;
        let (_, change) = conn
            .request(
                req(
                    "POST",
                    "/api/v1/auth/login",
                    Some(json!({"username": "bravo", "password": "x"})),
                ),
                &device_name(),
            )
            .await
            .unwrap();
        assert_eq!(change, AuthChange::SignedIn);
        // Both keys are kept, each for its own account.
        assert_eq!(store.get(&entry).as_deref(), Some("lmd_key"));
        assert_eq!(
            store
                .get(&device_key_entry(conn.base(), "Bravo"))
                .as_deref(),
            Some("lmd_bravo")
        );
    }

    #[tokio::test]
    async fn requests_carry_the_token_not_the_pages_credentials() {
        let (server, conn, store) = setup().await;
        store.set(&origin(conn.base()), "lmn_kept").unwrap();
        let conn = Connection::new(conn.base().clone(), http_client(), store.clone());
        Mock::given(method("GET"))
            .and(path("/api/v1/library"))
            .and(header("authorization", "Bearer lmn_kept"))
            .respond_with(ResponseTemplate::new(200).set_body_json(
                json!({"folders": [], "subscriptions": [{"unread_count": 3}, {"unread_count": 4}]}),
            ))
            .mount(&server)
            .await;
        // A cookie from the page would show up here; there must be none.
        Mock::given(header_exists("cookie"))
            .respond_with(ResponseTemplate::new(500))
            .mount(&server)
            .await;
        let (resp, change) = conn
            .request(req("GET", "/api/v1/library", None), "d")
            .await
            .unwrap();
        assert_eq!(resp.status, 200, "{}", resp.body);
        assert_eq!(change, AuthChange::None);
        assert_eq!(conn.unread_total().await.unwrap(), 7);
    }

    #[tokio::test]
    async fn revoked_tokens_and_sign_out_are_forgotten() {
        let (server, conn, store) = setup().await;
        store.set(&origin(conn.base()), "lmn_old").unwrap();
        let conn = Connection::new(conn.base().clone(), http_client(), store.clone());
        Mock::given(path("/api/v1/entries"))
            .respond_with(
                ResponseTemplate::new(401).set_body_json(json!({"error": "unauthorized"})),
            )
            .mount(&server)
            .await;
        let (_, change) = conn
            .request(req("GET", "/api/v1/entries", None), "d")
            .await
            .unwrap();
        assert_eq!(change, AuthChange::SignedOut);
        assert!(!conn.signed_in().await);
        assert!(store.get(&origin(conn.base())).is_none());

        store.set(&origin(conn.base()), "lmn_new").unwrap();
        let conn = Connection::new(conn.base().clone(), http_client(), store.clone());
        Mock::given(path("/api/v1/auth/logout"))
            .respond_with(ResponseTemplate::new(204))
            .mount(&server)
            .await;
        let (resp, change) = conn
            .request(req("POST", "/api/v1/auth/logout", None), "d")
            .await
            .unwrap();
        assert_eq!(resp.status, 204);
        assert_eq!(change, AuthChange::SignedOut);
        assert!(store.get(&origin(conn.base())).is_none());
    }

    /// The shell's own requests forget the token only when the server says
    /// it is no good, like `api_request`: a bare 401 (a proxy's) keeps it.
    #[tokio::test]
    async fn the_shells_own_requests_forget_only_rejected_tokens() {
        let (server, conn, store) = setup().await;
        store.set(&origin(conn.base()), "lmn_kept").unwrap();
        let conn = Connection::new(conn.base().clone(), http_client(), store.clone());
        Mock::given(path("/api/v1/library"))
            .respond_with(ResponseTemplate::new(401).set_body_string("proxy says no"))
            .mount(&server)
            .await;
        assert!(conn.unread_total().await.is_err());
        assert!(conn.signed_in().await);
        assert_eq!(store.get(&origin(conn.base())).as_deref(), Some("lmn_kept"));

        server.reset().await;
        Mock::given(path("/api/v1/library"))
            .respond_with(
                ResponseTemplate::new(401).set_body_json(json!({"error": "unauthorized"})),
            )
            .mount(&server)
            .await;
        assert!(conn.unread_total().await.is_err());
        assert!(!conn.signed_in().await);
        assert!(store.get(&origin(conn.base())).is_none());
    }

    /// A 401 to a request sent with an old token doesn't sign out a newer
    /// sign-in.
    #[tokio::test]
    async fn a_late_401_keeps_a_newer_token() {
        let (_server, conn, store) = setup().await;
        store.set(&origin(conn.base()), "lmn_old").unwrap();
        let conn = Connection::new(conn.base().clone(), http_client(), store.clone());
        // Signed in again meanwhile.
        store.set(&origin(conn.base()), "lmn_new").unwrap();
        *conn.token.write().await = Some("lmn_new".into());
        assert!(!conn.forget_rejected("lmn_old").await);
        assert!(conn.signed_in().await);
        assert_eq!(store.get(&origin(conn.base())).as_deref(), Some("lmn_new"));
        assert!(conn.forget_rejected("lmn_new").await);
        assert!(!conn.signed_in().await);
        assert!(store.get(&origin(conn.base())).is_none());
    }

    #[tokio::test]
    async fn oversized_answers_are_refused() {
        let (server, conn, _) = setup().await;
        Mock::given(path("/api/v1/meta"))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(vec![b' '; MAX_BODY + 1]))
            .mount(&server)
            .await;
        let err = conn
            .request(req("GET", "/api/v1/meta", None), "d")
            .await
            .unwrap_err();
        assert!(err.contains("too large"), "{err}");
    }

    #[tokio::test]
    async fn refresh_all_posts_with_the_token() {
        let (server, conn, store) = setup().await;
        store.set(&origin(conn.base()), "lmn_kept").unwrap();
        let conn = Connection::new(conn.base().clone(), http_client(), store.clone());
        Mock::given(method("POST"))
            .and(path("/api/v1/refresh"))
            .and(header("authorization", "Bearer lmn_kept"))
            .and(body_partial_json(json!({})))
            .respond_with(ResponseTemplate::new(202).set_body_json(json!({"queued": 12})))
            .expect(1)
            .mount(&server)
            .await;
        assert_eq!(conn.refresh_all().await.unwrap(), 12);

        // Signed out: nothing is sent.
        conn.forget_token().await;
        assert!(conn.refresh_all().await.is_err());
    }

    #[tokio::test]
    async fn refuses_other_paths_and_methods() {
        let (_server, conn, _) = setup().await;
        assert!(conn.request(req("GET", "/admin", None), "d").await.is_err());
        assert!(
            conn.request(req("TRACE", "/api/v1/meta", None), "d")
                .await
                .is_err()
        );
    }

    /// A client that finds `host` at the mock server, whatever its name.
    fn client_resolving(host: &str, server: &MockServer) -> Client {
        Client::builder()
            .resolve(host, *server.address())
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .unwrap()
    }

    /// An address an older version saved over plain `http://` on the LAN:
    /// the token in the keychain is neither sent nor deleted, and neither
    /// is a password (lu-2ly).
    #[tokio::test]
    async fn nothing_goes_to_a_plain_http_lan_server() {
        let server = MockServer::start().await;
        Mock::given(wiremock::matchers::any())
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({"subscriptions": []})))
            .expect(0)
            .mount(&server)
            .await;
        let base =
            url::Url::parse(&format!("http://nas.lan:{}/", server.address().port())).unwrap();
        let store = Arc::new(MemoryStore::default());
        store.set(&origin(&base), "lmn_saved").unwrap();
        let conn = Connection::new(
            base.clone(),
            client_resolving("nas.lan", &server),
            store.clone(),
        );
        assert!(!conn.signed_in().await);
        for request in [
            req("GET", "/api/v1/library", None),
            req(
                "POST",
                "/api/v1/auth/login",
                Some(json!({"username": "alpha", "password": "x"})),
            ),
        ] {
            assert_eq!(
                conn.request(request, "d").await.unwrap_err(),
                config::NEEDS_HTTPS
            );
        }
        assert!(conn.unread_total().await.is_err());
        assert!(conn.open_events().await.is_err());
        assert!(conn.get("/api/v1/library").await.is_err());
        assert!(conn.get_file("/api/v1/proxy/image?url=x").await.is_err());
        assert!(conn.get_download("/api/v1/account/export").await.is_err());
        assert!(conn.refresh_all().await.is_err());
        conn.forget_token().await;
        assert_eq!(store.get(&origin(&base)).as_deref(), Some("lmn_saved"));
    }

    /// A server on this computer may still use plain `http://`.
    #[tokio::test]
    async fn plain_http_on_this_computer_still_works() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/api/v1/library"))
            .and(header("authorization", "Bearer lmn_kept"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(json!({"subscriptions": [{"unread_count": 2}]})),
            )
            .expect(2)
            .mount(&server)
            .await;
        let base =
            url::Url::parse(&format!("http://localhost:{}/", server.address().port())).unwrap();
        let store = Arc::new(MemoryStore::default());
        store.set(&origin(&base), "lmn_kept").unwrap();
        let conn = Connection::new(base, client_resolving("localhost", &server), store);
        assert!(conn.signed_in().await);
        let (resp, _) = conn
            .request(req("GET", "/api/v1/library", None), "d")
            .await
            .unwrap();
        assert_eq!(resp.status, 200);
        assert_eq!(conn.unread_total().await.unwrap(), 2);
    }

    #[tokio::test]
    async fn checks_the_server() {
        let server = MockServer::start().await;
        Mock::given(path("/api/v1/meta"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({"api_version": 1})))
            .mount(&server)
            .await;
        let base = url::Url::parse(&format!("{}/", server.uri())).unwrap();
        assert!(check_server(&http_client(), &base).await.is_ok());

        let other = MockServer::start().await;
        Mock::given(path("/api/v1/meta"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({"api_version": 2})))
            .mount(&other)
            .await;
        let base = url::Url::parse(&format!("{}/", other.uri())).unwrap();
        assert!(
            check_server(&http_client(), &base)
                .await
                .unwrap_err()
                .contains("v2")
        );
    }
}
