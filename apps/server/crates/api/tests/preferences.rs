//! The account preferences resource against a real Postgres database
//! (`DATABASE_URL`; each test gets its own database).

use std::{sync::Arc, time::Duration};

use axum::{
    Router,
    body::Body,
    http::{Request, StatusCode, header},
};
use futures::StreamExt;
use http_body_util::BodyExt;
use lumen_api::{
    ApiConfig, AppState,
    events::{Event, Events},
    router,
};
use lumen_core::{FetchSettings, Fetcher, Guard, PrivateNetworks};
use lumen_store::Store;
use serde_json::{Value, json};
use tokio::sync::Notify;
use tower::ServiceExt;

struct Client {
    app: Router,
    events: Events,
}

impl Client {
    fn new(pool: sqlx::PgPool) -> Self {
        let store = Store::from_pool(pool);
        let guard = Guard::new(PrivateNetworks::Block, [""; 0]);
        let fetcher = Fetcher::new(&FetchSettings::default(), guard.clone()).unwrap();
        let events = Events::default();
        let state = AppState::new(
            store,
            ApiConfig::default(),
            fetcher,
            guard,
            events.clone(),
            Arc::new(Notify::new()),
        );
        Self {
            app: router(state),
            events,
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

    /// Signs up; returns the session cookie and the user id.
    async fn signup(&self, email: &str) -> (String, i64) {
        let (status, body, cookie) = self
            .send(
                "POST",
                "/api/v1/auth/signup",
                None,
                Some(json!({ "email": email, "password": "a long password" })),
            )
            .await;
        assert_eq!(status, StatusCode::OK, "{body:?}");
        (cookie.unwrap(), body["user"]["id"].as_i64().unwrap())
    }

    async fn put(&self, who: &str, body: Value) -> (StatusCode, Value) {
        let (status, body, _) = self
            .send("PUT", "/api/v1/account/preferences", Some(who), Some(body))
            .await;
        (status, body)
    }
}

#[sqlx::test(migrator = "lumen_store::MIGRATOR")]
async fn preferences_round_trip_per_account(pool: sqlx::PgPool) {
    let c = Client::new(pool);
    let (admin, admin_id) = c.signup("owner@example.com").await;
    let (status, _, _) = c
        .send(
            "PUT",
            "/api/v1/admin/settings",
            Some(&admin),
            Some(json!({"registration": "open", "max_feeds_per_user": 10})),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    let (other, _) = c.signup("other@example.com").await;

    // Signed out: no access.
    let (status, _, _) = c
        .send("GET", "/api/v1/account/preferences", None, None)
        .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    // Nothing saved yet: an empty document at version 0.
    let (status, body, _) = c
        .send("GET", "/api/v1/account/preferences", Some(&admin), None)
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["version"], 0);
    assert_eq!(body["prefs"], json!({}));

    let mut live = Box::pin(c.events.stream(admin_id));
    let (status, body) = c
        .put(
            &admin,
            json!({"prefs": {"accent": "blue", "readerFontSize": 20}, "version": 0}),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["version"], 1);
    // Other devices hear about it.
    let event = tokio::time::timeout(Duration::from_secs(2), live.next())
        .await
        .unwrap();
    assert_eq!(event, Some(Event::PreferencesChanged { version: 1 }));

    // The other account sees only its own (empty) document.
    let (_, body, _) = c
        .send("GET", "/api/v1/account/preferences", Some(&other), None)
        .await;
    assert_eq!(
        (body["version"].clone(), body["prefs"].clone()),
        (json!(0), json!({}))
    );
    let (_, body, _) = c
        .send("GET", "/api/v1/account/preferences", Some(&admin), None)
        .await;
    assert_eq!(body["prefs"]["readerFontSize"], 20);
}

#[sqlx::test(migrator = "lumen_store::MIGRATOR")]
async fn stale_saves_are_refused(pool: sqlx::PgPool) {
    let c = Client::new(pool);
    let (me, _) = c.signup("owner@example.com").await;
    let (status, _) = c
        .put(&me, json!({"prefs": {"accent": "blue"}, "version": 0}))
        .await;
    assert_eq!(status, StatusCode::OK);
    // A second device still on version 0 can't overwrite it.
    let (status, body) = c
        .put(&me, json!({"prefs": {"accent": "red"}, "version": 0}))
        .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(body["error"], "stale");
    // After loading version 1 it can.
    let (status, body) = c
        .put(&me, json!({"prefs": {"accent": "red"}, "version": 1}))
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["version"], 2);
    assert_eq!(body["prefs"]["accent"], "red");
}

#[sqlx::test(migrator = "lumen_store::MIGRATOR")]
async fn documents_are_bounded(pool: sqlx::PgPool) {
    let c = Client::new(pool);
    let (me, _) = c.signup("owner@example.com").await;
    let (status, body) = c
        .put(
            &me,
            json!({"prefs": {"css": "x".repeat(70 * 1024)}, "version": 0}),
        )
        .await;
    assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE, "{body:?}");
    let (status, _) = c
        .put(&me, json!({"prefs": {"bad key!": 1}, "version": 0}))
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    let (status, _) = c.put(&me, json!({"prefs": [1, 2], "version": 0})).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    // Nothing was saved.
    let (_, body, _) = c
        .send("GET", "/api/v1/account/preferences", Some(&me), None)
        .await;
    assert_eq!(body["version"], 0);
}
