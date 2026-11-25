//! Rules ("actions") and notifications.

use axum::{
    Json,
    extract::{Path, Query, State},
    http::{StatusCode, header},
    response::IntoResponse,
};
use lumen_db::rules::{Notification, Rule, RuleInput};
use lumen_types::{RuleRunResult, RuleTestResult};
use serde::Deserialize;
use utoipa::IntoParams;

use crate::{AppState, auth::CurrentUser, error::ApiResult, error::ErrorBody};

/// All rules, in the order they run.
#[utoipa::path(get, path = "/api/rules", tag = "rules", responses((status = 200, body = Vec<Rule>)))]
pub async fn list_rules(State(s): State<AppState>, u: CurrentUser) -> ApiResult<Json<Vec<Rule>>> {
    Ok(Json(s.engine.db().rules(u.id).await?))
}

#[utoipa::path(post, path = "/api/rules", tag = "rules", request_body = RuleInput,
    responses((status = 201, body = Rule), (status = 422, body = ErrorBody)))]
pub async fn create_rule(
    State(s): State<AppState>,
    u: CurrentUser,
    Json(r): Json<RuleInput>,
) -> ApiResult<(StatusCode, Json<Rule>)> {
    Ok((
        StatusCode::CREATED,
        Json(s.engine.create_rule(u.id, &r).await?),
    ))
}

#[utoipa::path(get, path = "/api/rules/{id}", tag = "rules", params(("id" = i64, Path)),
    responses((status = 200, body = Rule), (status = 404, body = ErrorBody)))]
pub async fn get_rule(
    State(s): State<AppState>,
    u: CurrentUser,
    Path(id): Path<i64>,
) -> ApiResult<Json<Rule>> {
    u.owns(&s, "actions", id).await?;
    Ok(Json(s.engine.db().rule(id).await?))
}

/// Replace a rule. Send the `updated_at` you loaded: if the rule changed
/// since (e.g. on another device), the answer is 409 and nothing is saved.
#[utoipa::path(put, path = "/api/rules/{id}", tag = "rules", params(("id" = i64, Path)), request_body = RuleInput,
    responses((status = 200, body = Rule), (status = 404, body = ErrorBody), (status = 409, body = ErrorBody), (status = 422, body = ErrorBody)))]
pub async fn update_rule(
    State(s): State<AppState>,
    u: CurrentUser,
    Path(id): Path<i64>,
    Json(r): Json<RuleInput>,
) -> ApiResult<Json<Rule>> {
    Ok(Json(s.engine.update_rule(u.id, id, &r).await?))
}

#[utoipa::path(delete, path = "/api/rules/{id}", tag = "rules", params(("id" = i64, Path)),
    responses((status = 204), (status = 404, body = ErrorBody)))]
pub async fn delete_rule(
    State(s): State<AppState>,
    u: CurrentUser,
    Path(id): Path<i64>,
) -> ApiResult<StatusCode> {
    s.engine.delete_rule(u.id, id).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Which of the most recent 500 entries a rule (saved or not) would match.
#[utoipa::path(post, path = "/api/rules/test", tag = "rules", request_body = RuleInput,
    responses((status = 200, body = RuleTestResult), (status = 422, body = ErrorBody)))]
pub async fn test_rule(
    State(s): State<AppState>,
    u: CurrentUser,
    Json(r): Json<RuleInput>,
) -> ApiResult<Json<RuleTestResult>> {
    Ok(Json(s.engine.test_rule(u.id, &r).await?))
}

/// Apply a rule's state changes to the most recent 5,000 entries.
#[utoipa::path(post, path = "/api/rules/{id}/run", tag = "rules", params(("id" = i64, Path)),
    responses((status = 200, body = RuleRunResult), (status = 404, body = ErrorBody)))]
pub async fn run_rule(
    State(s): State<AppState>,
    u: CurrentUser,
    Path(id): Path<i64>,
) -> ApiResult<Json<RuleRunResult>> {
    Ok(Json(s.engine.run_rule(u.id, id).await?))
}

/// Every rule as importable JSON (no ids or versions).
#[utoipa::path(get, path = "/api/rules/export", tag = "rules",
    responses((status = 200, body = Vec<RuleInput>)))]
pub async fn export_rules(
    State(s): State<AppState>,
    u: CurrentUser,
) -> ApiResult<impl IntoResponse> {
    let rules: Vec<RuleInput> = s
        .engine
        .db()
        .rules(u.id)
        .await?
        .iter()
        .map(|r| RuleInput {
            sort_order: None,
            updated_at: None,
            ..RuleInput::from(r)
        })
        .collect();
    Ok((
        [(
            header::CONTENT_DISPOSITION,
            "attachment; filename=\"lumen-rules.json\"",
        )],
        Json(rules),
    ))
}

#[derive(serde::Serialize, utoipa::ToSchema)]
pub struct Imported {
    imported: usize,
}

/// Add rules from an export. All are checked first; nothing is saved if one is invalid.
#[utoipa::path(post, path = "/api/rules/import", tag = "rules", request_body = Vec<RuleInput>,
    responses((status = 200, body = Imported), (status = 422, body = ErrorBody)))]
pub async fn import_rules(
    State(s): State<AppState>,
    u: CurrentUser,
    Json(rules): Json<Vec<RuleInput>>,
) -> ApiResult<Json<Imported>> {
    Ok(Json(Imported {
        imported: s.engine.import_rules(u.id, &rules).await?,
    }))
}

#[derive(Deserialize, IntoParams)]
pub struct NotificationParams {
    /// At most this many (default 50).
    limit: Option<i64>,
}

/// Recent notifications, newest first.
#[utoipa::path(get, path = "/api/notifications", tag = "rules", params(NotificationParams),
    responses((status = 200, body = Vec<Notification>)))]
pub async fn notifications(
    State(s): State<AppState>,
    u: CurrentUser,
    Query(p): Query<NotificationParams>,
) -> ApiResult<Json<Vec<Notification>>> {
    Ok(Json(
        s.engine
            .db()
            .notifications(u.id, p.limit.unwrap_or(50))
            .await?,
    ))
}

#[utoipa::path(post, path = "/api/notifications/read", tag = "rules", responses((status = 204)))]
pub async fn read_notifications(
    State(s): State<AppState>,
    u: CurrentUser,
) -> ApiResult<StatusCode> {
    s.engine.db().mark_notifications_read(u.id).await?;
    Ok(StatusCode::NO_CONTENT)
}

// ── Notification channels ───────────────────────────────────────────────────

use lumen_db::channels::{Channel, ChannelInput};

/// Channels (secrets are never returned; `has_secret` says one is stored).
#[utoipa::path(get, path = "/api/notification-channels", tag = "rules", responses((status = 200, body = Vec<Channel>)))]
pub async fn list_channels(
    State(s): State<AppState>,
    u: CurrentUser,
) -> ApiResult<Json<Vec<Channel>>> {
    Ok(Json(s.engine.db().channels(u.id).await?))
}

#[utoipa::path(post, path = "/api/notification-channels", tag = "rules", request_body = ChannelInput,
    responses((status = 201, body = Channel), (status = 422, body = ErrorBody)))]
pub async fn create_channel(
    State(s): State<AppState>,
    u: CurrentUser,
    Json(c): Json<ChannelInput>,
) -> ApiResult<(StatusCode, Json<Channel>)> {
    Ok((
        StatusCode::CREATED,
        Json(s.engine.create_channel(u.id, &c).await?),
    ))
}

/// Update a channel. Omit `secret` to keep the stored one; `""` removes it.
#[utoipa::path(put, path = "/api/notification-channels/{id}", tag = "rules", params(("id" = i64, Path)), request_body = ChannelInput,
    responses((status = 200, body = Channel), (status = 404, body = ErrorBody), (status = 422, body = ErrorBody)))]
pub async fn update_channel(
    State(s): State<AppState>,
    u: CurrentUser,
    Path(id): Path<i64>,
    Json(c): Json<ChannelInput>,
) -> ApiResult<Json<Channel>> {
    Ok(Json(s.engine.update_channel(u.id, id, &c).await?))
}

#[utoipa::path(delete, path = "/api/notification-channels/{id}", tag = "rules", params(("id" = i64, Path)),
    responses((status = 204), (status = 404, body = ErrorBody)))]
pub async fn delete_channel(
    State(s): State<AppState>,
    u: CurrentUser,
    Path(id): Path<i64>,
) -> ApiResult<StatusCode> {
    u.owns(&s, "notification_channels", id).await?;
    s.engine.db().delete_channel(id).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Send a test notification; 422 with the reason if it fails.
#[utoipa::path(post, path = "/api/notification-channels/{id}/test", tag = "rules", params(("id" = i64, Path)),
    responses((status = 204), (status = 404, body = ErrorBody), (status = 422, body = ErrorBody)))]
pub async fn test_channel(
    State(s): State<AppState>,
    u: CurrentUser,
    Path(id): Path<i64>,
) -> ApiResult<StatusCode> {
    u.owns(&s, "notification_channels", id).await?;
    s.engine.test_channel(id).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(serde::Serialize, utoipa::ToSchema)]
pub struct VapidKey {
    /// `applicationServerKey` for `PushManager.subscribe`.
    public_key: String,
}

#[utoipa::path(get, path = "/api/notification-channels/vapid", tag = "rules", responses((status = 200, body = VapidKey)))]
pub async fn vapid_key(State(s): State<AppState>) -> ApiResult<Json<VapidKey>> {
    Ok(Json(VapidKey {
        public_key: s.engine.vapid().await?.public_b64(),
    }))
}
