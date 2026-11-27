//! Web Push endpoints against a real Postgres database (`DATABASE_URL`;
//! each test gets its own database) and a mock push service.

use std::sync::Arc;

use axum::{
    Router,
    body::Body,
    http::{Request, StatusCode, header},
};
use http_body_util::BodyExt;
use lumen_api::{
    ApiConfig, AppState,
    events::Events,
    push::{Push, PushConfig},
    router,
};
use lumen_core::{FetchSettings, Fetcher, Guard, PrivateNetworks, webpush::EndpointPolicy};
use lumen_store::Store;
use serde_json::{Value, json};
use tokio::sync::Notify;
use tower::ServiceExt;
use wiremock::{
    Mock, MockServer, ResponseTemplate,
    matchers::{method, path},
};

// RFC 8291's example browser keys.
const P256DH: &str =
    "BCVxsr7N_eNgVRqvHtD0zTZsEc6-VV-JvLexhqUzORcxaOzi6-AYWXvTBHm4bjyPjs7Vd8pZGH6SRpkNtoIAiw4";
const AUTH: &str = "BTBZMqHH6r4Tts7J_aSIgg";

struct Client {
    app: Router,
    store: Store,
    state: AppState,
}

impl Client {
    async fn new(pool: sqlx::PgPool, policy: Option<EndpointPolicy>) -> Self {
        let store = Store::from_pool(pool);
        let guard = Guard::new(PrivateNetworks::Block, [""; 0]);
        let fetcher = Fetcher::new(&FetchSettings::default(), guard.clone()).unwrap();
        let state = AppState::new(
            store.clone(),
            ApiConfig::default(),
            fetcher,
            guard,
            Events::default(),
            Arc::new(Notify::new()),
        );
        if let Some(policy) = policy {
            state
                .start_push(&PushConfig {
                    private_key: None,
                    subject: "mailto:test@example.com".into(),
                    policy,
                })
                .await
                .unwrap();
        }
        Self {
            app: router(state.clone()),
            store,
            state,
        }
    }

    async fn send(
        &self,
        method: &str,
        path: &str,
        auth: Option<&str>,
        body: Option<Value>,
    ) -> (StatusCode, Value, Option<String>) {
        let mut req = Request::builder()
            .method(method)
            .uri(path)
            .header("sec-fetch-site", "same-origin");
        if let Some(cookie) = auth {
            req = req.header(header::COOKIE, cookie);
        }
        let req = match body {
            Some(json) => req
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(json.to_string())),
            None => req.body(Body::empty()),
        }
        .unwrap();
        let resp = self.app.clone().oneshot(req).await.unwrap();
        let status = resp.status();
        let cookie = resp
            .headers()
            .get(header::SET_COOKIE)
            .map(|v| v.to_str().unwrap().split(';').next().unwrap().to_owned());
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        (
            status,
            serde_json::from_slice(&bytes).unwrap_or(Value::Null),
            cookie,
        )
    }

    async fn signup(&self, email: &str) -> String {
        let (status, body, cookie) = self
            .send(
                "POST",
                "/api/v1/auth/signup",
                None,
                Some(json!({ "email": email, "password": "a long password" })),
            )
            .await;
        assert_eq!(status, StatusCode::OK, "{body:?}");
        cookie.unwrap()
    }

    async fn login(&self, email: &str) -> String {
        let (status, _, cookie) = self
            .send(
                "POST",
                "/api/v1/auth/login",
                None,
                Some(json!({ "email": email, "password": "a long password" })),
            )
            .await;
        assert_eq!(status, StatusCode::OK);
        cookie.unwrap()
    }

    async fn two_accounts(&self) -> (String, String) {
        let me = self.signup("owner@example.com").await;
        let (status, _, _) = self
            .send(
                "PUT",
                "/api/v1/admin/settings",
                Some(&me),
                Some(json!({"registration": "open", "max_feeds_per_user": 10})),
            )
            .await;
        assert_eq!(status, StatusCode::OK);
        let other = self.signup("other@example.com").await;
        (me, other)
    }
}

fn subscription(endpoint: &str) -> Value {
    json!({ "endpoint": endpoint, "keys": { "p256dh": P256DH, "auth": AUTH }, "name": "Firefox on Linux" })
}

#[sqlx::test(migrator = "lumen_store::MIGRATOR")]
async fn key_is_made_once_and_never_shows_the_private_half(pool: sqlx::PgPool) {
    let c = Client::new(pool.clone(), Some(EndpointPolicy::Public)).await;
    let me = c.signup("me@example.com").await;
    let (status, body, _) = c.send("GET", "/api/v1/push", Some(&me), None).await;
    assert_eq!(status, StatusCode::OK);
    let public = body["public_key"].as_str().unwrap().to_owned();
    assert_eq!(public.len(), 87, "65-byte point, base64url");
    let (private, stored_public) = c.store.vapid_keys().await.unwrap().unwrap();
    assert_eq!(stored_public, public);
    assert!(!body.to_string().contains(&private));

    // A restart keeps the key.
    let again = Push::start(
        c.store.clone(),
        &PushConfig {
            private_key: None,
            subject: "mailto:x@example.com".into(),
            policy: EndpointPolicy::Public,
        },
    )
    .await
    .unwrap();
    assert_eq!(again.public_key(), public);

    // VAPID_PRIVATE_KEY wins and isn't stored.
    let env_key = lumen_core::webpush::Vapid::generate();
    let from_env = Push::start(
        c.store.clone(),
        &PushConfig {
            private_key: Some(env_key.private_b64()),
            subject: "mailto:x@example.com".into(),
            policy: EndpointPolicy::Public,
        },
    )
    .await
    .unwrap();
    assert_eq!(from_env.public_key(), env_key.public_b64());
    assert_eq!(c.store.vapid_keys().await.unwrap().unwrap().1, public);

    // Without push set up: no key, subscribing is refused.
    let off = Client::new(pool, None).await;
    let me = off.login("me@example.com").await;
    let (_, body, _) = off.send("GET", "/api/v1/push", Some(&me), None).await;
    assert!(body["public_key"].is_null());
    let (status, _, _) = off
        .send(
            "POST",
            "/api/v1/push/subscriptions",
            Some(&me),
            Some(subscription("https://push.example.com/1")),
        )
        .await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
}

#[sqlx::test(migrator = "lumen_store::MIGRATOR")]
async fn subscriptions_are_validated_and_scoped(pool: sqlx::PgPool) {
    let c = Client::new(pool, Some(EndpointPolicy::Public)).await;
    let (me, other) = c.two_accounts().await;
    let (status, _, _) = c.send("GET", "/api/v1/push", None, None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    for bad in [
        subscription("http://push.example.com/1"),
        subscription("https://localhost/1"),
        subscription("https://10.1.2.3/1"),
        subscription("https://[::1]/1"),
        json!({ "endpoint": "https://push.example.com/1", "keys": { "p256dh": "AAAA", "auth": AUTH } }),
        json!({ "endpoint": "https://push.example.com/1", "keys": { "p256dh": P256DH, "auth": "AAAA" } }),
    ] {
        let (status, _, _) = c
            .send(
                "POST",
                "/api/v1/push/subscriptions",
                Some(&me),
                Some(bad.clone()),
            )
            .await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{bad}");
    }

    let (status, device, _) = c
        .send(
            "POST",
            "/api/v1/push/subscriptions",
            Some(&me),
            Some(subscription("https://push.example.com/1")),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(device["name"], "Firefox on Linux");
    assert_eq!(device["current"], true);
    assert!(device.get("p256dh").is_none() && device.get("auth").is_none());
    let id = device["id"].as_i64().unwrap();

    let (_, list, _) = c.send("GET", "/api/v1/push", Some(&me), None).await;
    assert_eq!(list["devices"].as_array().unwrap().len(), 1);
    let (_, theirs, _) = c.send("GET", "/api/v1/push", Some(&other), None).await;
    assert!(theirs["devices"].as_array().unwrap().is_empty());

    // Another account can't remove it, by id or endpoint.
    let (status, _, _) = c
        .send(
            "DELETE",
            &format!("/api/v1/push/subscriptions/{id}"),
            Some(&other),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    c.send(
        "POST",
        "/api/v1/push/unsubscribe",
        Some(&other),
        Some(json!({"endpoint": "https://push.example.com/1"})),
    )
    .await;
    let (_, list, _) = c.send("GET", "/api/v1/push", Some(&me), None).await;
    assert_eq!(list["devices"].as_array().unwrap().len(), 1);

    // The browser turns itself off by endpoint.
    let (status, _, _) = c
        .send(
            "POST",
            "/api/v1/push/unsubscribe",
            Some(&me),
            Some(json!({"endpoint": "https://push.example.com/1"})),
        )
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (_, list, _) = c.send("GET", "/api/v1/push", Some(&me), None).await;
    assert!(list["devices"].as_array().unwrap().is_empty());

    // Signing out removes this session's subscription.
    c.send(
        "POST",
        "/api/v1/push/subscriptions",
        Some(&me),
        Some(subscription("https://push.example.com/2")),
    )
    .await;
    let (status, _, _) = c.send("POST", "/api/v1/auth/logout", Some(&me), None).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let me = c.login("owner@example.com").await;
    let (_, list, _) = c.send("GET", "/api/v1/push", Some(&me), None).await;
    assert!(list["devices"].as_array().unwrap().is_empty());
}

#[sqlx::test(migrator = "lumen_store::MIGRATOR")]
async fn test_notification_reports_and_drops_expired(pool: sqlx::PgPool) {
    let c = Client::new(pool, Some(EndpointPolicy::AllowLocal)).await;
    let me = c.signup("me@example.com").await;
    let server = MockServer::start().await;
    for (p, status) in [("/ok", 201), ("/gone", 410), ("/down", 500)] {
        Mock::given(method("POST"))
            .and(path(p))
            .respond_with(ResponseTemplate::new(status))
            .mount(&server)
            .await;
    }
    for p in ["/ok", "/gone", "/down"] {
        let (status, _, _) = c
            .send(
                "POST",
                "/api/v1/push/subscriptions",
                Some(&me),
                Some(subscription(&format!("{}{p}", server.uri()))),
            )
            .await;
        assert_eq!(status, StatusCode::CREATED);
    }
    let (status, report, _) = c
        .send("POST", "/api/v1/push/test", Some(&me), Some(json!({})))
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(report, json!({"sent": 1, "failed": 1, "removed": 1}));
    let (_, list, _) = c.send("GET", "/api/v1/push", Some(&me), None).await;
    let devices = list["devices"].as_array().unwrap();
    assert_eq!(devices.len(), 2, "the expired one is gone");
    let down = devices
        .iter()
        .find(|d| d["endpoint"].as_str().unwrap().ends_with("/down"))
        .unwrap();
    assert!(down["last_error"].as_str().unwrap().contains("500"));
    let ok = devices
        .iter()
        .find(|d| d["endpoint"].as_str().unwrap().ends_with("/ok"))
        .unwrap();
    assert!(ok["last_sent_at"].is_string());

    // One device only.
    let (_, report, _) = c
        .send(
            "POST",
            "/api/v1/push/test",
            Some(&me),
            Some(json!({"id": ok["id"]})),
        )
        .await;
    assert_eq!(report, json!({"sent": 1, "failed": 0, "removed": 0}));

    // Rate limited.
    let mut limited = false;
    for _ in 0..10 {
        let (status, _, _) = c
            .send("POST", "/api/v1/push/test", Some(&me), Some(json!({})))
            .await;
        limited |= status == StatusCode::TOO_MANY_REQUESTS;
    }
    assert!(limited);
}

#[sqlx::test(migrator = "lumen_store::MIGRATOR")]
async fn automatic_pushes_are_rate_limited(pool: sqlx::PgPool) {
    let c = Client::new(pool, Some(EndpointPolicy::AllowLocal)).await;
    let me = c.signup("me@example.com").await;
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/ok"))
        .respond_with(ResponseTemplate::new(201))
        .mount(&server)
        .await;
    c.send(
        "POST",
        "/api/v1/push/subscriptions",
        Some(&me),
        Some(subscription(&format!("{}/ok", server.uri()))),
    )
    .await;
    let (_, session, _) = c.send("GET", "/api/v1/auth/session", Some(&me), None).await;
    let user = session["user"]["id"].as_i64().unwrap();
    let notice = lumen_api::push::Notice {
        title: "t".into(),
        body: "b".into(),
        url: "/".into(),
        tag: "x".into(),
    };
    for _ in 0..(lumen_api::push::MAX_PUSHES + 10) {
        c.state.push.notify(user, notice.clone());
    }
    let mut seen = 0;
    for _ in 0..200 {
        seen = server.received_requests().await.unwrap().len();
        if seen >= lumen_api::push::MAX_PUSHES as usize {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    seen = seen.max(server.received_requests().await.unwrap().len());
    assert_eq!(seen, lumen_api::push::MAX_PUSHES as usize);
}
