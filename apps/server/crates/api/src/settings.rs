//! Server-wide settings an admin changes at runtime.

use axum::{Json, extract::State};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::{
    AppState,
    auth::Admin,
    error::{ApiError, ApiResult},
};

const KEY: &str = "server";

/// Who may create an account. The very first account can always be created
/// (it becomes the admin).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum Registration {
    Open,
    InviteOnly,
    Closed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(default)]
pub struct ServerSettings {
    pub registration: Registration,
    /// Most subscriptions one account may have; 0 means no limit.
    pub max_feeds_per_user: u32,
}

impl Default for ServerSettings {
    fn default() -> Self {
        Self {
            registration: Registration::InviteOnly,
            max_feeds_per_user: 2000,
        }
    }
}

impl ServerSettings {
    pub async fn load(s: &AppState) -> ApiResult<Self> {
        Ok(s.store.server_setting(KEY).await?.unwrap_or_default())
    }
}

#[utoipa::path(get, path = "/api/v1/admin/settings", tag = "admin",
    responses((status = 200, body = ServerSettings)))]
pub async fn get_settings(State(s): State<AppState>, _: Admin) -> ApiResult<Json<ServerSettings>> {
    Ok(Json(ServerSettings::load(&s).await?))
}

#[utoipa::path(put, path = "/api/v1/admin/settings", tag = "admin", request_body = ServerSettings,
    responses((status = 200, body = ServerSettings), (status = 422, body = crate::error::ErrorBody)))]
pub async fn put_settings(
    State(s): State<AppState>,
    _: Admin,
    Json(settings): Json<ServerSettings>,
) -> ApiResult<Json<ServerSettings>> {
    if settings.max_feeds_per_user > 1_000_000 {
        return Err(ApiError::invalid("max_feeds_per_user is too large"));
    }
    s.store.set_server_setting(KEY, &settings).await?;
    Ok(Json(settings))
}
