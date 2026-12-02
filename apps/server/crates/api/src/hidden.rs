//! Hidden feeds (ADR 0018): unlocking them for a session, locking them
//! again, the password that unlocks them, and the checks other routes use
//! to keep hidden feeds out of a locked session's answers.
//!
//! Unlocking is per session and lasts while the session is used: ten
//! minutes after its last request (`lumen_store::HIDDEN_IDLE_SECS`), on
//! `POST /account/hidden/lock`, or when the session ends. Wrong passwords
//! count against the sign-in limits.

use axum::{Json, extract::State, http::StatusCode};
use chrono::{DateTime, Utc};
use lumen_store::StoreError;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::{
    AppState,
    auth::{CurrentUser, check_password, hash_password, verify_password},
    error::{ApiError, ApiResult, ErrorBody},
    events::Event,
    limits::ClientAddr,
};

/// Whether this session sees hidden feeds.
#[derive(Debug, Serialize, ToSchema)]
pub struct HiddenStatus {
    /// Hidden feeds are unlocked for this session.
    pub unlocked: bool,
    /// When they lock by themselves unless the session is used before.
    pub expires_at: Option<DateTime<Utc>>,
    /// Hidden feeds have a password of their own (otherwise the account
    /// password unlocks them).
    pub separate_password: bool,
    /// How long they stay unlocked without a request, in seconds.
    pub idle_secs: i32,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct HiddenUnlock {
    /// The separate password for hidden feeds, else the account password.
    pub password: String,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct HiddenPasswordChange {
    /// The password that unlocks hidden feeds now (the separate one, else
    /// the account password).
    pub current: String,
    /// The new separate password (at least 10 characters); `null` removes
    /// it, so the account password unlocks hidden feeds again.
    pub new: Option<String>,
}

/// 403 `hidden_locked`: the request needs hidden feeds unlocked.
pub fn locked_error() -> ApiError {
    ApiError::new(
        StatusCode::FORBIDDEN,
        "hidden_locked",
        "unlock hidden feeds first",
    )
}

/// Fails with [`locked_error`] unless the session unlocked hidden feeds.
pub fn require_unlocked(me: &CurrentUser) -> ApiResult<()> {
    if me.hidden_unlocked {
        Ok(())
    } else {
        Err(locked_error())
    }
}

/// Fails with 404 unless every one of the subscriptions is the user's and,
/// while the session is locked, none is hidden. A hidden one answers
/// exactly as someone else's (or a missing one) does, and before anything
/// else in the request is checked, so a locked session can't tell its
/// hidden subscriptions from ids that aren't its own.
pub async fn ensure_subscriptions_visible(
    s: &AppState,
    me: &CurrentUser,
    ids: &[i64],
) -> ApiResult<()> {
    if ids.is_empty() {
        return Ok(());
    }
    // All of them the user's (`NotFound` otherwise).
    s.store.subscription_feed_ids(me.id, ids).await?;
    if me.hidden_unlocked {
        return Ok(());
    }
    let hidden = s.store.hidden_subscription_ids(me.id).await?;
    if ids.iter().any(|id| hidden.contains(id)) {
        return Err(ApiError::not_found());
    }
    Ok(())
}

/// Whether folder `id` is out of this session's sight: not the user's, or
/// hidden while the session is locked.
async fn folder_out_of_sight(s: &AppState, me: &CurrentUser, id: i64) -> ApiResult<bool> {
    if s.store.folder_category(me.id, Some(id)).await?.is_none() {
        return Ok(true);
    }
    Ok(!me.hidden_unlocked && s.store.hidden_folder_ids(me.id).await?.contains(&id))
}

/// Fails with 404 unless the folder (named in the path) is the user's and,
/// while the session is locked, not hidden: a hidden folder answers as
/// someone else's does, before anything else in the request is checked.
pub async fn ensure_folder_visible(
    s: &AppState,
    me: &CurrentUser,
    folder_id: Option<i64>,
) -> ApiResult<()> {
    match folder_id {
        Some(id) if folder_out_of_sight(s, me, id).await? => Err(ApiError::not_found()),
        _ => Ok(()),
    }
}

/// Fails as the store does for a folder that isn't the user's (422
/// "unknown folder") when a folder a request names as a place (a parent, a
/// destination) isn't theirs or, while the session is locked, is hidden.
/// Checked before anything else in the request, so a locked session can't
/// tell its hidden folders from ids that aren't its own.
pub async fn ensure_folder_ref_visible(
    s: &AppState,
    me: &CurrentUser,
    folder_id: Option<i64>,
) -> ApiResult<()> {
    match folder_id {
        Some(id) if folder_out_of_sight(s, me, id).await? => {
            Err(StoreError::Invalid("unknown folder".into()).into())
        }
        _ => Ok(()),
    }
}

/// Fails with 404 when the session is locked and the entry belongs to a
/// hidden feed.
pub async fn ensure_entry_visible(s: &AppState, me: &CurrentUser, entry_id: i64) -> ApiResult<()> {
    if !me.hidden_unlocked && s.store.entry_in_hidden_feed(me.id, entry_id).await? {
        return Err(ApiError::not_found());
    }
    Ok(())
}

/// Of `ids`, the entries in the user's hidden feeds, for an event about them
/// ([`crate::events::Events::send_entries`]): none when the session is
/// locked, as it can't reach them. When that can't be read, all of them, so
/// locked sessions hear nothing.
pub async fn hidden_entries(s: &AppState, me: &CurrentUser, ids: &[i64]) -> Vec<i64> {
    if !me.hidden_unlocked || ids.is_empty() {
        return Vec::new();
    }
    match s.store.hidden_entry_ids(me.id, ids).await {
        Ok(hidden) => hidden,
        Err(e) => {
            tracing::warn!(error = %e, "checking entries for hidden feeds failed");
            ids.to_vec()
        }
    }
}

async fn status(s: &AppState, me: &CurrentUser) -> ApiResult<HiddenStatus> {
    let expires_at = s.store.hidden_unlocked_until(me.session_id).await?;
    Ok(HiddenStatus {
        unlocked: expires_at.is_some(),
        expires_at,
        separate_password: s.store.hidden_password_hash(me.id).await?.is_some(),
        idle_secs: lumen_store::HIDDEN_IDLE_SECS,
    })
}

/// Checks the password that unlocks hidden feeds (the separate one, else
/// the account's), counting a wrong one against its own limits (not the
/// sign-in ones, which a sign-in with the account password resets).
async fn check_unlock_password(
    s: &AppState,
    me: &CurrentUser,
    addr: &str,
    password: String,
) -> ApiResult<()> {
    let wrong = || {
        ApiError::new(
            StatusCode::UNAUTHORIZED,
            "bad_credentials",
            "that password is wrong",
        )
    };
    if password.len() > 1024 {
        return Err(wrong());
    }
    let attempt = s.limits.begin_unlock(me.id, addr)?;
    let hash = match s.store.hidden_password_hash(me.id).await? {
        Some(hash) => hash,
        None => s.store.password_hash(me.id).await?,
    };
    if !verify_password(password, hash).await {
        return Err(wrong());
    }
    attempt.succeeded();
    Ok(())
}

/// Whether hidden feeds are unlocked for this session.
#[utoipa::path(get, path = "/api/v1/account/hidden", tag = "account",
    responses((status = 200, body = HiddenStatus)))]
pub async fn hidden_status(
    State(s): State<AppState>,
    me: CurrentUser,
) -> ApiResult<Json<HiddenStatus>> {
    Ok(Json(status(&s, &me).await?))
}

/// Unlock hidden feeds for this session.
///
/// With the separate password for hidden feeds when one is set, else the
/// account password. They stay unlocked until `POST
/// /api/v1/account/hidden/lock`, sign-out, or ten minutes without a
/// request. Wrong passwords count against the sign-in limits.
#[utoipa::path(post, path = "/api/v1/account/hidden/unlock", tag = "account",
    request_body = HiddenUnlock,
    responses((status = 200, body = HiddenStatus), (status = 401, body = ErrorBody),
        (status = 429, body = ErrorBody)))]
pub async fn unlock_hidden(
    State(s): State<AppState>,
    me: CurrentUser,
    ClientAddr(addr): ClientAddr,
    Json(body): Json<HiddenUnlock>,
) -> ApiResult<Json<HiddenStatus>> {
    check_unlock_password(&s, &me, &addr, body.password).await?;
    s.store.unlock_hidden(me.session_id).await?;
    s.events.send(me.id, Event::HiddenChanged);
    Ok(Json(status(&s, &me).await?))
}

/// Lock hidden feeds again for this session.
#[utoipa::path(post, path = "/api/v1/account/hidden/lock", tag = "account",
    responses((status = 204)))]
pub async fn lock_hidden(State(s): State<AppState>, me: CurrentUser) -> ApiResult<StatusCode> {
    s.store.lock_hidden(me.session_id).await?;
    s.events.send(me.id, Event::HiddenChanged);
    Ok(StatusCode::NO_CONTENT)
}

/// Set, change or remove the separate password for hidden feeds.
///
/// Needs the password that unlocks them now. Without a separate password
/// the account password unlocks hidden feeds. Hidden feeds lock in every
/// other session.
#[utoipa::path(put, path = "/api/v1/account/hidden/password", tag = "account",
    request_body = HiddenPasswordChange,
    responses((status = 200, body = HiddenStatus), (status = 401, body = ErrorBody),
        (status = 422, body = ErrorBody), (status = 429, body = ErrorBody)))]
pub async fn set_hidden_password(
    State(s): State<AppState>,
    me: CurrentUser,
    ClientAddr(addr): ClientAddr,
    Json(body): Json<HiddenPasswordChange>,
) -> ApiResult<Json<HiddenStatus>> {
    if let Some(new) = &body.new {
        check_password(new)?;
    }
    check_unlock_password(&s, &me, &addr, body.current).await?;
    let hash = match body.new {
        Some(new) => Some(hash_password(new).await?),
        None => None,
    };
    s.store
        .set_hidden_password_hash(me.id, hash.as_deref())
        .await?;
    s.store.lock_hidden_elsewhere(me.id, me.session_id).await?;
    s.events.send(me.id, Event::HiddenChanged);
    tracing::info!(user = me.id, "hidden feeds password changed");
    Ok(Json(status(&s, &me).await?))
}
