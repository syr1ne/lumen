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
        BROWSER_IDLE, CurrentUser, check_email, check_password, clear_cookie, dummy_hash,
        hash_password, new_token, resolve, session_cookie, token_hash, user_agent, verify_password,
    },
    error::{ApiError, ApiResult, ErrorBody},
    limits::ClientAddr,
    settings::{Registration, ServerSettings},
};

#[derive(Debug, Deserialize, ToSchema)]
pub struct SignUp {
    pub email: String,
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
    pub email: String,
    pub password: String,
    /// Set by the desktop and mobile apps: answer with a device token named
    /// this instead of setting a cookie.
    pub device_name: Option<String>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct SignedIn {
    pub user: User,
    /// The bearer token, only for device sign-ins. Shown once; the server
    /// keeps only its hash.
    pub token: Option<String>,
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

#[derive(Debug, Serialize, ToSchema)]
pub struct SessionView {
    #[serde(flatten)]
    pub session: Session,
    /// Whether this is the session making the request.
    pub current: bool,
}

/// Starts a browser session (cookie) or issues a device token.
async fn sign_in(
    s: &AppState,
    headers: &HeaderMap,
    user: User,
    device_name: Option<&str>,
) -> ApiResult<Response> {
    let (token, hash) = new_token();
    let ua = user_agent(headers);
    s.store.touch_login(user.id).await?;
    match device_name {
        Some(name) => {
            let name: String = name.trim().chars().take(100).collect();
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
            let mut resp = Json(SignedIn { user, token: None }).into_response();
            resp.headers_mut()
                .insert(header::SET_COOKIE, session_cookie(s, headers, &token));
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
        (status = 409, body = ErrorBody, description = "The email is taken"),
        (status = 422, body = ErrorBody),
        (status = 429, body = ErrorBody)))]
pub async fn signup(
    State(s): State<AppState>,
    ClientAddr(addr): ClientAddr,
    headers: HeaderMap,
    Json(body): Json<SignUp>,
) -> ApiResult<Response> {
    let email = check_email(&body.email)?;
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
            email,
            name: body.name.chars().take(100).collect(),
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
                "email_taken",
                "an account with this email exists",
            ),
            StoreError::Invalid(m) => ApiError::new(StatusCode::FORBIDDEN, "invalid_invite", m),
            other => other.into(),
        })?;
    s.refresh_network_policy().await?;
    sign_in(&s, &headers, user, body.device_name.as_deref()).await
}

/// Sign in with email and password.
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
    // Not an address anyone could have signed up with: refuse before it
    // reaches the rate limiter.
    if body.email.len() > 254 || body.password.len() > 1024 {
        return Err(ApiError::new(
            StatusCode::UNAUTHORIZED,
            "bad_credentials",
            "wrong email or password",
        ));
    }
    let attempt = s.limits.begin_login(&body.email, &addr)?;
    let found = s.store.user_by_email(&body.email).await?;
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
        return Err(ApiError::new(
            StatusCode::UNAUTHORIZED,
            "bad_credentials",
            "wrong email or password",
        ));
    };
    attempt.succeeded();
    sign_in(&s, &headers, user, body.device_name.as_deref()).await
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
    resp.headers_mut()
        .insert(header::SET_COOKIE, clear_cookie(&s, &headers));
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
    let name: String = body.name.chars().take(100).collect();
    Ok(Json(s.store.set_user_name(me.id, &name).await?))
}

/// Change your password. Signs out every other session and device.
#[utoipa::path(post, path = "/api/v1/account/password", tag = "account",
    request_body = PasswordChange,
    responses((status = 204), (status = 401, body = ErrorBody), (status = 422, body = ErrorBody)))]
pub async fn change_password(
    State(s): State<AppState>,
    me: CurrentUser,
    ClientAddr(addr): ClientAddr,
    Json(body): Json<PasswordChange>,
) -> ApiResult<StatusCode> {
    check_password(&body.new)?;
    let user = s.store.user(me.id).await?;
    let attempt = s.limits.begin_login(&user.email, &addr)?;
    let hash = s.store.password_hash(me.id).await?;
    if !verify_password(body.current, hash).await {
        return Err(ApiError::new(
            StatusCode::UNAUTHORIZED,
            "bad_credentials",
            "the current password is wrong",
        ));
    }
    attempt.succeeded();
    let new_hash = hash_password(body.new).await?;
    s.store.set_password_hash(me.id, &new_hash).await?;
    s.store.delete_sessions(me.id, Some(me.session_id)).await?;
    Ok(StatusCode::NO_CONTENT)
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
