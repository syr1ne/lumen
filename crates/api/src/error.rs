use axum::{
    Json,
    http::StatusCode,
    response::{IntoResponse, Response},
};
use lumen_core::EngineError;
use lumen_db::DbError;
use serde::Serialize;
use utoipa::ToSchema;

/// JSON error body: `{ "error": "not_found", "message": "…" }`.
#[derive(Debug, Serialize, ToSchema)]
pub struct ErrorBody {
    pub error: &'static str,
    pub message: String,
}

#[derive(Debug)]
pub struct ApiError {
    status: StatusCode,
    code: &'static str,
    message: String,
}

impl ApiError {
    pub fn new(status: StatusCode, code: &'static str, message: impl Into<String>) -> Self {
        Self {
            status,
            code,
            message: message.into(),
        }
    }
    pub fn bad_request(message: impl Into<String>) -> Self {
        Self::new(StatusCode::BAD_REQUEST, "bad_request", message)
    }
    /// A failure on our side: the details go to the log, not to the client.
    pub fn internal(detail: String) -> Self {
        tracing::error!(%detail, "internal error");
        Self::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            "internal",
            "something went wrong on the server; the details are in its log",
        )
    }
    pub fn not_found() -> Self {
        Self::new(StatusCode::NOT_FOUND, "not_found", "not found")
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        if self.status.is_server_error() {
            tracing::error!(code = self.code, message = %self.message, "request failed");
        }
        (
            self.status,
            Json(ErrorBody {
                error: self.code,
                message: self.message,
            }),
        )
            .into_response()
    }
}

impl From<DbError> for ApiError {
    fn from(e: DbError) -> Self {
        match e {
            DbError::NotFound => Self::not_found(),
            DbError::Conflict(m) => Self::new(StatusCode::CONFLICT, "conflict", m),
            DbError::Invalid(m) => Self::new(StatusCode::UNPROCESSABLE_ENTITY, "invalid", m),
            other => Self::internal(other.to_string()),
        }
    }
}

impl From<EngineError> for ApiError {
    fn from(e: EngineError) -> Self {
        match e {
            EngineError::Db(d) => d.into(),
            // Upstream feed problems are the caller's input, not our failure.
            EngineError::Fetch(f) => {
                Self::new(StatusCode::BAD_GATEWAY, "fetch_failed", f.to_string())
            }
            EngineError::Parse(p) => Self::new(
                StatusCode::UNPROCESSABLE_ENTITY,
                "not_a_feed",
                p.to_string(),
            ),
            EngineError::Opml(o) => Self::new(
                StatusCode::UNPROCESSABLE_ENTITY,
                "invalid_opml",
                o.to_string(),
            ),
            EngineError::Proxy(p) => {
                use lumen_core::proxy::ProxyError;
                let status = match p {
                    ProxyError::BadUrl => StatusCode::BAD_REQUEST,
                    ProxyError::NotAnImage => StatusCode::UNSUPPORTED_MEDIA_TYPE,
                    ProxyError::Upstream => StatusCode::BAD_GATEWAY,
                };
                Self::new(status, "proxy_failed", p.to_string())
            }
            EngineError::Invalid(m) => Self::new(StatusCode::UNPROCESSABLE_ENTITY, "invalid", m),
            EngineError::Unauthorized => Self::new(
                StatusCode::UNAUTHORIZED,
                "unauthorized",
                "wrong or missing credentials",
            ),
            EngineError::Forbidden(m) => Self::new(StatusCode::FORBIDDEN, "forbidden", m),
            EngineError::Other(o) => Self::internal(format!("{o:#}")),
        }
    }
}

pub type ApiResult<T> = Result<T, ApiError>;
