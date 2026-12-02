//! Sign-up, sign-in, sign-out, the signed-in account, and its sessions and
//! device tokens.

use axum::{
    Json,
    extract::{Path, State},
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
};
use lumen_store::{NewUser, Session, SessionKind, StoreError, User};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::{
    AppState,
    auth::{
        BROWSER_IDLE, CurrentUser, check_password, check_username, clear_cookies, device_cookie,
        device_cookie_keys, dummy_hash, hash_password, new_token, random_secret, resolve,
        session_cookies, set_cookies, token_hash, user_agent, verify_password,
    },
    error::{ApiError, ApiResult, ErrorBody},
    limits::{ClientAddr, Vouch},
    settings::{Registration, ServerSettings},
};

#[derive(Debug, Deserialize, ToSchema)]
pub struct SignUp {
    pub username: String,
    pub password: String,
    #[serde(default)]
    pub name: String,
    /// Required when registration is invite-only.
    pub invite_code: Option<String>,
    /// Set by the desktop and mobile apps: answer with a device token named
    /// this instead of setting a cookie.
    pub device_name: Option<String>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct SignIn {
    pub username: String,
    pub password: String,
    /// Set by the desktop and mobile apps: answer with a device token named
    /// this instead of setting a cookie.
    pub device_name: Option<String>,
    /// Apps: the `device_key` an earlier sign-in to this account gave. A
    /// known device isn't stopped by the lock that strangers' failed
    /// guesses put on the account. Browsers hold theirs in a cookie.
    pub device_key: Option<String>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct SignedIn {
    pub user: User,
    /// The bearer token, only for device sign-ins. Shown once; the server
    /// keeps only its hash.
    pub token: Option<String>,
    /// Apps: this device's key for this account, to send with later
    /// sign-ins (`SignIn::device_key`). Browsers get a cookie instead.
    pub device_key: Option<String>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct CurrentSession {
    pub user: User,
    pub session_id: i64,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct ProfilePatch {
    pub name: String,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct PasswordChange {
    pub current: String,
    pub new: String,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct UsernameChange {
    pub username: String,
    /// The current password, to confirm it's you.
    pub password: String,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct AccountDeletion {
    /// The current password, to confirm it's you.
    pub password: String,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct NewToken {
    /// What the token is for, shown in the device list.
    pub name: String,
    /// The current password, to confirm it's you.
    pub password: String,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct CreatedToken {
    pub session: Session,
    /// The bearer token (`Authorization: Bearer …`), shown once; the server
    /// keeps only its hash.
    pub token: String,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct SessionView {
    #[serde(flatten)]
    pub session: Session,
    /// Whether this is the session making the request.
    pub current: bool,
}

/// A name someone typed (theirs, a device's or a token's), as stored:
/// trimmed, control characters dropped, at most 100 characters.
pub(crate) fn clean_name(name: &str) -> String {
    name.trim()
        .chars()
        .filter(|c| !c.is_control())
        .take(100)
        .collect()
}

/// A new known-device key.
fn new_device_key() -> String {
    format!("lmd_{}", random_secret(32))
}

/// The known-device keys this sign-in presents for `user_id`: the app's
/// `device_key`, else the browser's cookies for that account (each is
/// tried, so a cookie planted beside the real one can't hide it).
fn presented_device_keys<'a>(
    headers: &'a HeaderMap,
    user_id: i64,
    from_body: Option<&'a str>,
) -> Vec<&'a str> {
    match from_body
        .map(str::trim)
        .filter(|k| !k.is_empty() && k.len() <= 128)
    {
        Some(key) => vec![key],
        None => device_cookie_keys(headers, user_id),
    }
}

/// Starts a browser session (cookie) or issues a device token, and makes
/// sure the browser or app is a known device of the account: `known_key`
/// is the key it showed when the account already knows it; otherwise a new
/// one is made and remembered.
async fn sign_in(
    s: &AppState,
    headers: &HeaderMap,
    user: User,
    device_name: Option<&str>,
    known_key: Option<&str>,
) -> ApiResult<Response> {
    let (token, hash) = new_token();
    let ua = user_agent(headers);
    s.store.touch_login(user.id).await?;
    let device_key = match known_key {
        Some(key) => key.to_owned(),
        None => {
            let key = new_device_key();
            s.store.remember_device(user.id, &token_hash(&key)).await?;
            key
        }
    };
    match device_name {
        Some(name) => {
            let name = clean_name(name);
            let name = if name.is_empty() {
                "Device".to_owned()
            } else {
                name
            };
            s.store
                .create_session(
                    user.id,
                    &hash,
                    SessionKind::Device,
                    &name,
                    ua.as_deref(),
                    None,
                )
                .await?;
            Ok(Json(SignedIn {
                user,
                token: Some(token),
                device_key: Some(device_key),
            })
            .into_response())
        }
        None => {
            s.store
                .create_session(
                    user.id,
                    &hash,
                    SessionKind::Browser,
                    "",
                    ua.as_deref(),
                    Some(BROWSER_IDLE),
                )
                .await?;
            let user_id = user.id;
            let mut resp = Json(SignedIn {
                user,
                token: None,
                device_key: None,
            })
            .into_response();
            set_cookies(&mut resp, session_cookies(s, headers, &token));
            // Sent again when already known, so the cookie's age restarts.
            resp.headers_mut().append(
                header::SET_COOKIE,
                device_cookie(s, headers, user_id, &device_key),
            );
            Ok(resp)
        }
    }
}

/// Create an account and sign in. The first account on a server becomes its
/// admin; after that the admin's registration setting applies.
#[utoipa::path(post, path = "/api/v1/auth/signup", tag = "auth", request_body = SignUp,
    responses(
        (status = 200, body = SignedIn, description = "Signed in; browsers get the session cookie"),
        (status = 403, body = ErrorBody, description = "Registration is closed or needs an invite"),
        (status = 409, body = ErrorBody, description = "The username is taken"),
        (status = 422, body = ErrorBody),
        (status = 429, body = ErrorBody)))]
pub async fn signup(
    State(s): State<AppState>,
    ClientAddr(addr): ClientAddr,
    headers: HeaderMap,
    Json(body): Json<SignUp>,
) -> ApiResult<Response> {
    let username = check_username(&body.username)?;
    check_password(&body.password)?;
    let first = s.store.user_count().await? == 0;
    let mut invite_code_hash = None;
    if !first {
        match ServerSettings::load(&s).await?.registration {
            Registration::Open => {}
            Registration::InviteOnly => {
                let code = body
                    .invite_code
                    .as_deref()
                    .map(str::trim)
                    .filter(|c| !c.is_empty())
                    .ok_or_else(|| ApiError::forbidden("an invite code is needed to sign up"))?;
                invite_code_hash = Some(token_hash(code));
            }
            Registration::Closed => {
                return Err(ApiError::forbidden(
                    "sign-up is closed; ask the admin for an account",
                ));
            }
        }
    }
    s.limits.take_signup(&addr)?;
    let password_hash = hash_password(body.password).await?;
    let user = s
        .store
        .create_user(NewUser {
            username,
            name: clean_name(&body.name),
            password_hash,
            invite_code_hash,
            first_only: first,
        })
        .await
        .map_err(|e| match e {
            StoreError::Conflict(what) if what == "first_account" => ApiError::new(
                StatusCode::CONFLICT,
                "setup_done",
                "someone else just set up this server; reload and try again",
            ),
            StoreError::Conflict(_) => ApiError::new(
                StatusCode::CONFLICT,
                "username_taken",
                "an account with this username exists",
            ),
            StoreError::Invalid(m) => ApiError::new(StatusCode::FORBIDDEN, "invalid_invite", m),
            other => other.into(),
        })?;
    s.refresh_network_policy().await?;
    sign_in(&s, &headers, user, body.device_name.as_deref(), None).await
}

/// Sign in with username and password.
///
/// Failed guesses are limited per address and per username. The
/// per-username limit doesn't apply to browsers and apps that have signed
/// in to the account before (a known-device cookie, or `device_key` for
/// apps), so strangers guessing can't lock the owner out.
#[utoipa::path(post, path = "/api/v1/auth/login", tag = "auth", request_body = SignIn,
    responses(
        (status = 200, body = SignedIn, description = "Signed in; browsers get the session cookie"),
        (status = 401, body = ErrorBody),
        (status = 429, body = ErrorBody, description = "Too many failed attempts")))]
pub async fn login(
    State(s): State<AppState>,
    ClientAddr(addr): ClientAddr,
    headers: HeaderMap,
    Json(body): Json<SignIn>,
) -> ApiResult<Response> {
    let bad = || {
        ApiError::new(
            StatusCode::UNAUTHORIZED,
            "bad_credentials",
            "wrong username or password",
        )
    };
    // Not a name anyone could have: refuse before it reaches the rate
    // limiter (which keeps a counter per name).
    if body.username.trim().len() > crate::auth::USERNAME_MAX || body.password.len() > 1024 {
        return Err(bad());
    }
    let found = s.store.user_by_username(&body.username).await?;
    // A known device of this account? Only a key the store knows counts.
    let mut known: Option<(&str, Vec<u8>)> = None;
    if let Some((user, _)) = &found {
        for key in presented_device_keys(&headers, user.id, body.device_key.as_deref()) {
            let hash = token_hash(key);
            if s.store.is_known_device(user.id, &hash).await? {
                known = Some((key, hash));
                break;
            }
        }
    }
    let vouch = match &known {
        Some((_, hash)) => Vouch::KnownDevice(hash),
        None => Vouch::Stranger,
    };
    let attempt = s.limits.begin_login(&body.username, &addr, vouch)?;
    let ok = match &found {
        Some((user, hash)) if !user.disabled => {
            verify_password(body.password.clone(), hash.clone()).await
        }
        // Spend the same time when the account doesn't exist or is disabled.
        _ => {
            let _ = verify_password(body.password.clone(), dummy_hash().await).await;
            false
        }
    };
    let Some((user, _)) = found.filter(|_| ok) else {
        return Err(bad());
    };
    attempt.succeeded();
    let known_key = known.map(|(key, _)| key);
    sign_in(&s, &headers, user, body.device_name.as_deref(), known_key).await
}

/// Sign out: ends this session (or revokes the device token used) and clears
/// the cookie.
#[utoipa::path(post, path = "/api/v1/auth/logout", tag = "auth", responses((status = 204)))]
pub async fn logout(State(s): State<AppState>, headers: HeaderMap) -> ApiResult<Response> {
    if let Some(found) = resolve(&s, &headers).await? {
        s.store
            .delete_session(found.current.id, found.current.session_id)
            .await?;
    }
    let mut resp = StatusCode::NO_CONTENT.into_response();
    set_cookies(&mut resp, clear_cookies(&s, &headers));
    Ok(resp)
}

/// The signed-in account.
#[utoipa::path(get, path = "/api/v1/auth/session", tag = "auth",
    responses((status = 200, body = CurrentSession), (status = 401, body = ErrorBody)))]
pub async fn session(
    State(s): State<AppState>,
    me: CurrentUser,
) -> ApiResult<Json<CurrentSession>> {
    Ok(Json(CurrentSession {
        user: s.store.user(me.id).await?,
        session_id: me.session_id,
    }))
}

#[utoipa::path(patch, path = "/api/v1/account", tag = "account", request_body = ProfilePatch,
    responses((status = 200, body = User)))]
pub async fn update_profile(
    State(s): State<AppState>,
    me: CurrentUser,
    Json(body): Json<ProfilePatch>,
) -> ApiResult<Json<User>> {
    Ok(Json(
        s.store
            .set_user_name(me.id, &clean_name(&body.name))
            .await?,
    ))
}

/// Change your password. Signs out every other session and device.
#[utoipa::path(post, path = "/api/v1/account/password", tag = "account",
    request_body = PasswordChange,
    responses((status = 204), (status = 401, body = ErrorBody), (status = 422, body = ErrorBody)))]
pub async fn change_password(
    State(s): State<AppState>,
    me: CurrentUser,
    ClientAddr(addr): ClientAddr,
    headers: HeaderMap,
    Json(body): Json<PasswordChange>,
) -> ApiResult<StatusCode> {
    check_password(&body.new)?;
    confirm_password(&s, &me, &addr, body.current).await?;
    let new_hash = hash_password(body.new).await?;
    s.store.set_password_hash(me.id, &new_hash).await?;
    s.store.delete_sessions(me.id, Some(me.session_id)).await?;
    // Devices that signed in with the old password aren't vouched for any
    // more; this browser keeps its cookie's standing (the key it sent that
    // the account knows, should another be planted beside it).
    let mut keep = None;
    for key in device_cookie_keys(&headers, me.id) {
        let hash = token_hash(key);
        if s.store.is_known_device(me.id, &hash).await? {
            keep = Some(hash);
            break;
        }
    }
    s.store.forget_devices(me.id, keep.as_deref()).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Checks the signed-in account's password, counting a wrong one against
/// the sign-in limits.
async fn confirm_password(
    s: &AppState,
    me: &CurrentUser,
    addr: &str,
    password: String,
) -> ApiResult<User> {
    let user = s.store.user(me.id).await?;
    if password.len() > 1024 {
        return Err(wrong_password());
    }
    let attempt = s
        .limits
        .begin_login(&user.username, addr, Vouch::Session(me.session_id))?;
    let hash = s.store.password_hash(me.id).await?;
    if !verify_password(password, hash).await {
        return Err(wrong_password());
    }
    attempt.succeeded();
    Ok(user)
}

fn wrong_password() -> ApiError {
    ApiError::new(
        StatusCode::UNAUTHORIZED,
        "bad_credentials",
        "the current password is wrong",
    )
}

/// Change your sign-in username.
///
/// Needs the current password. Other sessions stay signed in.
#[utoipa::path(post, path = "/api/v1/account/username", tag = "account",
    request_body = UsernameChange,
    responses((status = 200, body = User), (status = 401, body = ErrorBody),
        (status = 409, body = ErrorBody, description = "Another account has this username"),
        (status = 422, body = ErrorBody), (status = 429, body = ErrorBody)))]
pub async fn change_username(
    State(s): State<AppState>,
    me: CurrentUser,
    ClientAddr(addr): ClientAddr,
    Json(body): Json<UsernameChange>,
) -> ApiResult<Json<User>> {
    let username = check_username(&body.username)?;
    confirm_password(&s, &me, &addr, body.password).await?;
    let user = s
        .store
        .set_username(me.id, &username)
        .await
        .map_err(|e| match e {
            StoreError::Conflict(_) => ApiError::new(
                StatusCode::CONFLICT,
                "username_taken",
                "an account with this username exists",
            ),
            other => other.into(),
        })?;
    tracing::info!(user = me.id, "sign-in username changed");
    Ok(Json(user))
}

/// Delete your account and everything in it.
///
/// Needs the current password. Your subscriptions, folders, saved entries,
/// rules and settings go; the last admin can't leave until another
/// account is made admin. Signs out everywhere.
#[utoipa::path(post, path = "/api/v1/account/delete", tag = "account",
    request_body = AccountDeletion,
    responses((status = 204, description = "Deleted; the session cookie is cleared"),
        (status = 401, body = ErrorBody),
        (status = 422, body = ErrorBody, description = "The last admin can't delete their account"),
        (status = 429, body = ErrorBody)))]
pub async fn delete_account(
    State(s): State<AppState>,
    me: CurrentUser,
    ClientAddr(addr): ClientAddr,
    headers: HeaderMap,
    Json(body): Json<AccountDeletion>,
) -> ApiResult<Response> {
    confirm_password(&s, &me, &addr, body.password).await?;
    s.store.delete_user(me.id).await.map_err(|e| match e {
        StoreError::Invalid(_) => ApiError::invalid(
            "you're the only admin: make another account admin before deleting yours",
        ),
        other => other.into(),
    })?;
    s.rules.invalidate(me.id);
    s.refresh_network_policy().await?;
    tracing::info!(user = me.id, "account deleted by its owner");
    let mut resp = StatusCode::NO_CONTENT.into_response();
    set_cookies(&mut resp, clear_cookies(&s, &headers));
    Ok(resp)
}

/// Most API tokens one account may hold.
pub const MAX_TOKENS: usize = 50;

/// Create an API token for a script or another app.
///
/// Needs the current password. The token has full access to your account
/// (there are no scopes) and lasts until revoked in the device list; it is
/// shown once.
#[utoipa::path(post, path = "/api/v1/account/tokens", tag = "account",
    request_body = NewToken,
    responses((status = 201, body = CreatedToken), (status = 401, body = ErrorBody),
        (status = 422, body = ErrorBody), (status = 429, body = ErrorBody)))]
pub async fn create_token(
    State(s): State<AppState>,
    me: CurrentUser,
    ClientAddr(addr): ClientAddr,
    Json(body): Json<NewToken>,
) -> ApiResult<(StatusCode, Json<CreatedToken>)> {
    let name: String = body.name.trim().chars().take(100).collect();
    if name.is_empty() || name.chars().any(char::is_control) {
        return Err(ApiError::invalid("give the token a name"));
    }
    confirm_password(&s, &me, &addr, body.password).await?;
    let held = s
        .store
        .sessions(me.id)
        .await?
        .iter()
        .filter(|x| x.kind == SessionKind::Token)
        .count();
    if held >= MAX_TOKENS {
        return Err(ApiError::invalid(format!(
            "an account can hold at most {MAX_TOKENS} API tokens; revoke one first"
        )));
    }
    let (token, hash) = new_token();
    let session = s
        .store
        .create_session(me.id, &hash, SessionKind::Token, &name, None, None)
        .await?;
    tracing::info!(user = me.id, session = session.id, "API token created");
    Ok((StatusCode::CREATED, Json(CreatedToken { session, token })))
}

/// Your signed-in browsers and devices.
#[utoipa::path(get, path = "/api/v1/account/sessions", tag = "account",
    responses((status = 200, body = Vec<SessionView>)))]
pub async fn sessions(
    State(s): State<AppState>,
    me: CurrentUser,
) -> ApiResult<Json<Vec<SessionView>>> {
    let list = s.store.sessions(me.id).await?;
    Ok(Json(
        list.into_iter()
            .map(|session| SessionView {
                current: session.id == me.session_id,
                session,
            })
            .collect(),
    ))
}

/// Sign out a browser or revoke a device token.
#[utoipa::path(delete, path = "/api/v1/account/sessions/{id}", tag = "account",
    params(("id" = i64, Path)),
    responses((status = 204), (status = 404, body = ErrorBody)))]
pub async fn revoke_session(
    State(s): State<AppState>,
    me: CurrentUser,
    Path(id): Path<i64>,
) -> ApiResult<StatusCode> {
    s.store.delete_session(me.id, id).await?;
    Ok(StatusCode::NO_CONTENT)
}
