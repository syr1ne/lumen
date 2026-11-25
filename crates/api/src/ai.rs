//! AI: providers, settings and token use.

use axum::{
    Json,
    extract::{Path, Query, State},
    http::StatusCode,
};
use lumen_types::{
    AiProvider, AiProviderInput, AiSettings, AiSummary, EntryTranslation, ProviderTest,
    RankRequest, SummaryRequest, TranslateRequest, UsageRow,
};
use serde::Deserialize;
use utoipa::IntoParams;

use crate::{AppState, error::ApiResult, error::ErrorBody};

#[utoipa::path(get, path = "/api/settings/ai", tag = "ai", responses((status = 200, body = AiSettings)))]
pub async fn get_settings(State(s): State<AppState>) -> ApiResult<Json<AiSettings>> {
    Ok(Json(s.engine.ai_settings().await?))
}

/// Save AI settings. Changing the output language clears cached translations.
#[utoipa::path(put, path = "/api/settings/ai", tag = "ai", request_body = AiSettings,
    responses((status = 200, body = AiSettings), (status = 422, body = ErrorBody)))]
pub async fn put_settings(
    State(s): State<AppState>,
    Json(v): Json<AiSettings>,
) -> ApiResult<Json<AiSettings>> {
    Ok(Json(s.engine.save_ai_settings(v).await?))
}

/// Providers (keys are never returned; `has_key` says one is stored).
#[utoipa::path(get, path = "/api/ai/providers", tag = "ai", responses((status = 200, body = Vec<AiProvider>)))]
pub async fn list_providers(State(s): State<AppState>) -> ApiResult<Json<Vec<AiProvider>>> {
    Ok(Json(s.engine.db().ai_providers().await?))
}

/// Add a provider. The first one also becomes the chat model's provider.
#[utoipa::path(post, path = "/api/ai/providers", tag = "ai", request_body = AiProviderInput,
    responses((status = 201, body = AiProvider), (status = 422, body = ErrorBody)))]
pub async fn create_provider(
    State(s): State<AppState>,
    Json(p): Json<AiProviderInput>,
) -> ApiResult<(StatusCode, Json<AiProvider>)> {
    Ok((
        StatusCode::CREATED,
        Json(s.engine.create_ai_provider(&p).await?),
    ))
}

/// Update a provider. Omit `api_key` to keep the stored key; `""` removes it.
#[utoipa::path(put, path = "/api/ai/providers/{id}", tag = "ai", params(("id" = i64, Path)), request_body = AiProviderInput,
    responses((status = 200, body = AiProvider), (status = 404, body = ErrorBody), (status = 422, body = ErrorBody)))]
pub async fn update_provider(
    State(s): State<AppState>,
    Path(id): Path<i64>,
    Json(p): Json<AiProviderInput>,
) -> ApiResult<Json<AiProvider>> {
    Ok(Json(s.engine.update_ai_provider(id, &p).await?))
}

#[utoipa::path(delete, path = "/api/ai/providers/{id}", tag = "ai", params(("id" = i64, Path)),
    responses((status = 204), (status = 404, body = ErrorBody)))]
pub async fn delete_provider(
    State(s): State<AppState>,
    Path(id): Path<i64>,
) -> ApiResult<StatusCode> {
    s.engine.delete_ai_provider(id).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Check a provider by listing its models.
#[utoipa::path(post, path = "/api/ai/providers/{id}/test", tag = "ai", params(("id" = i64, Path)),
    responses((status = 200, body = ProviderTest), (status = 404, body = ErrorBody)))]
pub async fn test_provider(
    State(s): State<AppState>,
    Path(id): Path<i64>,
) -> ApiResult<Json<ProviderTest>> {
    Ok(Json(s.engine.test_ai_provider(id).await?))
}

#[derive(Deserialize, IntoParams)]
pub struct UsageQuery {
    /// How many days back (default 30).
    days: Option<i64>,
}

/// Token use per provider, model and task.
#[utoipa::path(get, path = "/api/ai/usage", tag = "ai", params(UsageQuery), responses((status = 200, body = Vec<UsageRow>)))]
pub async fn usage(
    State(s): State<AppState>,
    Query(q): Query<UsageQuery>,
) -> ApiResult<Json<Vec<UsageRow>>> {
    let days = q.days.unwrap_or(30).clamp(1, 3650);
    let since = lumen_db::now_ms() - days * 86_400_000;
    Ok(Json(s.engine.db().ai_usage(since).await?))
}

/// Summarise an entry in the output language (cached). With `auto`, answers
/// 204 unless a summary is cached or auto-summary is on for the entry.
#[utoipa::path(post, path = "/api/entries/{id}/summary", tag = "ai", params(("id" = i64, Path)), request_body = SummaryRequest,
    responses((status = 200, body = AiSummary), (status = 204), (status = 404, body = ErrorBody), (status = 422, body = ErrorBody)))]
pub async fn summarize(
    State(s): State<AppState>,
    Path(id): Path<i64>,
    Json(req): Json<SummaryRequest>,
) -> ApiResult<axum::response::Response> {
    use axum::response::IntoResponse;
    Ok(match s.engine.summarize_entry(id, &req, req.auto).await? {
        Some(sum) => Json(sum).into_response(),
        None => StatusCode::NO_CONTENT.into_response(),
    })
}

/// Translate entries: titles and descriptions (lists) or the whole article.
/// Entries already in the target language come back with `same_language`.
#[utoipa::path(post, path = "/api/ai/translate", tag = "ai", request_body = TranslateRequest,
    responses((status = 200, body = Vec<EntryTranslation>), (status = 422, body = ErrorBody)))]
pub async fn translate(
    State(s): State<AppState>,
    Json(req): Json<TranslateRequest>,
) -> ApiResult<Json<Vec<EntryTranslation>>> {
    Ok(Json(s.engine.translate_entries(&req, req.auto).await?))
}

/// Order entries by relevance to the user (most relevant first).
#[utoipa::path(post, path = "/api/ai/rank", tag = "ai", request_body = RankRequest,
    responses((status = 200, body = Vec<i64>), (status = 422, body = ErrorBody)))]
pub async fn rank(
    State(s): State<AppState>,
    Json(req): Json<RankRequest>,
) -> ApiResult<Json<Vec<i64>>> {
    Ok(Json(s.engine.rank_entries(&req.entry_ids).await?))
}
