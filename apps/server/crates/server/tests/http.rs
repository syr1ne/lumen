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

/// The desktop app's YouTube page (`lumen_api::embed`): public, framable by
/// the app, passes the server's origin on as the referrer, and only for a
/// valid video id. The web client's fallback doesn't take its addresses.
#[sqlx::test(migrator = "lumen_store::MIGRATOR")]
async fn youtube_embed_page(pool: sqlx::PgPool) {
    let dir = std::env::temp_dir().join(format!("lumen-web-embed-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("index.html"),
        "<!doctype html><title>Lumen</title>",
    )
    .unwrap();
    let app = app(state(pool), Some(&dir));
    let get = |uri: &str| {
        let app = app.clone();
        let req = Request::get(uri).body(Body::empty()).unwrap();
        async move { app.oneshot(req).await.unwrap() }
    };

    // No cookie or token: still served.
    let page = get("/embed/youtube/aqz-KE-bpKQ?autoplay=1&start=42&list=PL1&x=%3Cscript%3E").await;
    assert_eq!(page.status(), StatusCode::OK);
    let h = page.headers().clone();
    assert_eq!(h[header::CONTENT_TYPE], "text/html; charset=utf-8");
    assert_eq!(
        h[header::CONTENT_SECURITY_POLICY],
        lumen_api::embed::CSP.as_str()
    );
    let csp = h[header::CONTENT_SECURITY_POLICY].to_str().unwrap();
    assert!(csp.contains("default-src 'none'"));
    assert!(csp.contains("frame-src https://www.youtube-nocookie.com;"));
    assert!(csp.contains(
        "frame-ancestors 'self' tauri://localhost http://tauri.localhost https://tauri.localhost"
    ));
    assert_eq!(
        h[header::REFERRER_POLICY],
        "strict-origin-when-cross-origin"
    );
    assert_eq!(h[header::X_CONTENT_TYPE_OPTIONS], "nosniff");
    assert_eq!(h[header::CACHE_CONTROL], "public, max-age=86400");
    // `frame-ancestors` decides who may frame it, not the app's `DENY`.
    assert!(h.get("x-frame-options").is_none());
    let body = page.into_body().collect().await.unwrap().to_bytes();
    let html = String::from_utf8_lossy(&body);
    assert!(html.contains(
        r#"src="https://www.youtube-nocookie.com/embed/aqz-KE-bpKQ?autoplay=1&amp;start=42""#
    ));
    assert!(!html.contains("script"));
    assert!(!html.contains("PL1"));

    let plain = get("/embed/youtube/aqz-KE-bpKQ").await;
    let body = plain.into_body().collect().await.unwrap().to_bytes();
    assert!(
        String::from_utf8_lossy(&body)
            .contains(r#"src="https://www.youtube-nocookie.com/embed/aqz-KE-bpKQ""#)
    );

    // A bad id is a 404, never the app shell.
    for bad in [
        "/embed/youtube/short",
        "/embed/youtube/aqz-KE-bpKQx",
        "/embed/youtube/aqz%22KE-bpKQ",
        "/embed/youtube/%3Cscript%3Eab",
    ] {
        let resp = get(bad).await;
        assert_eq!(resp.status(), StatusCode::NOT_FOUND, "{bad}");
        let body = resp.into_body().collect().await.unwrap().to_bytes();
        assert!(!String::from_utf8_lossy(&body).contains("Lumen"), "{bad}");
    }

    // The rest of the app keeps its headers.
    let shell = get("/timeline/all").await;
    assert_eq!(shell.headers()["x-frame-options"], "DENY");
    assert_eq!(shell.headers()[header::REFERRER_POLICY], "no-referrer");
    std::fs::remove_dir_all(&dir).ok();
}
