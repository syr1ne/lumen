//! Sign-in (ADR 0009): the auth middleware, `/api/auth/*`, the signed-in
//! user's account, and user administration.
//!
//! Browsers carry a session cookie; the desktop app and scripts send an API
//! token as `Authorization: Bearer`. Both are random 256-bit tokens of which
//! only the SHA-256 is stored.

use std::net::SocketAddr;

use axum::{
    Json,
    extract::{ConnectInfo, FromRequestParts, Path, Request, State},
    http::{HeaderMap, HeaderValue, Method, StatusCode, header, request::Parts},
    middleware::Next,
    response::{IntoResponse, Response},
};
use lumen_types::{
    AdminNewUser, AdminUserPatch, AuthStatus, IssuedToken, LoginRequest, NewAccount, NewToken,
    PasswordChange, ProfilePatch, ServerSettings, SessionInfo, TokenKind, TokenLogin, User,
};
use serde::Deserialize;
use utoipa::ToSchema;

use crate::{
    AppState,
    error::{ApiError, ApiResult},
};

/// The session cookie.
pub const COOKIE: &str = "lumen_session";
/// The browser keeps the cookie this long; the server-side session expiry
/// (30 days without use) is what actually ends it.
const COOKIE_MAX_AGE: i64 = 400 * 86_400;

/// The signed-in user, put on the request by [`require_auth`].
#[derive(Debug, Clone)]
pub struct CurrentUser {
    pub id: i64,
    pub admin: bool,
    pub session_id: i64,
}

impl<S: Send + Sync> FromRequestParts<S> for CurrentUser {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, _: &S) -> Result<Self, ApiError> {
        parts
            .extensions
            .get::<CurrentUser>()
            .cloned()
            .ok_or_else(unauthorized)
    }
}

impl CurrentUser {
    /// 404 unless the row in `table` is this user's.
    pub async fn owns(&self, s: &AppState, table: &str, id: i64) -> ApiResult<()> {
        Ok(s.engine.db().owns(table, id, self.id).await?)
    }

    /// Live events for this user only.
    pub fn emit(&self, s: &AppState, e: lumen_core::Event) {
        s.engine.emit_to(Some(self.id), e);
    }
}

/// A signed-in admin.
pub struct Admin(pub CurrentUser);

impl<S: Send + Sync> FromRequestParts<S> for Admin {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, s: &S) -> Result<Self, ApiError> {
        let u = CurrentUser::from_request_parts(parts, s).await?;
        if !u.admin {
            return Err(ApiError::new(
                StatusCode::FORBIDDEN,
                "forbidden",
                "only an admin can do this",
            ));
        }
        Ok(Admin(u))
    }
}

fn unauthorized() -> ApiError {
    ApiError::new(StatusCode::UNAUTHORIZED, "unauthorized", "sign in first")
}

fn cross_site_error() -> ApiError {
    ApiError::new(
        StatusCode::FORBIDDEN,
        "cross_site",
        "this request didn't come from Lumen itself",
    )
}

/// Routes that work without signing in. Each has its own authentication
/// where it needs one (webhook secret, OAuth state, password).
fn is_public(method: &Method, path: &str) -> bool {
    matches!(
        path,
        "/api/health"
            | "/api/openapi.json"
            | "/api/auth/status"
            | "/api/auth/setup"
            | "/api/auth/signup"
            | "/api/auth/login"
            | "/api/auth/logout"
            | "/api/auth/token"
            | "/api/ai/mcp/oauth/callback"
    ) || (method == Method::POST && path.starts_with("/api/inboxes/") && path.ends_with("/webhook"))
}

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
/// where the browser sends it, else compares `Origin` (or `Referer`) with
/// the host. Requests with none of these (scripts, curl) aren't browsers
/// acting on a user's behalf.
fn cross_site(headers: &HeaderMap) -> bool {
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
            .is_none_or(|origin_host| origin_host != host),
        (Some(_), None) => true,
    }
}

fn is_https(headers: &HeaderMap) -> bool {
    headers
        .get("x-forwarded-proto")
        .and_then(|v| v.to_str().ok())
        .is_some_and(|p| p.eq_ignore_ascii_case("https"))
}

fn session_cookie(headers: &HeaderMap, token: &str) -> HeaderValue {
    let secure = if is_https(headers) { "; Secure" } else { "" };
    HeaderValue::from_str(&format!(
        "{COOKIE}={token}; Path=/; HttpOnly; SameSite=Lax; Max-Age={COOKIE_MAX_AGE}{secure}"
    ))
    .expect("token is URL-safe")
}

fn clear_cookie(headers: &HeaderMap) -> HeaderValue {
    let secure = if is_https(headers) { "; Secure" } else { "" };
    HeaderValue::from_str(&format!(
        "{COOKIE}=; Path=/; HttpOnly; SameSite=Lax; Max-Age=0{secure}"
    ))
    .expect("static")
}

/// The user behind a request's token, and whether it came from the cookie.
pub(crate) async fn resolve(
    s: &AppState,
    headers: &HeaderMap,
) -> ApiResult<Option<(CurrentUser, bool)>> {
    let (token, via_cookie) = match bearer(headers) {
        Some(t) => (t, false),
        None => match cookie(headers) {
            Some(t) => (t, true),
            None => return Ok(None),
        },
    };
    Ok(s.engine.authenticate(token).await?.map(|su| {
        (
            CurrentUser {
                id: su.user.id,
                admin: su.user.admin,
                session_id: su.session_id,
            },
            via_cookie,
        )
    }))
}

/// Every `/api` route except the public ones needs a session or token.
/// Cookie-authenticated requests that change something must come from
/// Lumen's own pages.
pub async fn require_auth(State(s): State<AppState>, mut req: Request, next: Next) -> Response {
    let path = req.uri().path();
    if !path.starts_with("/api/") {
        return next.run(req).await;
    }
    let unsafe_method = !matches!(*req.method(), Method::GET | Method::HEAD | Method::OPTIONS);
    if is_public(req.method(), path) {
        // Sign-in forms must not be submitted from other sites either.
        if unsafe_method && path.starts_with("/api/auth/") && cross_site(req.headers()) {
            return cross_site_error().into_response();
        }
        return next.run(req).await;
    }
    match resolve(&s, req.headers()).await {
        Ok(Some((user, via_cookie))) => {
            if via_cookie && unsafe_method && cross_site(req.headers()) {
                return cross_site_error().into_response();
            }
            req.extensions_mut().insert(user);
            next.run(req).await
        }
        Ok(None) => unauthorized().into_response(),
        Err(e) => e.into_response(),
    }
}

/// The client's address, for sign-in throttling. Behind a reverse proxy
/// every request comes from the proxy: with `TRUST_PROXY=true`, use the
/// address the proxy appended to `X-Forwarded-For` (the right-most one; a
/// client can only forge the entries before it).
fn client_addr(headers: &HeaderMap, addr: Option<&ConnectInfo<SocketAddr>>) -> String {
    static TRUST: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    let trust = *TRUST.get_or_init(|| {
        std::env::var("TRUST_PROXY")
            .is_ok_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "true" | "yes"))
    });
    if trust
        && let Some(ip) = headers
            .get("x-forwarded-for")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.rsplit(',').next())
            .map(str::trim)
            .filter(|ip| ip.parse::<std::net::IpAddr>().is_ok())
    {
        return ip.to_string();
    }
    addr.map(|a| a.0.ip().to_string())
        .unwrap_or_else(|| "local".into())
}

fn user_agent(headers: &HeaderMap) -> Option<String> {
    headers
        .get(header::USER_AGENT)
        .and_then(|v| v.to_str().ok())
        .map(|s| s.chars().take(300).collect())
}

/// Start a browser session for `user` and answer with its cookie.
async fn start_session(s: &AppState, headers: &HeaderMap, user: User) -> ApiResult<Response> {
    let ua = user_agent(headers);
    let (token, _) = s
        .engine
        .issue_token(user.id, TokenKind::Browser, "", ua.as_deref())
        .await?;
    let mut resp = Json(user).into_response();
    resp.headers_mut()
        .insert(header::SET_COOKIE, session_cookie(headers, &token));
    Ok(resp)
}

// ── /api/auth ───────────────────────────────────────────────────────────────

/// Whether Lumen needs setting up, whether sign-up is open, and who is
/// signed in (if anyone).
#[utoipa::path(get, path = "/api/auth/status", tag = "accounts",
    responses((status = 200, body = AuthStatus)))]
pub async fn status(State(s): State<AppState>, headers: HeaderMap) -> ApiResult<Json<AuthStatus>> {
    let setup_needed = s.engine.db().user_count().await? == 0;
    let signup_open = setup_needed || s.engine.server_settings().await?.allow_signup;
    let user = match resolve(&s, &headers).await? {
        Some((u, _)) => Some(s.engine.db().user(u.id).await?),
        None => None,
    };
    Ok(Json(AuthStatus {
        setup_needed,
        signup_open,
        user,
    }))
}

/// Create the first account (an admin) and sign in. Only works once.
#[utoipa::path(post, path = "/api/auth/setup", tag = "accounts", request_body = NewAccount,
    responses((status = 200, body = User, description = "Signed in; sets the session cookie"), (status = 403)))]
pub async fn setup(
    State(s): State<AppState>,
    headers: HeaderMap,
    Json(a): Json<NewAccount>,
) -> ApiResult<Response> {
    let user = s.engine.setup(&a).await?;
    start_session(&s, &headers, user).await
}

/// Create an account (when an admin opened sign-up) and sign in.
#[utoipa::path(post, path = "/api/auth/signup", tag = "accounts", request_body = NewAccount,
    responses((status = 200, body = User, description = "Signed in; sets the session cookie"), (status = 403)))]
pub async fn signup(
    State(s): State<AppState>,
    headers: HeaderMap,
    Json(a): Json<NewAccount>,
) -> ApiResult<Response> {
    let user = s.engine.signup(&a).await?;
    start_session(&s, &headers, user).await
}

/// Sign in with email and password; sets the session cookie.
#[utoipa::path(post, path = "/api/auth/login", tag = "accounts", request_body = LoginRequest,
    responses((status = 200, body = User), (status = 401), (status = 403, description = "Too many failed attempts")))]
pub async fn login(
    State(s): State<AppState>,
    headers: HeaderMap,
    addr: Option<axum::Extension<ConnectInfo<SocketAddr>>>,
    Json(r): Json<LoginRequest>,
) -> ApiResult<Response> {
    let addr = client_addr(&headers, addr.as_ref().map(|a| &a.0));
    let user = s.engine.login(&r.email, &r.password, &addr).await?;
    start_session(&s, &headers, user).await
}

/// Sign in with email and password and get an API token (for the desktop
/// app and scripts) instead of a cookie.
#[utoipa::path(post, path = "/api/auth/token", tag = "accounts", request_body = TokenLogin,
    responses((status = 200, body = IssuedToken), (status = 401)))]
pub async fn token_login(
    State(s): State<AppState>,
    headers: HeaderMap,
    addr: Option<axum::Extension<ConnectInfo<SocketAddr>>>,
    Json(r): Json<TokenLogin>,
) -> ApiResult<Json<IssuedToken>> {
    let addr = client_addr(&headers, addr.as_ref().map(|a| &a.0));
    let user = s.engine.login(&r.email, &r.password, &addr).await?;
    let name = if r.name.trim().is_empty() {
        "API token".to_string()
    } else {
        r.name.trim().chars().take(100).collect()
    };
    let ua = user_agent(&headers);
    let (token, _) = s
        .engine
        .issue_token(user.id, TokenKind::Token, &name, ua.as_deref())
        .await?;
    Ok(Json(IssuedToken { token, user }))
}

/// Sign out: ends this session (or revokes the token used) and clears the
/// cookie.
#[utoipa::path(post, path = "/api/auth/logout", tag = "accounts",
    responses((status = 204)))]
pub async fn logout(State(s): State<AppState>, headers: HeaderMap) -> ApiResult<Response> {
    if let Some((u, _)) = resolve(&s, &headers).await? {
        s.engine.db().delete_session(u.id, u.session_id).await?;
    }
    let mut resp = StatusCode::NO_CONTENT.into_response();
    resp.headers_mut()
        .insert(header::SET_COOKIE, clear_cookie(&headers));
    Ok(resp)
}

// ── /api/account ────────────────────────────────────────────────────────────

#[utoipa::path(get, path = "/api/account", tag = "accounts", responses((status = 200, body = User)))]
pub async fn account(State(s): State<AppState>, user: CurrentUser) -> ApiResult<Json<User>> {
    Ok(Json(s.engine.db().user(user.id).await?))
}

/// Change your name or email (a new email needs your password).
#[utoipa::path(patch, path = "/api/account", tag = "accounts", request_body = ProfilePatch,
    responses((status = 200, body = User)))]
pub async fn update_account(
    State(s): State<AppState>,
    user: CurrentUser,
    Json(p): Json<ProfilePatch>,
) -> ApiResult<Json<User>> {
    Ok(Json(s.engine.update_profile(user.id, &p).await?))
}

/// Change your password; signs out your other sessions.
#[utoipa::path(post, path = "/api/account/password", tag = "accounts", request_body = PasswordChange,
    responses((status = 204)))]
pub async fn change_password(
    State(s): State<AppState>,
    user: CurrentUser,
    Json(p): Json<PasswordChange>,
) -> ApiResult<StatusCode> {
    s.engine
        .change_password(user.id, &p.current, &p.new, user.session_id)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct PasswordConfirm {
    pub password: String,
}

/// Delete your account and everything in it.
#[utoipa::path(delete, path = "/api/account", tag = "accounts", request_body = PasswordConfirm,
    responses((status = 204)))]
pub async fn delete_account(
    State(s): State<AppState>,
    headers: HeaderMap,
    user: CurrentUser,
    Json(p): Json<PasswordConfirm>,
) -> ApiResult<Response> {
    s.engine.delete_own_account(user.id, &p.password).await?;
    let mut resp = StatusCode::NO_CONTENT.into_response();
    resp.headers_mut()
        .insert(header::SET_COOKIE, clear_cookie(&headers));
    Ok(resp)
}

/// Your browser sessions and API tokens.
#[utoipa::path(get, path = "/api/account/sessions", tag = "accounts",
    responses((status = 200, body = Vec<SessionInfo>)))]
pub async fn sessions(
    State(s): State<AppState>,
    user: CurrentUser,
) -> ApiResult<Json<Vec<SessionInfo>>> {
    Ok(Json(
        s.engine.db().sessions(user.id, user.session_id).await?,
    ))
}

/// End a session or revoke a token.
#[utoipa::path(delete, path = "/api/account/sessions/{id}", tag = "accounts",
    params(("id" = i64, Path)), responses((status = 204)))]
pub async fn delete_session(
    State(s): State<AppState>,
    user: CurrentUser,
    Path(id): Path<i64>,
) -> ApiResult<StatusCode> {
    s.engine.db().delete_session(user.id, id).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Create a personal API token. It is shown only in this response.
#[utoipa::path(post, path = "/api/account/tokens", tag = "accounts", request_body = NewToken,
    responses((status = 200, body = IssuedToken)))]
pub async fn create_token(
    State(s): State<AppState>,
    user: CurrentUser,
    Json(t): Json<NewToken>,
) -> ApiResult<Json<IssuedToken>> {
    let name = t.name.trim();
    if name.is_empty() {
        return Err(ApiError::bad_request("give the token a name"));
    }
    let name: String = name.chars().take(100).collect();
    let (token, _) = s
        .engine
        .issue_token(user.id, TokenKind::Token, &name, None)
        .await?;
    Ok(Json(IssuedToken {
        token,
        user: s.engine.db().user(user.id).await?,
    }))
}

// ── /api/admin ──────────────────────────────────────────────────────────────

#[utoipa::path(get, path = "/api/admin/users", tag = "accounts",
    responses((status = 200, body = Vec<User>), (status = 403)))]
pub async fn list_users(State(s): State<AppState>, _: Admin) -> ApiResult<Json<Vec<User>>> {
    Ok(Json(s.engine.db().users().await?))
}

#[utoipa::path(post, path = "/api/admin/users", tag = "accounts", request_body = AdminNewUser,
    responses((status = 200, body = User), (status = 403)))]
pub async fn create_user(
    State(s): State<AppState>,
    _: Admin,
    Json(u): Json<AdminNewUser>,
) -> ApiResult<Json<User>> {
    Ok(Json(s.engine.admin_create_user(&u).await?))
}

/// Rename, make admin, disable, or set a new password (which signs the user
/// out everywhere).
#[utoipa::path(patch, path = "/api/admin/users/{id}", tag = "accounts", request_body = AdminUserPatch,
    params(("id" = i64, Path)), responses((status = 200, body = User), (status = 403)))]
pub async fn update_user(
    State(s): State<AppState>,
    Admin(me): Admin,
    Path(id): Path<i64>,
    Json(p): Json<AdminUserPatch>,
) -> ApiResult<Json<User>> {
    Ok(Json(s.engine.admin_update_user(me.id, id, &p).await?))
}

/// Delete a user and everything in their library.
#[utoipa::path(delete, path = "/api/admin/users/{id}", tag = "accounts",
    params(("id" = i64, Path)), responses((status = 204), (status = 403)))]
pub async fn delete_user(
    State(s): State<AppState>,
    Admin(me): Admin,
    Path(id): Path<i64>,
) -> ApiResult<StatusCode> {
    s.engine.admin_delete_user(me.id, id).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(get, path = "/api/settings/server", tag = "accounts",
    responses((status = 200, body = ServerSettings), (status = 403)))]
pub async fn get_server_settings(
    State(s): State<AppState>,
    _: Admin,
) -> ApiResult<Json<ServerSettings>> {
    Ok(Json(s.engine.server_settings().await?))
}

#[utoipa::path(put, path = "/api/settings/server", tag = "accounts", request_body = ServerSettings,
    responses((status = 200, body = ServerSettings), (status = 403)))]
pub async fn put_server_settings(
    State(s): State<AppState>,
    _: Admin,
    Json(v): Json<ServerSettings>,
) -> ApiResult<Json<ServerSettings>> {
    s.engine.db().save_settings(&v).await?;
    Ok(Json(v))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn h(pairs: &[(&'static str, &str)]) -> HeaderMap {
        let mut m = HeaderMap::new();
        for (k, v) in pairs {
            m.insert(*k, HeaderValue::from_str(v).unwrap());
        }
        m
    }

    #[test]
    fn cross_site_checks() {
        assert!(!cross_site(&h(&[])));
        assert!(!cross_site(&h(&[("sec-fetch-site", "same-origin")])));
        assert!(cross_site(&h(&[("sec-fetch-site", "cross-site")])));
        assert!(cross_site(&h(&[("sec-fetch-site", "same-site")])));
        assert!(!cross_site(&h(&[
            ("host", "127.0.0.1:8080"),
            ("origin", "http://127.0.0.1:8080")
        ])));
        assert!(cross_site(&h(&[
            ("host", "127.0.0.1:8080"),
            ("origin", "https://evil.example")
        ])));
        assert!(cross_site(&h(&[("host", "a.example"), ("origin", "null")])));
        assert!(!cross_site(&h(&[
            ("host", "internal:8080"),
            ("x-forwarded-host", "rss.example.com"),
            ("origin", "https://rss.example.com")
        ])));
    }

    #[test]
    fn reads_tokens() {
        let m = h(&[("cookie", "a=b; lumen_session=lmn_x; c=d")]);
        assert_eq!(cookie(&m), Some("lmn_x"));
        let m = h(&[("authorization", "Bearer lmn_y")]);
        assert_eq!(bearer(&m), Some("lmn_y"));
        assert!(is_public(&Method::POST, "/api/inboxes/abc/webhook"));
        assert!(!is_public(&Method::GET, "/api/inboxes/abc/webhook"));
        assert!(!is_public(&Method::GET, "/api/entries"));
    }
}
