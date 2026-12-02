//! Sign-in limits and known devices: strangers guessing a password from many
//! addresses lock the username for strangers, never for browsers and apps
//! that have signed in to the account before (`DATABASE_URL`; each test gets
//! its own database).

use std::sync::Arc;

use axum::{
    Router,
    body::Body,
    http::{Request, StatusCode, header},
};
use http_body_util::BodyExt;
use lumen_api::{ApiConfig, AppState, events::Events, router};
use lumen_core::{FetchSettings, Fetcher, Guard, PrivateNetworks};
use lumen_store::Store;
use serde_json::{Value, json};
use tokio::sync::Notify;
use tower::ServiceExt;

const PASSWORD: &str = "a long password";

struct Reply {
    status: StatusCode,
    set_cookies: Vec<String>,
    body: Value,
}

impl Reply {
    /// `name=value` of the Set-Cookie whose name starts with `prefix`.
    fn cookie(&self, prefix: &str) -> Option<String> {
        self.set_cookies
            .iter()
            .find(|c| c.starts_with(prefix))
            .map(|c| c.split(';').next().unwrap().to_owned())
    }
}

fn app(pool: sqlx::PgPool) -> (Router, Store) {
    let store = Store::from_pool(pool);
    let guard = Guard::new(PrivateNetworks::Block, ["127.0.0.1"]);
    let fetcher = Fetcher::new(&FetchSettings::default(), guard.clone()).unwrap();
    // Behind a proxy, so each request can come from its own address.
    let config = ApiConfig {
        trust_proxy: true,
        ..ApiConfig::default()
    };
    let state = AppState::new(
        store.clone(),
        config,
        fetcher,
        guard,
        Events::default(),
        Arc::new(Notify::new()),
    );
    (router(state), store)
}

async fn post(app: &Router, path: &str, from: &str, cookie: Option<&str>, body: Value) -> Reply {
    let mut req = Request::builder()
        .method("POST")
        .uri(path)
        .header("sec-fetch-site", "same-origin")
        .header("x-forwarded-for", from)
        .header(header::CONTENT_TYPE, "application/json");
    if let Some(c) = cookie {
        req = req.header(header::COOKIE, c);
    }
    let resp = app
        .clone()
        .oneshot(req.body(Body::from(body.to_string())).unwrap())
        .await
        .unwrap();
    let status = resp.status();
    let set_cookies = resp
        .headers()
        .get_all(header::SET_COOKIE)
        .iter()
        .map(|v| v.to_str().unwrap().to_owned())
        .collect();
    let bytes = resp.into_body().collect().await.unwrap().to_bytes();
    Reply {
        status,
        set_cookies,
        body: serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    }
}

async fn login(app: &Router, from: &str, cookie: Option<&str>, password: &str) -> Reply {
    post(
        app,
        "/api/v1/auth/login",
        from,
        cookie,
        json!({ "username": "owner", "password": password }),
    )
    .await
}

/// Thirty wrong guesses, each from its own address.
async fn attack(app: &Router, round: u32) {
    for i in 0..30 {
        let r = login(app, &format!("203.0.{round}.{i}"), None, "wrong guess").await;
        assert_eq!(r.status, StatusCode::UNAUTHORIZED, "guess {i}");
    }
}

#[sqlx::test(migrator = "lumen_store::MIGRATOR")]
async fn strangers_cannot_lock_out_a_known_browser(pool: sqlx::PgPool) {
    let (app, _) = app(pool);
    let signup = post(
        &app,
        "/api/v1/auth/signup",
        "192.0.2.1",
        None,
        json!({ "username": "owner", "password": PASSWORD }),
    )
    .await;
    assert_eq!(signup.status, StatusCode::OK, "{:?}", signup.body);
    // The browser that made the account is known to it.
    let device = signup
        .cookie("lumen_device_")
        .expect("a known-device cookie");
    let raw = signup
        .set_cookies
        .iter()
        .find(|c| c.starts_with("lumen_device_"))
        .unwrap();
    assert!(raw.contains("HttpOnly"), "{raw}");
    assert!(raw.contains("SameSite=Strict"), "{raw}");
    assert!(raw.contains("Path=/api/v1/auth"), "{raw}");

    attack(&app, 0).await;
    // Now strangers are stopped, even with the right password…
    let stranger = login(&app, "198.51.100.9", None, PASSWORD).await;
    assert_eq!(stranger.status, StatusCode::TOO_MANY_REQUESTS);
    // …but the owner's browser signs in, from anywhere.
    let owner = login(&app, "198.51.100.10", Some(&device), PASSWORD).await;
    assert_eq!(owner.status, StatusCode::OK, "{:?}", owner.body);
    assert!(owner.cookie("lumen_session=").is_some());
    // Its cookie is sent again, with a fresh age, and stays the same key.
    assert_eq!(
        owner.cookie("lumen_device_").as_deref(),
        Some(device.as_str())
    );
    // The owner signing in didn't reset the strangers' lock.
    let stranger = login(&app, "198.51.100.11", None, PASSWORD).await;
    assert_eq!(stranger.status, StatusCode::TOO_MANY_REQUESTS);
    // A made-up key is a stranger.
    let forged = login(
        &app,
        "198.51.100.12",
        Some("lumen_device_1=lmd_madeup"),
        PASSWORD,
    )
    .await;
    assert_eq!(forged.status, StatusCode::TOO_MANY_REQUESTS);
}

#[sqlx::test(migrator = "lumen_store::MIGRATOR")]
async fn apps_present_their_device_key(pool: sqlx::PgPool) {
    let (app, _) = app(pool);
    let signup = post(
        &app,
        "/api/v1/auth/signup",
        "192.0.2.1",
        None,
        json!({ "username": "owner", "password": PASSWORD, "device_name": "Laptop" }),
    )
    .await;
    assert_eq!(signup.status, StatusCode::OK);
    // Apps get the key in the answer, not a cookie.
    assert!(signup.set_cookies.is_empty());
    let key = signup.body["device_key"].as_str().unwrap().to_owned();
    assert!(key.starts_with("lmd_"));

    attack(&app, 1).await;
    let app_login = |key: Option<String>| {
        let app = app.clone();
        async move {
            post(
                &app,
                "/api/v1/auth/login",
                "198.51.100.20",
                None,
                json!({
                    "username": "OWNER",
                    "password": PASSWORD,
                    "device_name": "Laptop",
                    "device_key": key,
                }),
            )
            .await
        }
    };
    assert_eq!(app_login(None).await.status, StatusCode::TOO_MANY_REQUESTS);
    let ok = app_login(Some(key.clone())).await;
    assert_eq!(ok.status, StatusCode::OK, "{:?}", ok.body);
    assert_eq!(ok.body["device_key"], key.as_str());
}

#[sqlx::test(migrator = "lumen_store::MIGRATOR")]
async fn a_password_change_forgets_other_devices(pool: sqlx::PgPool) {
    let (app, _) = app(pool);
    let signup = post(
        &app,
        "/api/v1/auth/signup",
        "192.0.2.1",
        None,
        json!({ "username": "owner", "password": PASSWORD }),
    )
    .await;
    let browser = signup.cookie("lumen_device_").unwrap();
    let session = signup.cookie("lumen_session=").unwrap();
    // A second browser (say, a thief's who learned the password).
    let other = login(&app, "192.0.2.2", None, PASSWORD).await;
    let other_device = other.cookie("lumen_device_").unwrap();
    assert_ne!(other_device, browser);

    let change = post(
        &app,
        "/api/v1/account/password",
        "192.0.2.1",
        Some(&format!("{session}; {browser}")),
        json!({ "current": PASSWORD, "new": "another long password" }),
    )
    .await;
    assert_eq!(change.status, StatusCode::NO_CONTENT, "{:?}", change.body);

    attack(&app, 2).await;
    // The browser that changed it stays known; the other one doesn't.
    let mine = login(
        &app,
        "198.51.100.30",
        Some(&browser),
        "another long password",
    )
    .await;
    assert_eq!(mine.status, StatusCode::OK);
    let theirs = login(
        &app,
        "198.51.100.31",
        Some(&other_device),
        "another long password",
    )
    .await;
    assert_eq!(theirs.status, StatusCode::TOO_MANY_REQUESTS);
}
