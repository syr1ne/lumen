//! Integrations: settings, saving entries, custom integrations, export/import.

use axum::{
    Json,
    extract::{Path, Query, State},
    http::{StatusCode, header},
    response::IntoResponse,
};
use lumen_db::integrations::{CustomIntegration, CustomIntegrationInput};
use lumen_types::{
    IntegrationInput, IntegrationState, IntegrationsExport, RenderedRequest, SaveRequest,
    SaveResult,
};
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};

use crate::{
    AppState,
    error::{ApiResult, ErrorBody},
};

/// Built-in integrations and their settings (secrets are only flagged).
#[utoipa::path(get, path = "/api/integrations", tag = "integrations", responses((status = 200, body = Vec<IntegrationState>)))]
pub async fn list(State(s): State<AppState>) -> ApiResult<Json<Vec<IntegrationState>>> {
    Ok(Json(s.engine.integration_states().await?))
}

#[utoipa::path(put, path = "/api/integrations/{kind}", tag = "integrations", params(("kind" = String, Path)), request_body = IntegrationInput,
    responses((status = 200, body = IntegrationState), (status = 422, body = ErrorBody)))]
pub async fn save(
    State(s): State<AppState>,
    Path(kind): Path<String>,
    Json(i): Json<IntegrationInput>,
) -> ApiResult<Json<IntegrationState>> {
    Ok(Json(s.engine.save_integration(&kind, &i).await?))
}

/// Send an entry to a built-in integration.
#[utoipa::path(post, path = "/api/entries/{id}/save/{kind}", tag = "integrations",
    params(("id" = i64, Path), ("kind" = String, Path)), request_body = SaveRequest,
    responses((status = 200, body = SaveResult), (status = 404, body = ErrorBody), (status = 422, body = ErrorBody)))]
pub async fn save_entry(
    State(s): State<AppState>,
    Path((id, kind)): Path<(i64, String)>,
    body: Option<Json<SaveRequest>>,
) -> ApiResult<Json<SaveResult>> {
    let sel = body.and_then(|b| b.0.selection);
    Ok(Json(s.engine.save_to(&kind, id, sel).await?))
}

#[derive(Deserialize, ToSchema)]
pub struct NotionToken {
    /// A token not saved yet (optional; otherwise the stored one is used).
    #[serde(default)]
    token: Option<String>,
}

#[derive(Serialize, ToSchema)]
pub struct NamedItem {
    id: String,
    name: String,
}

/// Databases the Notion integration can access.
#[utoipa::path(post, path = "/api/integrations/notion/databases", tag = "integrations", request_body = NotionToken,
    responses((status = 200, body = Vec<NamedItem>), (status = 422, body = ErrorBody)))]
pub async fn notion_databases(
    State(s): State<AppState>,
    Json(t): Json<NotionToken>,
) -> ApiResult<Json<Vec<NamedItem>>> {
    Ok(Json(
        s.engine
            .notion_databases(t.token)
            .await?
            .into_iter()
            .map(|(id, name)| NamedItem { id, name })
            .collect(),
    ))
}

/// A Notion database's properties (`name` = property name, `id` = its type).
#[utoipa::path(get, path = "/api/integrations/notion/databases/{id}/properties", tag = "integrations", params(("id" = String, Path)),
    responses((status = 200, body = Vec<NamedItem>), (status = 422, body = ErrorBody)))]
pub async fn notion_properties(
    State(s): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<Json<Vec<NamedItem>>> {
    Ok(Json(
        s.engine
            .notion_properties(&id)
            .await?
            .into_iter()
            .map(|(name, kind)| NamedItem { id: kind, name })
            .collect(),
    ))
}

// ── Custom ──────────────────────────────────────────────────────────────────

#[utoipa::path(get, path = "/api/integrations/custom", tag = "integrations", responses((status = 200, body = Vec<CustomIntegration>)))]
pub async fn list_custom(State(s): State<AppState>) -> ApiResult<Json<Vec<CustomIntegration>>> {
    Ok(Json(s.engine.db().custom_integrations().await?))
}

#[utoipa::path(post, path = "/api/integrations/custom", tag = "integrations", request_body = CustomIntegrationInput,
    responses((status = 201, body = CustomIntegration), (status = 422, body = ErrorBody)))]
pub async fn create_custom(
    State(s): State<AppState>,
    Json(c): Json<CustomIntegrationInput>,
) -> ApiResult<(StatusCode, Json<CustomIntegration>)> {
    lumen_core::Engine::validate_custom(&c)?;
    Ok((
        StatusCode::CREATED,
        Json(s.engine.db().create_custom_integration(&c).await?),
    ))
}

#[utoipa::path(put, path = "/api/integrations/custom/{id}", tag = "integrations", params(("id" = i64, Path)), request_body = CustomIntegrationInput,
    responses((status = 200, body = CustomIntegration), (status = 404, body = ErrorBody), (status = 422, body = ErrorBody)))]
pub async fn update_custom(
    State(s): State<AppState>,
    Path(id): Path<i64>,
    Json(c): Json<CustomIntegrationInput>,
) -> ApiResult<Json<CustomIntegration>> {
    lumen_core::Engine::validate_custom(&c)?;
    Ok(Json(s.engine.db().update_custom_integration(id, &c).await?))
}

#[utoipa::path(delete, path = "/api/integrations/custom/{id}", tag = "integrations", params(("id" = i64, Path)),
    responses((status = 204), (status = 404, body = ErrorBody)))]
pub async fn delete_custom(
    State(s): State<AppState>,
    Path(id): Path<i64>,
) -> ApiResult<StatusCode> {
    s.engine.db().delete_custom_integration(id).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize, ToSchema)]
pub struct PreviewRequest {
    integration: CustomIntegrationInput,
    entry_id: i64,
    #[serde(default)]
    selection: Option<String>,
}

/// Render a (possibly unsaved) custom integration against an entry.
#[utoipa::path(post, path = "/api/integrations/custom/preview", tag = "integrations", request_body = PreviewRequest,
    responses((status = 200, body = RenderedRequest), (status = 404, body = ErrorBody)))]
pub async fn preview_custom(
    State(s): State<AppState>,
    Json(p): Json<PreviewRequest>,
) -> ApiResult<Json<RenderedRequest>> {
    Ok(Json(
        s.engine
            .preview_custom(&p.integration, p.entry_id, p.selection)
            .await?,
    ))
}

/// Run a custom integration for an entry.
#[utoipa::path(post, path = "/api/entries/{id}/custom/{cid}", tag = "integrations",
    params(("id" = i64, Path), ("cid" = i64, Path)), request_body = SaveRequest,
    responses((status = 200, body = SaveResult), (status = 404, body = ErrorBody), (status = 422, body = ErrorBody)))]
pub async fn run_custom(
    State(s): State<AppState>,
    Path((id, cid)): Path<(i64, i64)>,
    body: Option<Json<SaveRequest>>,
) -> ApiResult<Json<SaveResult>> {
    let sel = body.and_then(|b| b.0.selection);
    Ok(Json(s.engine.run_custom(cid, id, sel).await?))
}

// ── Export / import ─────────────────────────────────────────────────────────

#[derive(Deserialize, IntoParams)]
pub struct ExportParams {
    /// Include tokens and passwords (decrypted) in the file.
    #[serde(default)]
    secrets: bool,
}

#[utoipa::path(get, path = "/api/integrations/export", tag = "integrations", params(ExportParams),
    responses((status = 200, body = IntegrationsExport)))]
pub async fn export(
    State(s): State<AppState>,
    Query(p): Query<ExportParams>,
) -> ApiResult<impl IntoResponse> {
    Ok((
        [(
            header::CONTENT_DISPOSITION,
            "attachment; filename=\"lumen-integrations.json\"",
        )],
        Json(s.engine.export_integrations(p.secrets).await?),
    ))
}

#[derive(Serialize, ToSchema)]
pub struct ImportedIntegrations {
    integrations: usize,
    custom: usize,
}

#[utoipa::path(post, path = "/api/integrations/import", tag = "integrations", request_body = IntegrationsExport,
    responses((status = 200, body = ImportedIntegrations), (status = 422, body = ErrorBody)))]
pub async fn import(
    State(s): State<AppState>,
    Json(x): Json<IntegrationsExport>,
) -> ApiResult<Json<ImportedIntegrations>> {
    let (integrations, custom) = s.engine.import_integrations(&x).await?;
    Ok(Json(ImportedIntegrations {
        integrations,
        custom,
    }))
}
