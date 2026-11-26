//! The HTTP API under `/api/v1`: Axum routes, accounts and tokens, SSE and the
//! OpenAPI document that `apps/server/openapi.json` is generated from.
//!
//! Phase 0 scaffold; filled in Phase 1.

/// The API version clients see in `GET /api/v1/meta`.
pub const API_VERSION: u32 = 1;

#[cfg(test)]
mod tests {
    #[test]
    fn api_version_starts_at_one() {
        assert_eq!(super::API_VERSION, 1);
    }
}
