//! Forwarded headers count only from a trusted proxy: a client connecting
//! directly can't pick its own rate-limit address with `X-Forwarded-For`
//! (`DATABASE_URL`; each test gets its own database).

use std::{net::SocketAddr, sync::Arc};

use axum::{
    Router,
    body::Body,
    extract::ConnectInfo,
    http::{Request, StatusCode, header},
};
use lumen_api::{ApiConfig, AppState, events::Events, router};
use lumen_core::{FetchSettings, Fetcher, Guard, PrivateNetworks};
use lumen_store::Store;
use serde_json::json;
use tokio::sync::Notify;
use tower::ServiceExt;

fn app(pool: sqlx::PgPool) -> Router {
    let store = Store::from_pool(pool);
    let guard = Guard::new(PrivateNetworks::Block, ["127.0.0.1"]);
    let fetcher = Fetcher::new(&FetchSettings::default(), guard.clone()).unwrap();
    let config = ApiConfig {
        trust_proxy: true,
        ..ApiConfig::default()
    };
    router(AppState::new(
        store,
        config,
        fetcher,
        guard,
        Events::default(),
        Arc::new(Notify::new()),
    ))
}

/// A wrong sign-in from `peer` (the connecting socket), claiming `forwarded`.
async fn guess(app: &Router, peer: &str, forwarded: &str) -> StatusCode {
    let mut req = Request::builder()
        .method("POST")
        .uri("/api/v1/auth/login")
        .header("sec-fetch-site", "same-origin")
        .header("x-forwarded-for", forwarded)
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(
            json!({ "username": "nobody", "password": "wrong guess" }).to_string(),
        ))
        .unwrap();
    req.extensions_mut()
        .insert(ConnectInfo(peer.parse::<SocketAddr>().unwrap()));
    app.clone().oneshot(req).await.unwrap().status()
}

#[sqlx::test(migrator = "lumen_store::MIGRATOR")]
async fn forwarded_for_counts_only_from_a_trusted_proxy(pool: sqlx::PgPool) {
    let app = app(pool);
    // Through the proxy (a container network address), each client is its
    // own address: six different clients aren't limited together.
    for i in 0..6 {
        let status = guess(&app, "172.17.0.1:5000", &format!("198.51.100.{i}")).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "client {i}");
    }
    // Directly from the internet, a made-up X-Forwarded-For is ignored: the
    // fifth wrong guess from that socket address is the last one allowed.
    for i in 0..5 {
        let status = guess(&app, "8.8.8.8:5000", &format!("203.0.113.{i}")).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "guess {i}");
    }
    let status = guess(&app, "8.8.8.8:5000", "203.0.113.99").await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
}
