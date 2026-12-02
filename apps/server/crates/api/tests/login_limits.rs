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
    app_at(pool, None)
}

/// [`app`], served at `public_url`.
fn app_at(pool: sqlx::PgPool, public_url: Option<&str>) -> (Router, Store) {
    let store = Store::from_pool(pool);
    let guard = Guard::new(PrivateNetworks::Block, ["127.0.0.1"]);
    let fetcher = Fetcher::new(&FetchSettings::default(), guard.clone()).unwrap();
    // Behind a proxy, so each request can come from its own address.
    let config = ApiConfig {
        trust_proxy: true,
        public_url: public_url.map(|u| u.parse().unwrap()),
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
    let mut headers = vec![("x-forwarded-for", from)];
    if let Some(c) = cookie {
        headers.push(("cookie", c));
    }
    send(app, "POST", path, &headers, Some(body)).await
}

async fn send(
    app: &Router,
    method: &str,
    path: &str,
    headers: &[(&str, &str)],
    body: Option<Value>,
) -> Reply {
    let mut req = Request::builder()
        .method(method)
        .uri(path)
        .header("sec-fetch-site", "same-origin");
    for (k, v) in headers {
        req = req.header(*k, *v);
    }
    let req = match body {
        Some(body) => req
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(body.to_string())),
        None => req.body(Body::empty()),
    };
    let resp = app.clone().oneshot(req.unwrap()).await.unwrap();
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
    // Sent to sign-in and to a password change (/api/v1/account/password).
    assert!(raw.contains("Path=/api/v1;"), "{raw}");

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

/// Signs up `username`; returns the answer.
async fn signup(app: &Router, username: &str, headers: &[(&str, &str)]) -> Reply {
    let r = send(
        app,
        "POST",
        "/api/v1/auth/signup",
        headers,
        Some(json!({ "username": username, "password": PASSWORD })),
    )
    .await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
    r
}

/// The username a cookie header signs in as, if any.
async fn whose(app: &Router, cookie: &str) -> Option<String> {
    let r = send(
        app,
        "GET",
        "/api/v1/auth/session",
        &[("cookie", cookie)],
        None,
    )
    .await;
    (r.status == StatusCode::OK).then(|| r.body["user"]["username"].as_str().unwrap().to_owned())
}

/// Over https a sibling subdomain can't plant the session cookie (lu-xpb):
/// it is `__Host-lumen_session` (Secure, Path=/, no Domain), which wins over
/// a `lumen_session` sent with it. Sessions from before keep working and
/// move to the new name; plain http keeps `lumen_session`.
#[sqlx::test(migrator = "lumen_store::MIGRATOR")]
async fn https_sessions_use_a_host_prefixed_cookie(pool: sqlx::PgPool) {
    let (app, _) = app_at(pool, Some("https://lumen.example"));
    let owner = signup(&app, "owner", &[]).await;
    let raw = owner
        .set_cookies
        .iter()
        .find(|c| c.starts_with("__Host-lumen_session="))
        .expect("a __Host- session cookie");
    for part in ["; Path=/;", "; Secure", "; HttpOnly", "; SameSite=Strict"] {
        assert!(raw.contains(part), "{raw}");
    }
    assert!(!raw.to_ascii_lowercase().contains("domain"), "{raw}");
    // The old name is cleared at the same time.
    let old = owner
        .set_cookies
        .iter()
        .find(|c| c.starts_with("lumen_session="))
        .expect("the old cookie cleared");
    assert!(
        old.starts_with("lumen_session=;") && old.contains("Max-Age=0"),
        "{old}"
    );
    let mine = owner.cookie("__Host-lumen_session=").unwrap();
    assert_eq!(whose(&app, &mine).await.as_deref(), Some("owner"));

    // A cookie planted under the old name (here: another account's
    // session, sent first) doesn't win over the browser's own.
    let r = send(
        &app,
        "PUT",
        "/api/v1/admin/settings",
        &[("cookie", &mine)],
        Some(json!({"registration": "open"})),
    )
    .await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
    let attacker = signup(&app, "mallory", &[]).await;
    let token = attacker.cookie("__Host-lumen_session=").unwrap();
    let token = token.split_once('=').unwrap().1;
    let planted = format!("lumen_session={token}; {mine}");
    assert_eq!(whose(&app, &planted).await.as_deref(), Some("owner"));

    // A session from before the upgrade, under the old name: still signed
    // in, and moved to the new name.
    let own_token = mine.split_once('=').unwrap().1;
    let legacy = format!("lumen_session={own_token}");
    let r = send(
        &app,
        "GET",
        "/api/v1/auth/session",
        &[("cookie", &legacy)],
        None,
    )
    .await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
    assert_eq!(r.body["user"]["username"], "owner");
    assert_eq!(
        r.cookie("__Host-lumen_session=").as_deref(),
        Some(mine.as_str())
    );
    assert!(
        r.set_cookies
            .iter()
            .any(|c| c.starts_with("lumen_session=;") && c.contains("Max-Age=0")),
        "{:?}",
        r.set_cookies
    );

    // Signing out clears both names.
    let r = send(
        &app,
        "POST",
        "/api/v1/auth/logout",
        &[("cookie", &mine)],
        None,
    )
    .await;
    assert_eq!(r.status, StatusCode::NO_CONTENT);
    for name in ["__Host-lumen_session=;", "lumen_session=;"] {
        assert!(
            r.set_cookies
                .iter()
                .any(|c| c.starts_with(name) && c.contains("Max-Age=0")),
            "{name} {:?}",
            r.set_cookies
        );
    }
    assert_eq!(whose(&app, &mine).await, None);
}

/// Behind a proxy that says the request came over https, the same; over
/// plain http (LAN use) the cookie keeps its old name, without `Secure`.
#[sqlx::test(migrator = "lumen_store::MIGRATOR")]
async fn the_cookie_name_follows_the_scheme(pool: sqlx::PgPool) {
    let (app, _) = app(pool);
    let r = signup(&app, "owner", &[("x-forwarded-proto", "https")]).await;
    assert!(
        r.cookie("__Host-lumen_session=").is_some(),
        "{:?}",
        r.set_cookies
    );
    let r = send(
        &app,
        "POST",
        "/api/v1/auth/login",
        &[],
        Some(json!({ "username": "owner", "password": PASSWORD })),
    )
    .await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
    let session = r
        .set_cookies
        .iter()
        .find(|c| c.contains("_session="))
        .unwrap();
    assert!(session.starts_with("lumen_session=lmn_"), "{session}");
    assert!(!session.contains("Secure"), "{session}");
    assert!(
        !r.set_cookies.iter().any(|c| c.starts_with("__Host-")),
        "{:?}",
        r.set_cookies
    );
}

/// A known-device cookie planted alongside the browser's own (another key
/// under the same name, sent first) doesn't make the owner a stranger.
#[sqlx::test(migrator = "lumen_store::MIGRATOR")]
async fn a_planted_device_cookie_does_not_hide_the_real_one(pool: sqlx::PgPool) {
    let (app, _) = app(pool);
    let owner = signup(&app, "owner", &[("x-forwarded-for", "192.0.2.1")]).await;
    let device = owner.cookie("lumen_device_").unwrap();
    let (name, _) = device.split_once('=').unwrap();
    attack(&app, 3).await;
    let cookies = format!("{name}=lmd_planted; {device}");
    let r = login(&app, "198.51.100.40", Some(&cookies), PASSWORD).await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
    assert_eq!(r.cookie("lumen_device_").as_deref(), Some(device.as_str()));
}
