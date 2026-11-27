//! Account administration and invites (admin only).

use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
};
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use chrono::{Duration, Utc};
use lumen_store::{Invite, User};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::{
    AppState,
    auth::{Admin, hash_password, token_hash},
    error::{ApiError, ApiResult, ErrorBody},
};

#[derive(Debug, Deserialize, ToSchema)]
pub struct UserPatch {
    pub disabled: Option<bool>,
    pub is_admin: Option<bool>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct PasswordReset {
    /// A new random password for the account, shown once. The user's
    /// sessions and devices were signed out.
    pub password: String,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct NewInvite {
    #[serde(default)]
    pub note: String,
    /// Days until the code stops working; none means it never expires.
    pub expires_in_days: Option<u32>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct CreatedInvite {
    pub invite: Invite,
    /// The code to hand out, shown once.
    pub code: String,
}

fn random_secret(bytes: usize) -> String {
    let mut b = vec![0u8; bytes];
    getrandom::fill(&mut b).expect("the OS random number generator works");
    URL_SAFE_NO_PAD.encode(b)
}

#[utoipa::path(get, path = "/api/v1/admin/users", tag = "admin",
    responses((status = 200, body = Vec<User>)))]
pub async fn list_users(State(s): State<AppState>, _: Admin) -> ApiResult<Json<Vec<User>>> {
    Ok(Json(s.store.users().await?))
}

/// Disable or enable an account, or grant or remove admin. The last enabled
/// admin can't be disabled or demoted.
#[utoipa::path(patch, path = "/api/v1/admin/users/{id}", tag = "admin",
    params(("id" = i64, Path)), request_body = UserPatch,
    responses((status = 200, body = User), (status = 404, body = ErrorBody), (status = 422, body = ErrorBody)))]
pub async fn update_user(
    State(s): State<AppState>,
    _: Admin,
    Path(id): Path<i64>,
    Json(patch): Json<UserPatch>,
) -> ApiResult<Json<User>> {
    let mut user = s.store.user(id).await?;
    if let Some(disabled) = patch.disabled {
        user = s.store.set_user_disabled(id, disabled).await?;
    }
    if let Some(is_admin) = patch.is_admin {
        user = s.store.set_user_admin(id, is_admin).await?;
    }
    Ok(Json(user))
}

/// Delete an account and everything it owns.
#[utoipa::path(delete, path = "/api/v1/admin/users/{id}", tag = "admin",
    params(("id" = i64, Path)),
    responses((status = 204), (status = 404, body = ErrorBody), (status = 422, body = ErrorBody)))]
pub async fn delete_user(
    State(s): State<AppState>,
    Admin(me): Admin,
    Path(id): Path<i64>,
) -> ApiResult<StatusCode> {
    if id == me.id {
        return Err(ApiError::invalid(
            "you can't delete your own account from the admin page",
        ));
    }
    s.store.delete_user(id).await?;
    s.refresh_network_policy().await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Give an account a new random password and sign it out everywhere.
#[utoipa::path(post, path = "/api/v1/admin/users/{id}/reset-password", tag = "admin",
    params(("id" = i64, Path)),
    responses((status = 200, body = PasswordReset), (status = 404, body = ErrorBody)))]
pub async fn reset_password(
    State(s): State<AppState>,
    _: Admin,
    Path(id): Path<i64>,
) -> ApiResult<Json<PasswordReset>> {
    s.store.user(id).await?;
    let password = random_secret(12);
    let hash = hash_password(password.clone()).await?;
    s.store.set_password_hash(id, &hash).await?;
    s.store.delete_sessions(id, None).await?;
    Ok(Json(PasswordReset { password }))
}

#[utoipa::path(get, path = "/api/v1/admin/invites", tag = "admin",
    responses((status = 200, body = Vec<Invite>)))]
pub async fn list_invites(State(s): State<AppState>, _: Admin) -> ApiResult<Json<Vec<Invite>>> {
    Ok(Json(s.store.invites().await?))
}

/// Create an invite code for invite-only registration.
#[utoipa::path(post, path = "/api/v1/admin/invites", tag = "admin", request_body = NewInvite,
    responses((status = 201, body = CreatedInvite)))]
pub async fn create_invite(
    State(s): State<AppState>,
    Admin(me): Admin,
    Json(body): Json<NewInvite>,
) -> ApiResult<(StatusCode, Json<CreatedInvite>)> {
    let code = random_secret(16);
    let expires_at = body
        .expires_in_days
        .map(|d| Utc::now() + Duration::days(i64::from(d.min(3650))));
    let note: String = body.note.chars().take(200).collect();
    let invite = s
        .store
        .create_invite(&token_hash(&code), me.id, &note, expires_at)
        .await?;
    Ok((StatusCode::CREATED, Json(CreatedInvite { invite, code })))
}

#[utoipa::path(delete, path = "/api/v1/admin/invites/{id}", tag = "admin",
    params(("id" = i64, Path)),
    responses((status = 204), (status = 404, body = ErrorBody)))]
pub async fn delete_invite(
    State(s): State<AppState>,
    _: Admin,
    Path(id): Path<i64>,
) -> ApiResult<StatusCode> {
    s.store.delete_invite(id).await?;
    Ok(StatusCode::NO_CONTENT)
}
