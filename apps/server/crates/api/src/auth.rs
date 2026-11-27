//! Authentication: passwords, session and device tokens, the auth middleware
//! and the CSRF check.
//!
//! Browsers hold an HttpOnly, `SameSite=Strict` session cookie. The desktop
//! app (and later the mobile apps) send a per-device token as
//! `Authorization: Bearer`. Both are 256-bit random secrets of which only the
//! SHA-256 is stored.

use std::{net::SocketAddr, time::Duration};

use argon2::{
    Argon2,
    password_hash::{PasswordHasher, PasswordVerifier, phc::PasswordHash},
};
use axum::{
    extract::{ConnectInfo, FromRequestParts, Request, State},
    http::{HeaderMap, HeaderValue, Method, header, request::Parts},
    middleware::Next,
    response::{IntoResponse, Response},
};
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use lumen_store::{SessionKind, User};
use sha2::{Digest, Sha256};

use crate::{
    AppState,
    error::{ApiError, ApiResult},
};

/// The session cookie's name.
pub const COOKIE: &str = "lumen_session";
/// A browser session ends after this long without use.
pub const BROWSER_IDLE: Duration = Duration::from_secs(30 * 86_400);
/// Shortest accepted password, in characters.
pub const PASSWORD_MIN: usize = 10;
/// Longest accepted password, in bytes (argon2 input stays bounded).
const PASSWORD_MAX_BYTES: usize = 1024;

/// The signed-in account behind a request, put there by [`require_auth`].
#[derive(Debug, Clone)]
pub struct CurrentUser {
    pub id: i64,
    pub is_admin: bool,
    pub session_id: i64,
    pub session_kind: SessionKind,
}

impl<S: Send + Sync> FromRequestParts<S> for CurrentUser {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, _: &S) -> Result<Self, ApiError> {
        parts
            .extensions
            .get::<CurrentUser>()
            .cloned()
            .ok_or_else(ApiError::unauthorized)
    }
}

/// A signed-in admin.
#[derive(Debug, Clone)]
pub struct Admin(pub CurrentUser);

impl<S: Send + Sync> FromRequestParts<S> for Admin {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, s: &S) -> Result<Self, ApiError> {
        let user = CurrentUser::from_request_parts(parts, s).await?;
        if !user.is_admin {
            return Err(ApiError::forbidden("only an admin can do this"));
        }
        Ok(Admin(user))
    }
}

// ── Secrets ─────────────────────────────────────────────────────────────────

/// A new random token (256 bits, URL-safe, prefixed `lmn_`) and its hash.
pub fn new_token() -> (String, Vec<u8>) {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).expect("the OS random number generator works");
    let token = format!("lmn_{}", URL_SAFE_NO_PAD.encode(bytes));
    let hash = token_hash(&token);
    (token, hash)
}

/// SHA-256 of a token or invite code, as stored.
pub fn token_hash(token: &str) -> Vec<u8> {
    Sha256::digest(token.as_bytes()).to_vec()
}

/// Hashes a password with Argon2id (default parameters) off the async
/// runtime.
pub async fn hash_password(password: String) -> ApiResult<String> {
    tokio::task::spawn_blocking(move || {
        Argon2::default()
            .hash_password(password.as_bytes())
            .map(|h| h.to_string())
            .map_err(|e| ApiError::internal(format!("hashing failed: {e}")))
    })
    .await
    .map_err(ApiError::internal)?
}

pub async fn verify_password(password: String, hash: String) -> bool {
    tokio::task::spawn_blocking(move || {
        PasswordHash::new(&hash).is_ok_and(|h| {
            Argon2::default()
                .verify_password(password.as_bytes(), &h)
                .is_ok()
        })
    })
    .await
    .unwrap_or(false)
}

/// A real hash to verify against when an account doesn't exist, so a wrong
/// email takes as long as a wrong password.
pub async fn dummy_hash() -> String {
    static HASH: tokio::sync::OnceCell<String> = tokio::sync::OnceCell::const_new();
    HASH.get_or_init(|| async {
        hash_password("not a real password".into())
            .await
            .unwrap_or_default()
    })
    .await
    .clone()
}

pub fn check_password(password: &str) -> ApiResult<()> {
    if password.chars().count() < PASSWORD_MIN {
        return Err(ApiError::invalid(format!(
            "the password needs at least {PASSWORD_MIN} characters"
        )));
    }
    if password.len() > PASSWORD_MAX_BYTES {
        return Err(ApiError::invalid("that password is too long"));
    }
    Ok(())
}

/// Validates and normalises an email address (trimmed; case is kept for
/// display, comparisons are case-insensitive in the store).
pub fn check_email(email: &str) -> ApiResult<String> {
    let email = email.trim();
    let ok = email.len() <= 254
        && !email.contains(char::is_whitespace)
        && email.split_once('@').is_some_and(|(local, domain)| {
            !local.is_empty()
                && !domain.contains('@')
                && domain.contains('.')
                && !domain.starts_with('.')
                && !domain.ends_with('.')
        });
    if !ok {
        return Err(ApiError::invalid("enter a valid email address"));
    }
    Ok(email.to_owned())
}

// ── Request inspection ──────────────────────────────────────────────────────

fn bearer(headers: &HeaderMap) -> Option<&str> {
    headers
        .get(header::AUTHORIZATION)?
        .to_str()
        .ok()?
        .strip_prefix("Bearer ")
        .map(str::trim)
}

fn cookie(headers: &HeaderMap) -> Option<&str> {
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .find_map(|c| {
            let (k, v) = c.trim().split_once('=')?;
            (k == COOKIE).then_some(v)
        })
}

/// Whether a browser request came from another site. Uses `Sec-Fetch-Site`
/// where the browser sends it, else compares `Origin` (or `Referer`) with the
/// host. A request with none of these is not a browser acting for a user.
pub fn cross_site(headers: &HeaderMap) -> bool {
    let get = |h: &str| headers.get(h).and_then(|v| v.to_str().ok());
    if let Some(site) = get("sec-fetch-site") {
        return !matches!(site, "same-origin" | "none");
    }
    let host = get("x-forwarded-host")
        .or_else(|| get("host"))
        .map(|h| h.split(',').next().unwrap_or(h).trim().to_ascii_lowercase());
    let from = get("origin").or_else(|| get("referer"));
    match (from, host) {
        (None, _) => false,
        (Some(from), Some(host)) => url::Url::parse(from)
            .ok()
            .and_then(|u| {
                let h = u.host_str()?.to_ascii_lowercase();
                Some(match u.port() {
                    Some(p) => format!("{h}:{p}"),
                    None => h,
                })
            })
            .is_none_or(|origin| origin != host),
        (Some(_), None) => true,
    }
}

pub fn cross_site_error() -> ApiError {
    ApiError::forbidden("this request didn't come from Lumen itself")
}

/// The client's address, for rate limits. Behind a reverse proxy every
/// request comes from the proxy: with `trust_proxy`, use the address the
/// proxy appended to `X-Forwarded-For` (the right-most one; a client can only
/// forge the entries before it).
pub fn client_addr(s: &AppState, headers: &HeaderMap, connect: Option<SocketAddr>) -> String {
    if s.config.trust_proxy
        && let Some(ip) = headers
            .get("x-forwarded-for")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.rsplit(',').next())
            .map(str::trim)
            .filter(|ip| ip.parse::<std::net::IpAddr>().is_ok())
    {
        return ip.to_owned();
    }
    connect.map_or_else(|| "unknown".to_owned(), |a| a.ip().to_string())
}

/// The connecting socket address, when the server was started with
/// connect info.
pub fn connect_addr(parts_ext: &axum::http::Extensions) -> Option<SocketAddr> {
    parts_ext.get::<ConnectInfo<SocketAddr>>().map(|c| c.0)
}

pub fn user_agent(headers: &HeaderMap) -> Option<String> {
    headers
        .get(header::USER_AGENT)
        .and_then(|v| v.to_str().ok())
        .map(|s| s.chars().take(300).collect())
}

fn is_https(s: &AppState, headers: &HeaderMap) -> bool {
    s.config
        .public_url
        .as_ref()
        .is_some_and(|u| u.scheme() == "https")
        || (s.config.trust_proxy
            && headers
                .get("x-forwarded-proto")
                .and_then(|v| v.to_str().ok())
                .is_some_and(|p| p.eq_ignore_ascii_case("https")))
}

pub fn session_cookie(s: &AppState, headers: &HeaderMap, token: &str) -> HeaderValue {
    let secure = if is_https(s, headers) { "; Secure" } else { "" };
    let max_age = BROWSER_IDLE.as_secs();
    HeaderValue::from_str(&format!(
        "{COOKIE}={token}; Path=/; HttpOnly; SameSite=Strict; Max-Age={max_age}{secure}"
    ))
    .expect("the token is URL-safe")
}

pub fn clear_cookie(s: &AppState, headers: &HeaderMap) -> HeaderValue {
    let secure = if is_https(s, headers) { "; Secure" } else { "" };
    HeaderValue::from_str(&format!(
        "{COOKIE}=; Path=/; HttpOnly; SameSite=Strict; Max-Age=0{secure}"
    ))
    .expect("static text")
}

/// Resolves the request's token to its account. The bearer token wins over
/// the cookie. Returns whether the cookie was used.
pub async fn resolve(
    s: &AppState,
    headers: &HeaderMap,
) -> ApiResult<Option<(CurrentUser, User, bool)>> {
    let (token, via_cookie) = match (bearer(headers), cookie(headers)) {
        (Some(t), _) => (t, false),
        (None, Some(t)) => (t, true),
        (None, None) => return Ok(None),
    };
    Ok(s.store
        .session_user(&token_hash(token))
        .await?
        .map(|(session, user)| {
            (
                CurrentUser {
                    id: user.id,
                    is_admin: user.is_admin,
                    session_id: session.id,
                    session_kind: session.kind,
                },
                user,
                via_cookie,
            )
        }))
}

/// Where the read-only public pages live. Only `GET` under it is public; a
/// `POST` there (subscribing to a list's feeds) needs an account.
pub const PUBLIC_PREFIX: &str = "/api/v1/public/";

/// Routes under `/api/v1` that work without signing in: a fixed set, plus
/// `GET` on [`PUBLIC_PREFIX`]. The prefix only counts for plain segments: an
/// empty, `.`, `..` or percent-encoded segment needs an account, so no
/// spelling of the path can step out of it.
fn is_public(method: &Method, path: &str) -> bool {
    if matches!(
        path,
        "/api/v1/meta"
            | "/api/v1/health"
            | "/api/v1/auth/signup"
            | "/api/v1/auth/login"
            | "/api/v1/auth/logout"
    ) {
        return true;
    }
    *method == Method::GET
        && path.strip_prefix(PUBLIC_PREFIX).is_some_and(|rest| {
            rest.split('/')
                .all(|seg| !seg.is_empty() && seg != "." && seg != ".." && !seg.contains('%'))
        })
}

fn is_unsafe(method: &Method) -> bool {
    !matches!(*method, Method::GET | Method::HEAD | Method::OPTIONS)
}

/// Every `/api/v1` route except the public ones needs a session or device
/// token. Requests authenticated by the cookie that change something must
/// come from Lumen's own pages (the CSRF check on top of `SameSite=Strict`);
/// so must the public sign-in and sign-up forms.
pub async fn require_auth(State(s): State<AppState>, mut req: Request, next: Next) -> Response {
    let path = req.uri().path();
    // The web client's files (served by the binary) are public.
    if !path.starts_with("/api/") {
        return next.run(req).await;
    }
    let unsafe_method = is_unsafe(req.method());
    if is_public(req.method(), path) {
        if unsafe_method && cross_site(req.headers()) {
            return cross_site_error().into_response();
        }
        return next.run(req).await;
    }
    match resolve(&s, req.headers()).await {
        Ok(Some((user, _, via_cookie))) => {
            if via_cookie && unsafe_method && cross_site(req.headers()) {
                return cross_site_error().into_response();
            }
            req.extensions_mut().insert(user);
            next.run(req).await
        }
        Ok(None) => ApiError::unauthorized().into_response(),
        Err(e) => e.into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn headers(pairs: &[(&'static str, &str)]) -> HeaderMap {
        let mut h = HeaderMap::new();
        for (k, v) in pairs {
            h.insert(*k, HeaderValue::from_str(v).unwrap());
        }
        h
    }

    #[test]
    fn cross_site_detection() {
        assert!(!cross_site(&headers(&[])));
        assert!(!cross_site(&headers(&[("sec-fetch-site", "same-origin")])));
        assert!(cross_site(&headers(&[("sec-fetch-site", "same-site")])));
        assert!(cross_site(&headers(&[("sec-fetch-site", "cross-site")])));
        assert!(!cross_site(&headers(&[
            ("host", "reader.example:8080"),
            ("origin", "http://reader.example:8080")
        ])));
        assert!(cross_site(&headers(&[
            ("host", "reader.example"),
            ("origin", "https://evil.example")
        ])));
        assert!(cross_site(&headers(&[("origin", "https://evil.example")])));
    }

    #[test]
    fn public_paths_are_exact() {
        let get = Method::GET;
        for open in [
            "/api/v1/meta",
            "/api/v1/auth/login",
            "/api/v1/public/lists/abc",
            "/api/v1/public/lists/abc/feed.xml",
            "/api/v1/public/lists/abc/opml",
        ] {
            assert!(is_public(&get, open), "{open}");
        }
        for closed in [
            "/api/v1/public",
            "/api/v1/public/",
            "/api/v1/publicity",
            "/api/v1/public//lists",
            "/api/v1/public/lists/",
            "/api/v1/public/../library",
            "/api/v1/public/lists/../../library",
            "/api/v1/public/./lists/a",
            "/api/v1/public/%2e%2e/library",
            "/api/v1/library",
            "/api/v1/lists",
            "/api/v2/public/lists/abc",
            "/api/v1/PUBLIC/lists/abc",
            "/api/v1/meta/x",
        ] {
            assert!(!is_public(&get, closed), "{closed}");
        }
        // Only GET: subscribing (POST) and every other method need an account.
        for method in [
            Method::POST,
            Method::PUT,
            Method::PATCH,
            Method::DELETE,
            Method::HEAD,
        ] {
            assert!(!is_public(&method, "/api/v1/public/lists/abc/subscribe"));
            assert!(!is_public(&method, "/api/v1/public/lists/abc"));
        }
    }

    #[test]
    fn tokens_are_random_and_hashed() {
        let (a, ha) = new_token();
        let (b, _) = new_token();
        assert_ne!(a, b);
        assert!(a.starts_with("lmn_"));
        assert_eq!(ha, token_hash(&a));
        assert_eq!(ha.len(), 32);
    }

    #[test]
    fn email_and_password_rules() {
        assert_eq!(check_email(" Me@Example.com ").unwrap(), "Me@Example.com");
        for bad in [
            "", "me", "me@", "@x.io", "me@x", "me@.x", "a b@x.io", "a@b@x.io",
        ] {
            assert!(check_email(bad).is_err(), "{bad}");
        }
        assert!(check_password("short").is_err());
        assert!(check_password("long enough pw").is_ok());
        assert!(check_password(&"x".repeat(2000)).is_err());
    }

    #[tokio::test]
    async fn password_round_trip() {
        let hash = hash_password("correct horse".into()).await.unwrap();
        assert!(hash.starts_with("$argon2id$"));
        assert!(verify_password("correct horse".into(), hash.clone()).await);
        assert!(!verify_password("wrong horse".into(), hash).await);
        assert!(!verify_password("x".into(), "not a hash".into()).await);
    }
}
