//! Server information for clients, and the health check.

use axum::{Json, extract::State, http::StatusCode};
use serde::Serialize;
use utoipa::ToSchema;

use crate::{
    API_VERSION, AppState, MIN_CLIENT_VERSION,
    error::{ApiError, ApiResult},
    settings::{Registration, ServerSettings},
};

#[derive(Debug, Serialize, ToSchema)]
pub struct Meta {
    /// The API's major version; it is also the `/api/v<n>` prefix.
    pub api_version: u32,
    /// The server build.
    pub server_version: &'static str,
    /// Clients older than this should ask their user to update.
    pub min_client_version: &'static str,
    /// Who may create an account now.
    pub registration: Registration,
    /// True until the first account (the admin) exists.
    pub setup_required: bool,
    /// Optional features this server has enabled, e.g. `rsshub`.
    pub features: Vec<&'static str>,
}

#[utoipa::path(get, path = "/api/v1/meta", tag = "meta", responses((status = 200, body = Meta)))]
pub async fn meta(State(s): State<AppState>) -> ApiResult<Json<Meta>> {
    let setup_required = s.store.user_count().await? == 0;
    let registration = if setup_required {
        Registration::Open
    } else {
        ServerSettings::load(&s).await?.registration
    };
    let mut features = Vec::new();
    if s.config.rsshub.is_some() {
        features.push("rsshub");
    }
    Ok(Json(Meta {
        api_version: API_VERSION,
        server_version: env!("CARGO_PKG_VERSION"),
        min_client_version: MIN_CLIENT_VERSION,
        registration,
        setup_required,
        features,
    }))
}

#[derive(Debug, Serialize, ToSchema)]
pub struct Health {
    pub status: &'static str,
}

/// Liveness and database reachability, for load balancers and Docker.
#[utoipa::path(get, path = "/api/v1/health", tag = "meta",
    responses((status = 200, body = Health), (status = 503, body = crate::error::ErrorBody)))]
pub async fn health(State(s): State<AppState>) -> ApiResult<Json<Health>> {
    s.store.ping().await.map_err(|e| {
        tracing::warn!(error = %e, "health check: database unreachable");
        ApiError::new(
            StatusCode::SERVICE_UNAVAILABLE,
            "unavailable",
            "the database is unreachable",
        )
    })?;
    Ok(Json(Health { status: "ok" }))
}
