//! The assembled app: security headers, the web client fallback, and the
//! committed OpenAPI document.

use std::sync::Arc;

use axum::{
    body::Body,
    http::{Request, StatusCode, header},
};
use http_body_util::BodyExt;
use lumen_api::{ApiConfig, AppState, events::Events};
use lumen_core::{FetchSettings, Fetcher, Guard, PrivateNetworks};
use lumen_server::serve::{WEB_CSP, app};
use lumen_store::Store;
use tokio::sync::Notify;
use tower::ServiceExt;

fn state(pool: sqlx::PgPool) -> AppState {
    let guard = Guard::new(PrivateNetworks::Block, [""; 0]);
    AppState::new(
        Store::from_pool(pool),
        ApiConfig::default(),
        Fetcher::new(&FetchSettings::default(), guard.clone()).unwrap(),
        guard,
        Events::default(),
        Arc::new(Notify::new()),
    )
}

#[test]
fn committed_openapi_is_current() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../openapi.json");
    let committed = std::fs::read_to_string(path).expect("apps/server/openapi.json exists");
    assert!(
        committed == lumen_api::openapi_json(),
        "apps/server/openapi.json is stale: run `cargo run -p lumen-server -- openapi > openapi.json` in apps/server"
    );
}

#[sqlx::test(migrator = "lumen_store::MIGRATOR")]
async fn headers_and_web_fallback(pool: sqlx::PgPool) {
    let dir = std::env::temp_dir().join(format!("lumen-web-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("index.html"),
        "<!doctype html><title>Lumen</title>",
    )
    .unwrap();
    let app = app(state(pool), Some(&dir));

    let api = app
        .clone()
        .oneshot(Request::get("/api/v1/meta").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(api.status(), StatusCode::OK);
    assert_eq!(api.headers()[header::CACHE_CONTROL], "no-store");
    assert_eq!(api.headers()[header::X_CONTENT_TYPE_OPTIONS], "nosniff");

    // A client-side route gets the app shell with the strict CSP.
    let page = app
        .clone()
        .oneshot(Request::get("/timeline/all").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(page.status(), StatusCode::OK);
    assert_eq!(page.headers()[header::CONTENT_SECURITY_POLICY], WEB_CSP);
    assert_eq!(page.headers()["x-frame-options"], "DENY");
    let body = page.into_body().collect().await.unwrap().to_bytes();
    assert!(String::from_utf8_lossy(&body).contains("<title>Lumen</title>"));

    // Unknown API paths are API 404s, not the app shell.
    let missing = app
        .oneshot(Request::get("/api/v1/nope").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_ne!(missing.status(), StatusCode::OK);
    std::fs::remove_dir_all(&dir).ok();
}
