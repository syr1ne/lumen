//! Playback positions against a real Postgres database (`DATABASE_URL`; each
//! test gets its own database).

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
use lumen_store::{NewEntry, NewSubscription, Store};
use serde_json::{Value, json};
use tokio::sync::Notify;
use tower::ServiceExt;

struct Client {
    app: Router,
    store: Store,
    events: Events,
}

impl Client {
    fn new(pool: sqlx::PgPool) -> Self {
        let store = Store::from_pool(pool);
        let guard = Guard::new(PrivateNetworks::Block, [""; 0]);
        let fetcher = Fetcher::new(&FetchSettings::default(), guard.clone()).unwrap();
        let events = Events::default();
        let state = AppState::new(
            store.clone(),
            ApiConfig::default(),
            fetcher,
            guard,
            events.clone(),
            Arc::new(Notify::new()),
        );
        Self {
            app: router(state),
            store,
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

    /// Two accounts; the first follows a podcast with two episodes.
    async fn setup(&self) -> (String, i64, String, Vec<i64>) {
        let (me, me_id) = self.signup("owner@example.com").await;
        let (status, _, _) = self
            .send(
                "PUT",
                "/api/v1/admin/settings",
                Some(&me),
                Some(json!({"registration": "open", "max_feeds_per_user": 10})),
            )
            .await;
        assert_eq!(status, StatusCode::OK);
        let (other, _) = self.signup("other@example.com").await;
        let feed = self
            .store
            .upsert_feed("https://pod.example/feed")
            .await
            .unwrap();
        self.store
            .subscribe(me_id, feed.id, &NewSubscription::default())
            .await
            .unwrap();
        let items: Vec<NewEntry> = (1..=2)
            .map(|n| NewEntry {
                guid: format!("ep-{n}"),
                dedupe_hash: format!("ep-{n}"),
                title: Some(format!("Episode {n}")),
                ..Default::default()
            })
            .collect();
        let ids = self.store.insert_entries(feed.id, &items).await.unwrap();
        (me, me_id, other, ids)
    }
}

#[sqlx::test(migrator = "lumen_store::MIGRATOR")]
async fn playback_round_trip(pool: sqlx::PgPool) {
    let c = Client::new(pool);
    let (me, me_id, _, ids) = c.setup().await;
    let url = format!("/api/v1/entries/{}/playback", ids[0]);

    let (status, _, _) = c.send("GET", &url, None, None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    let (status, body, _) = c.send("GET", &url, Some(&me), None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["position_secs"], 0.0);
    assert_eq!(body["completed"], false);
    assert!(body["updated_at"].is_null());

    let mut live = Box::pin(c.events.stream(me_id));
    let (status, body, _) = c
        .send(
            "PUT",
            &url,
            Some(&me),
            Some(json!({"position_secs": 61.5, "duration_secs": 1800})),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["position_secs"], 61.5);
    assert_eq!(body["duration_secs"], 1800.0);
    assert_eq!(body["completed"], false);
    // The other devices hear about it.
    let event = tokio::time::timeout(Duration::from_secs(2), live.next())
        .await
        .unwrap();
    assert_eq!(event, Some(Event::PlaybackChanged { entry_id: ids[0] }));

    // Another device resumes from it.
    let (_, body, _) = c.send("GET", &url, Some(&me), None).await;
    assert_eq!(body["position_secs"], 61.5);

    // Played to the end: shown as played in the recent list.
    let (_, body, _) = c
        .send(
            "PUT",
            &url,
            Some(&me),
            Some(json!({"position_secs": 1800, "completed": true})),
        )
        .await;
    assert_eq!(body["completed"], true);
    assert!(body["completed_at"].is_string());
    let (status, body, _) = c.send("GET", "/api/v1/playback", Some(&me), None).await;
    assert_eq!(status, StatusCode::OK);
    let items = body["items"].as_array().unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["entry_id"], ids[0]);
    assert_eq!(items[0]["completed"], true);
    assert_eq!(items[0]["duration_secs"], 1800.0);

    // Back to 0 without completing: forgotten.
    let (_, body, _) = c
        .send("PUT", &url, Some(&me), Some(json!({"position_secs": 0})))
        .await;
    assert!(body["updated_at"].is_null());
    let (_, body, _) = c.send("GET", "/api/v1/playback", Some(&me), None).await;
    assert_eq!(body["items"], json!([]));
}

#[sqlx::test(migrator = "lumen_store::MIGRATOR")]
async fn playback_is_scoped_and_checked(pool: sqlx::PgPool) {
    let c = Client::new(pool);
    let (me, _, other, ids) = c.setup().await;
    let url = format!("/api/v1/entries/{}/playback", ids[0]);

    // Someone who doesn't follow the feed can't read or write it.
    let (status, _, _) = c.send("GET", &url, Some(&other), None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _, _) = c
        .send("PUT", &url, Some(&other), Some(json!({"position_secs": 5})))
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _, _) = c
        .send(
            "PUT",
            "/api/v1/entries/999999/playback",
            Some(&me),
            Some(json!({"position_secs": 5})),
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    for bad in [
        json!({"position_secs": -1}),
        json!({"position_secs": 1e9}),
        json!({"position_secs": 5, "duration_secs": 0}),
        json!({"position_secs": "5"}),
    ] {
        let (status, _, _) = c.send("PUT", &url, Some(&me), Some(bad.clone())).await;
        assert!(status.is_client_error(), "{bad}: {status}");
        assert_ne!(status, StatusCode::NOT_FOUND);
    }

    c.send("PUT", &url, Some(&me), Some(json!({"position_secs": 5})))
        .await;
    let (_, body, _) = c.send("GET", "/api/v1/playback", Some(&other), None).await;
    assert_eq!(body["items"], json!([]));
}

#[sqlx::test(migrator = "lumen_store::MIGRATOR")]
async fn positions_from_a_device_are_imported_once(pool: sqlx::PgPool) {
    let c = Client::new(pool);
    let (me, _, other, ids) = c.setup().await;
    c.send(
        "PUT",
        &format!("/api/v1/entries/{}/playback", ids[0]),
        Some(&me),
        Some(json!({"position_secs": 50})),
    )
    .await;
    let body = json!({"items": [
        {"entry_id": ids[0], "position_secs": 10},
        {"entry_id": ids[1], "position_secs": 20},
        {"entry_id": ids[1], "position_secs": 25},
        {"entry_id": 999999, "position_secs": 5},
    ]});
    let (status, res, _) = c
        .send(
            "POST",
            "/api/v1/playback/import",
            Some(&me),
            Some(body.clone()),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{res:?}");
    assert_eq!(res["imported"], 1);
    let (_, p, _) = c
        .send(
            "GET",
            &format!("/api/v1/entries/{}/playback", ids[1]),
            Some(&me),
            None,
        )
        .await;
    assert_eq!(p["position_secs"], 25.0);
    let (_, p, _) = c
        .send(
            "GET",
            &format!("/api/v1/entries/{}/playback", ids[0]),
            Some(&me),
            None,
        )
        .await;
    assert_eq!(p["position_secs"], 50.0);
    // Another account can't plant positions on entries it can't see.
    let (_, res, _) = c
        .send("POST", "/api/v1/playback/import", Some(&other), Some(body))
        .await;
    assert_eq!(res["imported"], 0);

    let many: Vec<Value> = (0..501)
        .map(|i| json!({"entry_id": i, "position_secs": 1}))
        .collect();
    let (status, _, _) = c
        .send(
            "POST",
            "/api/v1/playback/import",
            Some(&me),
            Some(json!({ "items": many })),
        )
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
}
