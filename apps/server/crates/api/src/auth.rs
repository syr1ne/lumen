//! Authentication: passwords, session and device tokens, the auth middleware
//! and the CSRF check.
//!
//! Browsers hold an HttpOnly, `SameSite=Strict` session cookie. The desktop
//! app (and later the mobile apps) send a per-device token as
//! `Authorization: Bearer`. Both are 256-bit random secrets of which only the
//! SHA-256 is stored.

use std::{net::SocketAddr, sync::LazyLock, time::Duration};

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
use lumen_store::User;
use sha2::{Digest, Sha256};

use crate::{
    AppState,
    error::{ApiError, ApiResult},
};

/// The session cookie's name over plain http, and the name sessions from
/// before lu-xpb still carry.
pub const COOKIE: &str = "lumen_session";
/// The session cookie's name when the server knows it is served over https
/// ([`is_https`]). The `__Host-` prefix makes browsers accept it only with
/// `Secure`, `Path=/` and no `Domain`, so another site on a sibling
/// subdomain can't set (plant) it.
pub const HOST_COOKIE: &str = "__Host-lumen_session";
/// Set on every answer to a session that unlocked hidden feeds: the web
/// client's service worker never keeps such answers offline. Those answers
/// also say `Cache-Control: no-store`, so no browser or web view cache keeps
/// them on disk either (pictures included, which otherwise cache for a year).
pub const HIDDEN_HEADER: &str = "x-lumen-hidden";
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
    /// This session unlocked hidden feeds (ADR 0018): answers may include
    /// them. While false, they are left out everywhere.
    pub hidden_unlocked: bool,
}

impl CurrentUser {
    /// What listings that aren't timelines include: everything while
    /// unlocked, else nothing hidden.
    pub fn hidden_listing(&self) -> lumen_store::HiddenFeeds {
        if self.hidden_unlocked {
            lumen_store::HiddenFeeds::Include
        } else {
            lumen_store::HiddenFeeds::Exclude
        }
    }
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

/// `bytes` random bytes from the OS, URL-safe base64 without padding.
pub(crate) fn random_secret(bytes: usize) -> String {
    let mut b = vec![0u8; bytes];
    getrandom::fill(&mut b).expect("the OS random number generator works");
    URL_SAFE_NO_PAD.encode(b)
}

/// A new random token (256 bits, URL-safe, prefixed `lmn_`) and its hash.
pub fn new_token() -> (String, Vec<u8>) {
    let token = format!("lmn_{}", random_secret(32));
    let hash = token_hash(&token);
    (token, hash)
}

/// SHA-256 of a token or invite code, as stored.
pub fn token_hash(token: &str) -> Vec<u8> {
    Sha256::digest(token.as_bytes()).to_vec()
}

/// Argon2 runs at once, server-wide. Each one holds about 19 MB and a core
/// for a moment; unbounded, a burst of sign-ins from many addresses (each
/// within its own rate limit) would fill the blocking pool and the memory.
/// Waiting requests queue in order.
static HASHING: LazyLock<tokio::sync::Semaphore> =
    LazyLock::new(|| tokio::sync::Semaphore::new(hashing_permits()));

fn hashing_permits() -> usize {
    std::thread::available_parallelism()
        .map_or(2, std::num::NonZero::get)
        .clamp(2, 8)
}

/// Hashes a password with Argon2id (default parameters) off the async
/// runtime.
pub async fn hash_password(password: String) -> ApiResult<String> {
    let permit = HASHING.acquire().await.map_err(ApiError::internal)?;
    tokio::task::spawn_blocking(move || {
        let _permit = permit;
        Argon2::default()
            .hash_password(password.as_bytes())
            .map(|h| h.to_string())
            .map_err(|e| ApiError::internal(format!("hashing failed: {e}")))
    })
    .await
    .map_err(ApiError::internal)?
}

pub async fn verify_password(password: String, hash: String) -> bool {
    let Ok(permit) = HASHING.acquire().await else {
        return false;
    };
    tokio::task::spawn_blocking(move || {
        let _permit = permit;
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
/// username takes as long as a wrong password.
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

/// Usernames: 3 to 32 of these, compared case-insensitively (the store's
/// unique index and check constraint say the same).
pub const USERNAME_MIN: usize = 3;
pub const USERNAME_MAX: usize = 32;

/// Validates a username (trimmed; case is kept for display, comparisons
/// are case-insensitive in the store).
pub fn check_username(username: &str) -> ApiResult<String> {
    let username = username.trim();
    let ok = (USERNAME_MIN..=USERNAME_MAX).contains(&username.len())
        && username
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'));
    if !ok {
        return Err(ApiError::invalid(format!(
            "a username is {USERNAME_MIN} to {USERNAME_MAX} letters, digits, dots, \
             underscores or hyphens"
        )));
    }
    Ok(username.to_owned())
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

/// The values of every cookie called `name` the request carries, in the
/// order sent.
fn cookie_values<'h, 'n>(
    headers: &'h HeaderMap,
    name: &'n str,
) -> impl Iterator<Item = &'h str> + use<'h, 'n> {
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .filter_map(move |c| {
            let (k, v) = c.trim().split_once('=')?;
            (k == name).then_some(v)
        })
}

/// The session cookie's token, and whether it came under the old name
/// ([`COOKIE`]). `__Host-lumen_session` wins when both are sent: a cookie
/// under the old name may have been planted by a sibling subdomain.
fn cookie(headers: &HeaderMap) -> Option<(&str, bool)> {
    cookie_values(headers, HOST_COOKIE)
        .next()
        .map(|v| (v, false))
        .or_else(|| cookie_values(headers, COOKIE).next().map(|v| (v, true)))
}

/// Whether a browser request came from another site. Uses `Sec-Fetch-Site`
/// where the browser sends it, else compares `Origin` (or `Referer`) with the
/// host. A request with none of these is not a browser acting for a user.
pub fn cross_site(headers: &HeaderMap, trust_proxy: bool) -> bool {
    let get = |h: &str| headers.get(h).and_then(|v| v.to_str().ok());
    if let Some(site) = get("sec-fetch-site") {
        return !matches!(site, "same-origin" | "none");
    }
    // A proxy's X-Forwarded-Host only counts when the operator trusts it.
    let forwarded = if trust_proxy {
        get("x-forwarded-host")
    } else {
        None
    };
    let host = forwarded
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
/// proxy appended to `X-Forwarded-For`: the right-most entry of all its
/// lines together (a client can only forge the entries before it; some
/// proxies add a line of their own instead of appending). Forwarded headers
/// from a peer that isn't a trusted proxy were removed already
/// ([`crate::proxy`]).
pub fn client_addr(s: &AppState, headers: &HeaderMap, connect: Option<SocketAddr>) -> String {
    if s.config.trust_proxy
        && let Some(ip) = forwarded_for(headers)
    {
        return rate_limit_addr(ip);
    }
    connect.map_or_else(|| "unknown".to_owned(), |a| rate_limit_addr(a.ip()))
}

/// The right-most address of every `X-Forwarded-For` line taken together.
fn forwarded_for(headers: &HeaderMap) -> Option<std::net::IpAddr> {
    let last_line = headers
        .get_all("x-forwarded-for")
        .iter()
        .filter_map(|v| v.to_str().ok())
        .rfind(|v| !v.trim().is_empty())?;
    last_line.rsplit(',').next()?.trim().parse().ok()
}

/// The address rate limits count against. One IPv6 client usually controls
/// a whole /64, so IPv6 addresses count per /64 (an IPv4-mapped address
/// counts as its IPv4 address).
fn rate_limit_addr(ip: std::net::IpAddr) -> String {
    match ip {
        std::net::IpAddr::V4(v4) => v4.to_string(),
        std::net::IpAddr::V6(v6) => match v6.to_ipv4_mapped() {
            Some(v4) => v4.to_string(),
            None => {
                let s = v6.segments();
                format!("{:x}:{:x}:{:x}:{:x}::/64", s[0], s[1], s[2], s[3])
            }
        },
    }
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

/// The `Set-Cookie` values that give a browser its session cookie. Over
/// https it is [`HOST_COOKIE`], and the old name is cleared with it (a
/// session from before lu-xpb moves over); over plain http, [`COOKIE`].
pub fn session_cookies(s: &AppState, headers: &HeaderMap, token: &str) -> Vec<HeaderValue> {
    let max_age = BROWSER_IDLE.as_secs();
    if is_https(s, headers) {
        vec![
            HeaderValue::from_str(&format!(
                "{HOST_COOKIE}={token}; Path=/; HttpOnly; SameSite=Strict; Max-Age={max_age}; Secure"
            ))
            .expect("the token is URL-safe"),
            clear(COOKIE, true),
        ]
    } else {
        vec![
            HeaderValue::from_str(&format!(
                "{COOKIE}={token}; Path=/; HttpOnly; SameSite=Strict; Max-Age={max_age}"
            ))
            .expect("the token is URL-safe"),
        ]
    }
}

/// The `Set-Cookie` values that end the browser's session cookie, under
/// either name.
pub fn clear_cookies(s: &AppState, headers: &HeaderMap) -> Vec<HeaderValue> {
    if is_https(s, headers) {
        vec![clear(HOST_COOKIE, true), clear(COOKIE, true)]
    } else {
        vec![clear(COOKIE, false)]
    }
}

fn clear(name: &str, secure: bool) -> HeaderValue {
    let secure = if secure { "; Secure" } else { "" };
    HeaderValue::from_str(&format!(
        "{name}=; Path=/; HttpOnly; SameSite=Strict; Max-Age=0{secure}"
    ))
    .expect("static text")
}

/// Adds `Set-Cookie` values to an answer.
pub fn set_cookies(resp: &mut Response, cookies: Vec<HeaderValue>) {
    for cookie in cookies {
        resp.headers_mut().append(header::SET_COOKIE, cookie);
    }
}

/// How long a browser keeps its known-device key (browsers cap cookies at
/// 400 days).
pub const KNOWN_DEVICE_AGE: Duration = Duration::from_secs(400 * 24 * 60 * 60);

/// The known-device cookie for one account. One per account, so a browser
/// that signs in to two accounts stays known to both. It is sent to the
/// API only (`/api/v1`): sign-in reads it, and so does a password change,
/// which keeps this browser known. (Until 2026-12-02 it was set for
/// `/api/v1/auth` only, which a password change never received; such
/// cookies still work for sign-in, and the next one replaces them.)
///
/// It keeps its name over https: `__Host-` needs `Path=/`, which would send
/// the key with every request, and `__Secure-` doesn't stop a sibling
/// subdomain (also https) from adding a cookie of the same name. Such a
/// cookie can't vouch for anyone (only keys the account knows count), and
/// can't hide the real one either: every key sent is tried
/// ([`device_cookie_keys`]).
fn device_cookie_name(user_id: i64) -> String {
    format!("lumen_device_{user_id}")
}

/// Most known-device keys tried for one sign-in.
const MAX_DEVICE_KEYS: usize = 4;

/// The known-device keys a browser sends for this account, in the order
/// sent (at most a few: more can only be planted).
pub fn device_cookie_keys(headers: &HeaderMap, user_id: i64) -> Vec<&str> {
    let name = device_cookie_name(user_id);
    let mut keys: Vec<&str> = Vec::new();
    for v in cookie_values(headers, &name).filter(|v| !v.is_empty() && v.len() <= 128) {
        if !keys.contains(&v) {
            keys.push(v);
        }
        if keys.len() == MAX_DEVICE_KEYS {
            break;
        }
    }
    keys
}

pub fn device_cookie(s: &AppState, headers: &HeaderMap, user_id: i64, key: &str) -> HeaderValue {
    let secure = if is_https(s, headers) { "; Secure" } else { "" };
    let name = device_cookie_name(user_id);
    let max_age = KNOWN_DEVICE_AGE.as_secs();
    HeaderValue::from_str(&format!(
        "{name}={key}; Path=/api/v1; HttpOnly; SameSite=Strict; Max-Age={max_age}{secure}"
    ))
    .expect("the key is URL-safe")
}

/// Resolves the request's token to its account. The bearer token wins over
/// the cookie. Returns whether the cookie was used.
pub async fn resolve(s: &AppState, headers: &HeaderMap) -> ApiResult<Option<Resolved>> {
    let (token, via_cookie, old_name) = match (bearer(headers), cookie(headers)) {
        (Some(t), _) => (t, false, false),
        (None, Some((t, old_name))) => (t, true, old_name),
        (None, None) => return Ok(None),
    };
    // Over https, a session cookie under the old name moves to the new one.
    let rename = old_name && is_https(s, headers);
    Ok(s.store
        .session_user(&token_hash(token))
        .await?
        .map(|auth| Resolved {
            current: CurrentUser {
                id: auth.user.id,
                is_admin: auth.user.is_admin,
                session_id: auth.session.id,
                hidden_unlocked: auth.hidden_unlocked,
            },
            renew_cookie: (via_cookie && (auth.renewed || rename)).then(|| token.to_owned()),
            user: auth.user,
            via_cookie,
        }))
}

/// A request's signed-in account, from [`resolve`].
pub struct Resolved {
    pub current: CurrentUser,
    pub user: User,
    /// Authenticated by the session cookie (not a bearer token).
    pub via_cookie: bool,
    /// Set when this request extended a browser session, or its cookie
    /// should move to [`HOST_COOKIE`]: the cookie's token, to send again
    /// with a fresh `Max-Age`.
    pub renew_cookie: Option<String>,
}

/// Routes under `/api/v1` that work without signing in: a fixed set.
fn is_public(path: &str) -> bool {
    matches!(
        path,
        "/api/v1/meta"
            | "/api/v1/health"
            | "/api/v1/auth/signup"
            | "/api/v1/auth/login"
            | "/api/v1/auth/logout"
    )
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
    let trust = s.config.trust_proxy;
    if is_public(path) {
        if unsafe_method && cross_site(req.headers(), trust) {
            return cross_site_error().into_response();
        }
        return next.run(req).await;
    }
    match resolve(&s, req.headers()).await {
        Ok(Some(found)) => {
            if found.via_cookie && unsafe_method && cross_site(req.headers(), trust) {
                return cross_site_error().into_response();
            }
            // A renewed browser session gets its cookie again, so the
            // browser's copy lasts as long as the server's (30 days idle).
            let renewal = found
                .renew_cookie
                .as_deref()
                .map(|token| session_cookies(&s, req.headers(), token));
            let unlocked = found.current.hidden_unlocked;
            req.extensions_mut().insert(found.current);
            let mut resp = next.run(req).await;
            if unlocked {
                let headers = resp.headers_mut();
                headers.insert(HIDDEN_HEADER, HeaderValue::from_static("unlocked"));
                headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
            }
            if let Some(cookies) = renewal
                && !resp.headers().contains_key(header::SET_COOKIE)
            {
                set_cookies(&mut resp, cookies);
            }
            resp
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
        assert!(!cross_site(&headers(&[]), false));
        assert!(!cross_site(
            &headers(&[("sec-fetch-site", "same-origin")]),
            false
        ));
        assert!(cross_site(
            &headers(&[("sec-fetch-site", "same-site")]),
            false
        ));
        assert!(cross_site(
            &headers(&[("sec-fetch-site", "cross-site")]),
            false
        ));
        assert!(!cross_site(
            &headers(&[
                ("host", "reader.example:8080"),
                ("origin", "http://reader.example:8080")
            ]),
            false
        ));
        assert!(cross_site(
            &headers(&[
                ("host", "reader.example"),
                ("origin", "https://evil.example")
            ]),
            false
        ));
        assert!(cross_site(
            &headers(&[("origin", "https://evil.example")]),
            false
        ));
    }

    #[test]
    fn host_prefixed_session_cookie_wins() {
        let h = headers(&[("cookie", "lumen_session=planted; __Host-lumen_session=mine")]);
        assert_eq!(cookie(&h), Some(("mine", false)));
        let h = headers(&[("cookie", "other=1; lumen_session=old; lumen_session=two")]);
        assert_eq!(cookie(&h), Some(("old", true)));
        // A name that merely ends the same isn't it.
        let h = headers(&[("cookie", "x__Host-lumen_session=no; xlumen_session=no")]);
        assert_eq!(cookie(&h), None);
    }

    #[test]
    fn every_device_key_sent_is_a_candidate() {
        let h = headers(&[(
            "cookie",
            "lumen_device_7=a; lumen_device_7=; lumen_device_7=b; lumen_device_7=a; \
             lumen_device_8=c; lumen_device_7=d; lumen_device_7=e; lumen_device_7=f",
        )]);
        assert_eq!(device_cookie_keys(&h, 7), ["a", "b", "d", "e"]);
        assert_eq!(device_cookie_keys(&h, 8), ["c"]);
        assert!(device_cookie_keys(&h, 9).is_empty());
    }

    #[test]
    fn public_paths_are_exact() {
        for open in ["/api/v1/meta", "/api/v1/health", "/api/v1/auth/login"] {
            assert!(is_public(open), "{open}");
        }
        for closed in [
            "/api/v1/library",
            "/api/v1/meta/x",
            "/api/v1/auth/login/",
            "/api/v2/meta",
            "/api/v1/META",
        ] {
            assert!(!is_public(closed), "{closed}");
        }
    }

    #[test]
    fn ipv6_clients_count_per_64() {
        let a: std::net::IpAddr = "2001:db8:1:2:aaaa::1".parse().unwrap();
        let b: std::net::IpAddr = "2001:db8:1:2:ffff::9".parse().unwrap();
        let c: std::net::IpAddr = "2001:db8:1:3::1".parse().unwrap();
        assert_eq!(rate_limit_addr(a), rate_limit_addr(b));
        assert_ne!(rate_limit_addr(a), rate_limit_addr(c));
        assert_eq!(
            rate_limit_addr("::ffff:1.2.3.4".parse().unwrap()),
            "1.2.3.4"
        );
        assert_eq!(rate_limit_addr("1.2.3.4".parse().unwrap()), "1.2.3.4");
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
    fn forwarded_for_reads_the_last_line() {
        let mut h = HeaderMap::new();
        assert_eq!(forwarded_for(&h), None);
        // The client's own line first, the proxy's own line last.
        h.append("x-forwarded-for", "6.6.6.6".parse().unwrap());
        h.append("x-forwarded-for", "1.1.1.1, 203.0.113.9".parse().unwrap());
        assert_eq!(forwarded_for(&h), Some("203.0.113.9".parse().unwrap()));
        let mut h = HeaderMap::new();
        h.append("x-forwarded-for", "not an address".parse().unwrap());
        assert_eq!(forwarded_for(&h), None);
    }

    #[test]
    fn username_and_password_rules() {
        assert_eq!(check_username(" Me.Name_1-x ").unwrap(), "Me.Name_1-x");
        assert_eq!(check_username("abc").unwrap(), "abc");
        assert!(check_username(&"a".repeat(32)).is_ok());
        for bad in [
            "",
            "ab",
            "a b c",
            "me@example.com",
            "名前です",
            "tab\tname",
            "semi;colon",
            &"a".repeat(33),
        ] {
            assert!(check_username(bad).is_err(), "{bad}");
        }
        assert!(check_password("short").is_err());
        assert!(check_password("long enough pw").is_ok());
        assert!(check_password(&"x".repeat(2000)).is_err());
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn password_hashing_is_bounded() {
        let permits = hashing_permits();
        assert!((2..=8).contains(&permits), "{permits}");
        let hash = hash_password("correct horse".into()).await.unwrap();
        // Far more checks than permits: they queue, and all finish.
        let checks: Vec<_> = (0..permits * 3)
            .map(|i| {
                let hash = hash.clone();
                tokio::spawn(async move {
                    let password = if i % 2 == 0 { "correct horse" } else { "wrong" };
                    (i, verify_password(password.into(), hash).await)
                })
            })
            .collect();
        for check in checks {
            let (i, ok) = check.await.unwrap();
            assert_eq!(ok, i % 2 == 0);
        }
        // Other tests may hash meanwhile; permits are never over-issued.
        assert!(HASHING.available_permits() <= permits);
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
