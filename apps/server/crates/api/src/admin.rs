//! Account administration and invites (admin only).

use axum::{
    Json,
    extract::{Path, Query, State},
    http::StatusCode,
};
use chrono::{Duration, Utc};
use lumen_store::{AdminUser, Invite, StoreError, User, UserCounts};
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};

use crate::{
    AppState,
    auth::{Admin, hash_password, token_hash},
    error::{ApiError, ApiResult, ErrorBody},
};

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct UserSearch {
    /// Part of a username or name (case-insensitive).
    pub q: Option<String>,
}

/// The user list: the matching accounts (at most 1000) and counts over all
/// of them.
#[derive(Debug, Serialize, ToSchema)]
pub struct AdminUsers {
    pub users: Vec<AdminUser>,
    pub counts: UserCounts,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct CacheCleared {
    pub freed_bytes: u64,
}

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

/// Admin actions on accounts are logged with ids only: never a username, a
/// name or a password.
fn audit(admin: i64, user: i64, action: &'static str) {
    tracing::info!(admin, user, action, "admin changed an account");
}

/// The last admin rule, as a clear 422.
fn last_admin(e: StoreError) -> crate::error::ApiError {
    match e {
        StoreError::Invalid(m) => ApiError::invalid(m),
        other => other.into(),
    }
}

/// Accounts with what they hold, and counts over every account.
#[utoipa::path(get, path = "/api/v1/admin/users", tag = "admin", params(UserSearch),
    responses((status = 200, body = AdminUsers), (status = 403, body = ErrorBody)))]
pub async fn list_users(
    State(s): State<AppState>,
    _: Admin,
    Query(q): Query<UserSearch>,
) -> ApiResult<Json<AdminUsers>> {
    let search: Option<String> = q.q.map(|q| q.chars().take(200).collect());
    Ok(Json(AdminUsers {
        users: s.store.admin_users(search.as_deref()).await?,
        counts: s.store.user_counts().await?,
    }))
}

/// Disable or enable an account, or grant or remove admin. The last enabled
/// admin can't be disabled or demoted.
#[utoipa::path(patch, path = "/api/v1/admin/users/{id}", tag = "admin",
    params(("id" = i64, Path)), request_body = UserPatch,
    responses((status = 200, body = User), (status = 404, body = ErrorBody), (status = 422, body = ErrorBody)))]
pub async fn update_user(
    State(s): State<AppState>,
    Admin(me): Admin,
    Path(id): Path<i64>,
    Json(patch): Json<UserPatch>,
) -> ApiResult<Json<User>> {
    let user = s.store.user(id).await?;
    if patch.disabled == Some(true) && id == me.id {
        return Err(ApiError::invalid("you can't disable your own account"));
    }
    // Only what changes, and all of it in one transaction: a refused part
    // (the last admin) leaves the account exactly as it was.
    let disabled = patch.disabled.filter(|d| *d != user.disabled);
    let is_admin = patch.is_admin.filter(|a| *a != user.is_admin);
    if disabled.is_none() && is_admin.is_none() {
        return Ok(Json(user));
    }
    let user = s
        .store
        .update_user_flags(id, disabled, is_admin)
        .await
        .map_err(last_admin)?;
    if let Some(disabled) = disabled {
        audit(me.id, id, if disabled { "disable" } else { "enable" });
    }
    if let Some(is_admin) = is_admin {
        audit(
            me.id,
            id,
            if is_admin {
                "make_admin"
            } else {
                "remove_admin"
            },
        );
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
    s.store.delete_user(id).await.map_err(last_admin)?;
    s.rules.invalidate(id);
    s.refresh_network_policy().await?;
    audit(me.id, id, "delete");
    Ok(StatusCode::NO_CONTENT)
}

/// Give an account a new random password and sign it out everywhere.
#[utoipa::path(post, path = "/api/v1/admin/users/{id}/reset-password", tag = "admin",
    params(("id" = i64, Path)),
    responses((status = 200, body = PasswordReset), (status = 404, body = ErrorBody)))]
pub async fn reset_password(
    State(s): State<AppState>,
    Admin(me): Admin,
    Path(id): Path<i64>,
) -> ApiResult<Json<PasswordReset>> {
    s.store.user(id).await?;
    let password = crate::auth::random_secret(12);
    let hash = hash_password(password.clone()).await?;
    s.store.set_password_hash(id, &hash).await?;
    // Your own reset keeps this session; anyone else is signed out.
    let keep = (id == me.id).then_some(me.session_id);
    s.store.delete_sessions(id, keep).await?;
    // Devices that knew the old password aren't vouched for any more.
    s.store.forget_devices(id, None).await?;
    audit(me.id, id, "reset_password");
    Ok(Json(PasswordReset { password }))
}

/// Empty the image proxy's disk cache.
#[utoipa::path(post, path = "/api/v1/admin/image-cache/clear", tag = "admin",
    responses((status = 200, body = CacheCleared), (status = 403, body = ErrorBody)))]
pub async fn clear_image_cache(
    State(s): State<AppState>,
    Admin(me): Admin,
) -> ApiResult<Json<CacheCleared>> {
    let freed_bytes = s.image_cache.clear().await;
    tracing::info!(admin = me.id, freed_bytes, "image cache emptied");
    Ok(Json(CacheCleared { freed_bytes }))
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
    let code = crate::auth::random_secret(16);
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
