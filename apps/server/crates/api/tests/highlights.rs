//! Highlights and notes against a real Postgres database (`DATABASE_URL`;
//! each test gets its own database).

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

    /// Two accounts; the first follows a feed with two entries.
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
            .upsert_feed("https://news.example/feed")
            .await
            .unwrap();
        self.store
            .subscribe(me_id, feed.id, &NewSubscription::default())
            .await
            .unwrap();
        let items: Vec<NewEntry> = (1..=2)
            .map(|n| NewEntry {
                guid: format!("e-{n}"),
                dedupe_hash: format!("e-{n}"),
                title: Some(format!("Story {n}")),
                ..Default::default()
            })
            .collect();
        let ids = self.store.insert_entries(feed.id, &items).await.unwrap();
        (me, me_id, other, ids)
    }
}

fn passage(quote: &str) -> Value {
    json!({
        "quote": quote,
        "prefix": "Text before ",
        "suffix": " and after.",
        "start_offset": 12,
        "end_offset": 12 + quote.encode_utf16().count(),
    })
}

#[sqlx::test(migrator = "lumen_store::MIGRATOR")]
async fn highlight_round_trip(pool: sqlx::PgPool) {
    let c = Client::new(pool);
    let (me, me_id, _, ids) = c.setup().await;
    let url = format!("/api/v1/entries/{}/highlights", ids[0]);

    let (status, _, _) = c.send("GET", &url, None, None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, body, _) = c.send("GET", &url, Some(&me), None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["items"], json!([]));

    let mut live = Box::pin(c.events.stream(me_id));
    let mut input = passage("a passage");
    input["color"] = json!("green");
    input["note"] = json!("  Worth a second look ");
    input["body"] = json!("full");
    let (status, created, _) = c.send("POST", &url, Some(&me), Some(input)).await;
    assert_eq!(status, StatusCode::CREATED, "{created:?}");
    assert_eq!(created["quote"], "a passage");
    assert_eq!(created["color"], "green");
    assert_eq!(created["note"], "Worth a second look");
    assert_eq!(created["body"], "full");
    assert_eq!(created["start_offset"], 12);
    assert_eq!(created["entry_id"], ids[0]);
    let id = created["id"].as_i64().unwrap();
    // The other devices hear about it.
    let event = tokio::time::timeout(Duration::from_secs(2), live.next())
        .await
        .unwrap();
    assert_eq!(event, Some(Event::HighlightsChanged { entry_id: ids[0] }));

    // Defaults: yellow, no note, the feed's text.
    let (_, plain, _) = c
        .send("POST", &url, Some(&me), Some(passage("another")))
        .await;
    assert_eq!(
        (&plain["color"], &plain["note"], &plain["body"]),
        (&json!("yellow"), &json!(""), &json!("feed"))
    );
    let _ = live.next().await;

    let (status, changed, _) = c
        .send(
            "PATCH",
            &format!("/api/v1/highlights/{id}"),
            Some(&me),
            Some(json!({"color": "pink", "note": ""})),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{changed:?}");
    assert_eq!(
        (&changed["color"], &changed["note"]),
        (&json!("pink"), &json!(""))
    );
    let event = tokio::time::timeout(Duration::from_secs(2), live.next())
        .await
        .unwrap();
    assert_eq!(event, Some(Event::HighlightsChanged { entry_id: ids[0] }));

    // The Highlights view: newest first, with the entry, paged.
    let (status, page, _) = c
        .send("GET", "/api/v1/highlights?limit=1", Some(&me), None)
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(page["items"][0]["quote"], "another");
    assert_eq!(page["items"][0]["entry_title"], "Story 1");
    let cursor = page["next_cursor"].as_str().unwrap().to_owned();
    let (_, page, _) = c
        .send(
            "GET",
            &format!("/api/v1/highlights?limit=1&cursor={cursor}"),
            Some(&me),
            None,
        )
        .await;
    assert_eq!(page["items"][0]["id"], id);
    assert!(page["next_cursor"].is_null());
    let (_, found, _) = c
        .send("GET", "/api/v1/highlights?q=PASSAGE", Some(&me), None)
        .await;
    assert_eq!(found["items"].as_array().unwrap().len(), 1);
    let (status, _, _) = c
        .send("GET", "/api/v1/highlights?cursor=nope", Some(&me), None)
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);

    let (status, _, _) = c
        .send(
            "DELETE",
            &format!("/api/v1/highlights/{id}"),
            Some(&me),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let event = tokio::time::timeout(Duration::from_secs(2), live.next())
        .await
        .unwrap();
    assert_eq!(event, Some(Event::HighlightsChanged { entry_id: ids[0] }));
    let (_, body, _) = c.send("GET", &url, Some(&me), None).await;
    assert_eq!(body["items"].as_array().unwrap().len(), 1);
}

#[sqlx::test(migrator = "lumen_store::MIGRATOR")]
async fn highlights_are_private_and_checked(pool: sqlx::PgPool) {
    let c = Client::new(pool);
    let (me, _, other, ids) = c.setup().await;
    let url = format!("/api/v1/entries/{}/highlights", ids[0]);
    let (_, created, _) = c.send("POST", &url, Some(&me), Some(passage("mine"))).await;
    let id = created["id"].as_i64().unwrap();

    // The other account doesn't follow the feed: no access either way.
    let (status, _, _) = c.send("GET", &url, Some(&other), None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _, _) = c
        .send("POST", &url, Some(&other), Some(passage("theirs")))
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    for (method, body) in [("PATCH", Some(json!({"note": "x"}))), ("DELETE", None)] {
        let (status, _, _) = c
            .send(
                method,
                &format!("/api/v1/highlights/{id}"),
                Some(&other),
                body,
            )
            .await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{method}");
    }
    let (_, page, _) = c
        .send("GET", "/api/v1/highlights", Some(&other), None)
        .await;
    assert_eq!(page["items"], json!([]));

    // Limits and values.
    for bad in [
        json!({"quote": "", "start_offset": 0, "end_offset": 1}),
        json!({"quote": "x".repeat(5001), "start_offset": 0, "end_offset": 5001}),
        json!({"quote": "ok", "start_offset": 3, "end_offset": 2}),
        json!({"quote": "ok", "start_offset": 0, "end_offset": 2, "color": "red"}),
        json!({"quote": "ok", "start_offset": 0, "end_offset": 2, "note": "n".repeat(10_001)}),
    ] {
        let (status, body, _) = c.send("POST", &url, Some(&me), Some(bad)).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body:?}");
    }
    let (status, _, _) = c
        .send(
            "POST",
            &url,
            Some(&me),
            Some(json!({"quote": "ok", "start_offset": 0, "end_offset": 2, "body": "website"})),
        )
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    let (status, _, _) = c
        .send(
            "PATCH",
            &format!("/api/v1/highlights/{id}"),
            Some(&me),
            Some(json!({"color": "orange"})),
        )
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    // Long context is cut to 64 characters around the passage.
    let mut long = passage("context");
    long["prefix"] = json!("p".repeat(200));
    long["suffix"] = json!("s".repeat(200));
    let (status, body, _) = c.send("POST", &url, Some(&me), Some(long)).await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(body["prefix"].as_str().unwrap().len(), 64);
    assert_eq!(body["suffix"].as_str().unwrap().len(), 64);
}
