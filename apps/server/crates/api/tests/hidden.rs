//! Hidden feeds (ADR 0018) end to end: unlocking per session, the idle
//! lock, the separate password, the rate limit, and every answer leaving
//! hidden feeds out while locked. Also the folder / category rule. Against
//! a real Postgres database (`DATABASE_URL`; each test gets its own).

use std::sync::Arc;

use axum::{
    Router,
    body::Body,
    http::{HeaderMap, Request, StatusCode, header},
};
use http_body_util::BodyExt;
use lumen_api::{ApiConfig, AppState, events::Events, router};
use lumen_core::{FetchSettings, Fetcher, Guard, PrivateNetworks};
use lumen_store::{NewEntry, Store};
use serde_json::{Value, json};
use tokio::sync::Notify;
use tower::ServiceExt;

const PASSWORD: &str = "a long password";

struct Client {
    app: Router,
    store: Store,
    events: Events,
}

struct Reply {
    status: StatusCode,
    headers: HeaderMap,
    body: Value,
    text: String,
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

    async fn send(&self, method: &str, path: &str, auth: &str, body: Option<Value>) -> Reply {
        let req = Request::builder()
            .method(method)
            .uri(path)
            .header("sec-fetch-site", "same-origin")
            .header(header::COOKIE, auth);
        let req = match body {
            Some(json) => req
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(json.to_string())),
            None => req.body(Body::empty()),
        }
        .unwrap();
        let resp = self.app.clone().oneshot(req).await.unwrap();
        let status = resp.status();
        let headers = resp.headers().clone();
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        Reply {
            status,
            headers,
            body: serde_json::from_slice(&bytes).unwrap_or(Value::Null),
            text: String::from_utf8_lossy(&bytes).into_owned(),
        }
    }

    async fn get(&self, path: &str, auth: &str) -> Reply {
        self.send("GET", path, auth, None).await
    }

    async fn signup(&self, username: &str) -> String {
        let req = Request::builder()
            .method("POST")
            .uri("/api/v1/auth/signup")
            .header("sec-fetch-site", "same-origin")
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(
                json!({ "username": username, "password": PASSWORD }).to_string(),
            ))
            .unwrap();
        let resp = self.app.clone().oneshot(req).await.unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        cookie(resp.headers())
    }

    async fn login(&self, username: &str) -> String {
        let req = Request::builder()
            .method("POST")
            .uri("/api/v1/auth/login")
            .header("sec-fetch-site", "same-origin")
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(
                json!({ "username": username, "password": PASSWORD }).to_string(),
            ))
            .unwrap();
        let resp = self.app.clone().oneshot(req).await.unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        cookie(resp.headers())
    }

    async fn unlock(&self, who: &str, password: &str) -> Reply {
        self.send(
            "POST",
            "/api/v1/account/hidden/unlock",
            who,
            Some(json!({ "password": password })),
        )
        .await
    }

    /// Follows `url`; returns the subscription.
    async fn follow(&self, who: &str, body: Value) -> Value {
        let r = self
            .send("POST", "/api/v1/subscriptions", who, Some(body))
            .await;
        assert_eq!(r.status, StatusCode::CREATED, "{:?}", r.body);
        r.body
    }

    /// Stores two entries in a feed; returns their ids.
    async fn entries(&self, feed: i64, name: &str) -> Vec<i64> {
        let items: Vec<NewEntry> = (1..=2)
            .map(|n| NewEntry {
                guid: format!("{name}-{n}"),
                dedupe_hash: format!("{name}-{n}"),
                title: Some(format!("{name} story {n}")),
                // A picture each: a Pictures feed counts only those.
                media: json!([{"kind": "image", "url": format!("https://{name}.example/{n}.jpg")}]),
                ..Default::default()
            })
            .collect();
        self.store.insert_entries(feed, &items).await.unwrap()
    }
}

fn cookie(headers: &HeaderMap) -> String {
    headers[header::SET_COOKIE]
        .to_str()
        .unwrap()
        .split(';')
        .next()
        .unwrap()
        .to_owned()
}

fn ids(page: &Value) -> Vec<i64> {
    let mut out: Vec<i64> = page["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["id"].as_i64().unwrap())
        .collect();
    out.sort_unstable();
    out
}

fn sorted(mut v: Vec<i64>) -> Vec<i64> {
    v.sort_unstable();
    v
}

#[sqlx::test(migrator = "lumen_store::MIGRATOR")]
async fn unlock_lock_and_idle_expiry(pool: sqlx::PgPool) {
    let c = Client::new(pool);
    let me = c.signup("myself").await;
    let r = c.get("/api/v1/account/hidden", &me).await;
    assert_eq!(r.body["unlocked"], false);
    assert_eq!(r.body["separate_password"], false);
    assert_eq!(r.body["idle_secs"], 600);
    assert!(!r.headers.contains_key("x-lumen-hidden"));
    assert_ne!(
        r.headers
            .get("cache-control")
            .map(|v| v.to_str().unwrap_or("")),
        Some("no-store")
    );

    // Wrong password, then the account password.
    let r = c.unlock(&me, "not my password").await;
    assert_eq!(r.status, StatusCode::UNAUTHORIZED);
    let r = c.unlock(&me, PASSWORD).await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
    assert_eq!(r.body["unlocked"], true);
    assert!(r.body["expires_at"].is_string());
    // Unlocked answers say so (the service worker never keeps them).
    let r = c.get("/api/v1/library?include_hidden=true", &me).await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(r.headers["x-lumen-hidden"], "unlocked");
    // …and no cache keeps them (the browser's own, the desktop web view's).
    assert_eq!(r.headers["cache-control"], "no-store");

    // Only this session: another sign-in of the same account is locked.
    let other_session = c.login("myself").await;
    let r = c
        .get("/api/v1/library?include_hidden=true", &other_session)
        .await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    assert_eq!(r.body["error"], "hidden_locked");

    // Ten minutes without a request: locked again, on the server.
    sqlx::query("UPDATE sessions SET hidden_until = now() - interval '1 second'")
        .execute(c.store.pool())
        .await
        .unwrap();
    let r = c.get("/api/v1/account/hidden", &me).await;
    assert_eq!(r.body["unlocked"], false);
    let r = c.get("/api/v1/entries?hidden_feeds=true", &me).await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);

    // Each request while unlocked starts the window again.
    c.unlock(&me, PASSWORD).await;
    sqlx::query("UPDATE sessions SET hidden_until = now() + interval '1 minute'")
        .execute(c.store.pool())
        .await
        .unwrap();
    let r = c.get("/api/v1/library", &me).await;
    assert_eq!(r.status, StatusCode::OK);
    let left: f64 = sqlx::query_scalar(
        "SELECT extract(epoch FROM max(hidden_until) - now())::FLOAT8 FROM sessions",
    )
    .fetch_one(c.store.pool())
    .await
    .unwrap();
    assert!(left > 500.0, "{left}");

    // Lock.
    let r = c
        .send("POST", "/api/v1/account/hidden/lock", &me, None)
        .await;
    assert_eq!(r.status, StatusCode::NO_CONTENT);
    assert_eq!(
        c.get("/api/v1/account/hidden", &me).await.body["unlocked"],
        false
    );

    // Signing out ends it with the session.
    c.unlock(&me, PASSWORD).await;
    c.send("POST", "/api/v1/auth/logout", &me, None).await;
    let fresh = c.login("myself").await;
    assert_eq!(
        c.get("/api/v1/account/hidden", &fresh).await.body["unlocked"],
        false
    );
}

#[sqlx::test(migrator = "lumen_store::MIGRATOR")]
async fn unlock_attempts_are_rate_limited(pool: sqlx::PgPool) {
    let c = Client::new(pool);
    let me = c.signup("myself").await;
    for _ in 0..5 {
        assert_eq!(
            c.unlock(&me, "wrong guess").await.status,
            StatusCode::UNAUTHORIZED
        );
    }
    // Even the right password waits now.
    assert_eq!(
        c.unlock(&me, PASSWORD).await.status,
        StatusCode::TOO_MANY_REQUESTS
    );
}

#[sqlx::test(migrator = "lumen_store::MIGRATOR")]
async fn separate_password_set_change_remove(pool: sqlx::PgPool) {
    let c = Client::new(pool);
    let me = c.signup("myself").await;
    let other_session = c.login("myself").await;
    let set = |current: &str, new: Option<&str>| json!({ "current": current, "new": new });

    // Setting one needs the current password (the account's) and a long
    // enough new one.
    let r = c
        .send(
            "PUT",
            "/api/v1/account/hidden/password",
            &me,
            Some(set("wrong one!!", Some("hidden secret"))),
        )
        .await;
    assert_eq!(r.status, StatusCode::UNAUTHORIZED);
    let r = c
        .send(
            "PUT",
            "/api/v1/account/hidden/password",
            &me,
            Some(set(PASSWORD, Some("short"))),
        )
        .await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    c.unlock(&other_session, PASSWORD).await;
    let r = c
        .send(
            "PUT",
            "/api/v1/account/hidden/password",
            &me,
            Some(set(PASSWORD, Some("hidden secret"))),
        )
        .await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
    assert_eq!(r.body["separate_password"], true);
    // Other sessions lock; it's stored hashed like account passwords.
    assert_eq!(
        c.get("/api/v1/account/hidden", &other_session).await.body["unlocked"],
        false
    );
    let hash: String = sqlx::query_scalar("SELECT hidden_password_hash FROM users")
        .fetch_one(c.store.pool())
        .await
        .unwrap();
    assert!(hash.starts_with("$argon2id$"));

    // Now only the separate one unlocks.
    assert_eq!(
        c.unlock(&me, PASSWORD).await.status,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(c.unlock(&me, "hidden secret").await.status, StatusCode::OK);

    // Changing it needs the current separate one.
    let r = c
        .send(
            "PUT",
            "/api/v1/account/hidden/password",
            &me,
            Some(set(PASSWORD, Some("another secret"))),
        )
        .await;
    assert_eq!(r.status, StatusCode::UNAUTHORIZED);
    let r = c
        .send(
            "PUT",
            "/api/v1/account/hidden/password",
            &me,
            Some(set("hidden secret", Some("another secret"))),
        )
        .await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(
        c.unlock(&me, "hidden secret").await.status,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(c.unlock(&me, "another secret").await.status, StatusCode::OK);

    // Removing it falls back to the account password.
    let r = c
        .send(
            "PUT",
            "/api/v1/account/hidden/password",
            &me,
            Some(set("another secret", None)),
        )
        .await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(r.body["separate_password"], false);
    assert_eq!(c.unlock(&me, PASSWORD).await.status, StatusCode::OK);
}

#[sqlx::test(migrator = "lumen_store::MIGRATOR")]
async fn hidden_feeds_are_left_out_of_every_answer_while_locked(pool: sqlx::PgPool) {
    let c = Client::new(pool);
    let me = c.signup("myself").await;
    let shown = c
        .follow(&me, json!({"url": "https://shown.example/feed"}))
        .await;
    // A hidden Pictures feed in a hidden folder, and a hidden Articles feed.
    let r = c
        .send(
            "POST",
            "/api/v1/folders",
            &me,
            Some(json!({"name": "Private", "category": 2})),
        )
        .await;
    let folder = r.body["id"].as_i64().unwrap();
    let in_folder = c
        .follow(
            &me,
            json!({"url": "https://pics.example/feed", "folder_id": folder}),
        )
        .await;
    assert_eq!(in_folder["view_type"], 2);
    let hidden = c
        .follow(
            &me,
            json!({"url": "https://secret.example/feed", "hidden": true}),
        )
        .await;
    let r = c
        .send(
            "PATCH",
            &format!("/api/v1/folders/{folder}"),
            &me,
            Some(json!({"hidden": true})),
        )
        .await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);

    let shown_ids = c.entries(shown["feed_id"].as_i64().unwrap(), "shown").await;
    let pic_ids = c
        .entries(in_folder["feed_id"].as_i64().unwrap(), "pics")
        .await;
    let secret_ids = c
        .entries(hidden["feed_id"].as_i64().unwrap(), "secret")
        .await;
    let hidden_ids = sorted([pic_ids.clone(), secret_ids.clone()].concat());
    let secret_entry = secret_ids[0];
    let hidden_sub = hidden["id"].as_i64().unwrap();

    // Star one, play one, highlight one: then unlock to do it to hidden
    // ones (locked, those entries are unknown).
    let r = c
        .send(
            "POST",
            "/api/v1/entries/state",
            &me,
            Some(json!({"ids": [secret_entry, shown_ids[0]], "starred": true})),
        )
        .await;
    assert_eq!(r.body["ids"], json!([shown_ids[0]]));
    assert_eq!(c.unlock(&me, PASSWORD).await.status, StatusCode::OK);
    let r = c
        .send(
            "POST",
            "/api/v1/entries/state",
            &me,
            Some(json!({"ids": [secret_entry], "starred": true})),
        )
        .await;
    assert_eq!(r.body["ids"], json!([secret_entry]));
    let r = c
        .send(
            "PUT",
            &format!("/api/v1/entries/{secret_entry}/playback"),
            &me,
            Some(json!({"position_secs": 30})),
        )
        .await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
    let r = c
        .send(
            "POST",
            &format!("/api/v1/entries/{secret_entry}/highlights"),
            &me,
            Some(json!({"quote": "secret", "start_offset": 0, "end_offset": 6})),
        )
        .await;
    assert_eq!(r.status, StatusCode::CREATED, "{:?}", r.body);

    // Unlocked: the library has everything (with `hidden` flags), the
    // Hidden list has only hidden entries, and All still none of them.
    let lib = c.get("/api/v1/library?include_hidden=true", &me).await.body;
    assert_eq!(lib["subscriptions"].as_array().unwrap().len(), 3);
    assert_eq!(lib["folders"][0]["hidden"], true);
    assert_eq!(
        ids(&c.get("/api/v1/entries?hidden_feeds=true", &me).await.body),
        hidden_ids
    );
    assert_eq!(
        ids(&c
            .get("/api/v1/entries?hidden_feeds=true&view=2", &me)
            .await
            .body),
        sorted(pic_ids.clone())
    );
    assert_eq!(
        ids(&c.get("/api/v1/entries", &me).await.body),
        sorted(shown_ids.clone())
    );
    assert_eq!(
        c.get(&format!("/api/v1/entries/{secret_entry}"), &me)
            .await
            .status,
        StatusCode::OK
    );
    assert_eq!(
        c.get("/api/v1/playback", &me).await.body["items"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    // Hidden › Starred and Hidden › Highlights: only the hidden feeds'; the
    // plain lists still none of them, unlocked or not (ADR 0021).
    assert_eq!(
        ids(&c
            .get("/api/v1/entries?hidden_feeds=true&starred=true", &me)
            .await
            .body),
        vec![secret_entry]
    );
    assert_eq!(
        ids(&c.get("/api/v1/entries?starred=true", &me).await.body),
        vec![shown_ids[0]]
    );
    let hidden_highlights = c
        .get("/api/v1/highlights?hidden_feeds=true", &me)
        .await
        .body;
    assert_eq!(hidden_highlights["items"].as_array().unwrap().len(), 1);
    assert_eq!(hidden_highlights["items"][0]["quote"], "secret");
    assert!(
        c.get("/api/v1/highlights", &me).await.body["items"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    let r = c
        .get("/api/v1/account/export?include_hidden=true", &me)
        .await;
    assert_eq!(r.status, StatusCode::OK);
    assert!(r.text.contains("secret.example"));
    let r = c.get("/api/v1/opml?include_hidden=true", &me).await;
    assert!(r.text.contains("secret.example"));

    // Locked again: hidden feeds are gone from everything.
    c.send("POST", "/api/v1/account/hidden/lock", &me, None)
        .await;
    let lib = c.get("/api/v1/library", &me).await.body;
    assert_eq!(lib["subscriptions"].as_array().unwrap().len(), 1);
    assert!(lib["folders"].as_array().unwrap().is_empty());
    assert_eq!(
        c.get("/api/v1/library?include_hidden=true", &me)
            .await
            .status,
        StatusCode::FORBIDDEN
    );
    // The Hidden tab's lists need the unlock.
    for path in [
        "/api/v1/entries?hidden_feeds=true&starred=true",
        "/api/v1/highlights?hidden_feeds=true",
    ] {
        let r = c.get(path, &me).await;
        assert_eq!(r.status, StatusCode::FORBIDDEN, "{path}");
        assert_eq!(r.body["error"], "hidden_locked", "{path}");
    }
    // Timelines: All, the category, the hidden feed and folder, starred,
    // search.
    assert_eq!(
        ids(&c.get("/api/v1/entries", &me).await.body),
        sorted(shown_ids.clone())
    );
    for path in [
        "/api/v1/entries?view=2".to_owned(),
        format!("/api/v1/entries?feed_id={}", hidden["feed_id"]),
        format!("/api/v1/entries?folder_id={folder}"),
        "/api/v1/entries?q=secret".to_owned(),
        "/api/v1/entries?q=story&view=2".to_owned(),
    ] {
        let r = c.get(&path, &me).await;
        assert_eq!(r.status, StatusCode::OK, "{path}");
        assert!(ids(&r.body).is_empty(), "{path}: {:?}", r.body);
    }
    assert_eq!(
        ids(&c.get("/api/v1/entries?starred=true", &me).await.body),
        vec![shown_ids[0]]
    );
    assert_eq!(
        ids(&c.get("/api/v1/entries?q=story", &me).await.body),
        sorted(shown_ids.clone())
    );
    assert_eq!(
        c.get("/api/v1/entries?hidden_feeds=true", &me).await.status,
        StatusCode::FORBIDDEN
    );
    // One entry: as if it didn't exist.
    for path in [
        format!("/api/v1/entries/{secret_entry}"),
        format!("/api/v1/entries/{secret_entry}/highlights"),
        format!("/api/v1/entries/{secret_entry}/playback"),
    ] {
        assert_eq!(
            c.get(&path, &me).await.status,
            StatusCode::NOT_FOUND,
            "{path}"
        );
    }
    // Listings: playback, highlights, stats.
    assert!(
        c.get("/api/v1/playback", &me).await.body["items"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    assert!(
        c.get("/api/v1/highlights", &me).await.body["items"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    let stats = c.get("/api/v1/subscriptions/stats", &me).await.body;
    assert_eq!(stats.as_array().unwrap().len(), 1);
    // Export and OPML: without them, and not on request either.
    let r = c.get("/api/v1/account/export", &me).await;
    assert_eq!(r.status, StatusCode::OK);
    assert!(!r.text.contains("secret.example") && !r.text.contains("pics.example"));
    assert!(!r.text.contains("Private"));
    assert_eq!(
        c.get("/api/v1/account/export?include_hidden=true", &me)
            .await
            .status,
        StatusCode::FORBIDDEN
    );
    let r = c.get("/api/v1/opml", &me).await;
    assert!(!r.text.contains("secret.example") && r.text.contains("shown.example"));
    // Changing a hidden feed or folder: not found.
    for (method, path) in [
        ("PATCH", format!("/api/v1/subscriptions/{hidden_sub}")),
        ("DELETE", format!("/api/v1/subscriptions/{hidden_sub}")),
        ("PATCH", format!("/api/v1/folders/{folder}")),
        ("DELETE", format!("/api/v1/folders/{folder}")),
    ] {
        let r = c
            .send(method, &path, &me, Some(json!({"hidden": false})))
            .await;
        assert_eq!(r.status, StatusCode::NOT_FOUND, "{method} {path}");
    }
    let r = c
        .send(
            "POST",
            "/api/v1/subscriptions/bulk",
            &me,
            Some(json!({"ids": [hidden_sub], "action": {"op": "refresh"}})),
        )
        .await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    // "Mark all read" leaves hidden feeds unread.
    let r = c
        .send(
            "POST",
            "/api/v1/entries/mark-read",
            &me,
            Some(json!({"scope": "all"})),
        )
        .await;
    assert_eq!(r.body["count"], 2, "{:?}", r.body);
    assert_eq!(c.unlock(&me, PASSWORD).await.status, StatusCode::OK);
    let lib = c.get("/api/v1/library?include_hidden=true", &me).await.body;
    let unread: Vec<i64> = lib["subscriptions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["unread_count"].as_i64().unwrap())
        .collect();
    assert_eq!(sorted(unread), vec![0, 2, 2]);
    // And the Hidden tab's own "mark all read" only touches hidden feeds.
    let r = c
        .send(
            "POST",
            "/api/v1/entries/mark-read",
            &me,
            Some(json!({"scope": "all", "hidden_feeds": true})),
        )
        .await;
    assert_eq!(r.body["count"], 4, "{:?}", r.body);
}

#[sqlx::test(migrator = "lumen_store::MIGRATOR")]
async fn folders_hold_one_category(pool: sqlx::PgPool) {
    let c = Client::new(pool);
    let me = c.signup("myself").await;
    let r = c
        .send(
            "POST",
            "/api/v1/folders",
            &me,
            Some(json!({"name": "Clips", "category": 3})),
        )
        .await;
    let videos = r.body["id"].as_i64().unwrap();
    // A subfolder: its parent's category, or refused.
    let r = c
        .send(
            "POST",
            "/api/v1/folders",
            &me,
            Some(json!({"name": "Odd", "parent_id": videos, "category": 0})),
        )
        .await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(
        r.body["message"]
            .as_str()
            .unwrap_or_default()
            .contains("category"),
        "{:?}",
        r.body
    );
    // Subscribing into it with another category: 422; without one, its own.
    let r = c
        .send(
            "POST",
            "/api/v1/subscriptions",
            &me,
            Some(json!({"url": "https://a.example/feed", "folder_id": videos, "view_type": 0})),
        )
        .await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    let sub = c
        .follow(
            &me,
            json!({"url": "https://a.example/feed", "folder_id": videos}),
        )
        .await;
    assert_eq!(sub["view_type"], 3);
    let id = sub["id"].as_i64().unwrap();
    // Moving an Articles feed in: 422.
    let other = c
        .follow(&me, json!({"url": "https://b.example/feed"}))
        .await;
    let r = c
        .send(
            "PATCH",
            &format!("/api/v1/subscriptions/{}", other["id"]),
            &me,
            Some(json!({"folder_id": videos})),
        )
        .await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    // Changing the category moves the feed out to the top level.
    let r = c
        .send(
            "PATCH",
            &format!("/api/v1/subscriptions/{id}"),
            &me,
            Some(json!({"view_type": 1})),
        )
        .await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
    assert_eq!(r.body["view_type"], 1);
    assert_eq!(r.body["folder_id"], Value::Null);
}

/// Routes that name an entry or a highlight by id treat a hidden feed's as
/// unknown while locked: hiding entries, changing or deleting highlights
/// (whose answer carries the quote and note) and the rule editor's test
/// (whose answer carries the entry's text).
#[sqlx::test(migrator = "lumen_store::MIGRATOR")]
async fn locked_sessions_cant_reach_hidden_entries_by_id(pool: sqlx::PgPool) {
    let c = Client::new(pool);
    let me = c.signup("myself").await;
    let shown = c
        .follow(&me, json!({"url": "https://shown.example/feed"}))
        .await;
    let hidden = c
        .follow(
            &me,
            json!({"url": "https://secret.example/feed", "hidden": true}),
        )
        .await;
    let shown_ids = c.entries(shown["feed_id"].as_i64().unwrap(), "shown").await;
    let secret = c
        .entries(hidden["feed_id"].as_i64().unwrap(), "secret")
        .await[0];

    assert_eq!(c.unlock(&me, PASSWORD).await.status, StatusCode::OK);
    let r = c
        .send(
            "POST",
            &format!("/api/v1/entries/{secret}/highlights"),
            &me,
            Some(
                json!({"quote": "secret", "start_offset": 0, "end_offset": 6,
                        "note": "private note"}),
            ),
        )
        .await;
    assert_eq!(r.status, StatusCode::CREATED, "{:?}", r.body);
    let highlight = r.body["id"].as_i64().unwrap();
    c.send("POST", "/api/v1/account/hidden/lock", &me, None)
        .await;

    // Hiding: only the visible entry changes.
    let r = c
        .send(
            "POST",
            "/api/v1/entries/state",
            &me,
            Some(json!({"ids": [secret, shown_ids[0]], "hidden": true})),
        )
        .await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(r.body["ids"], json!([shown_ids[0]]));

    // The highlight: as if it didn't exist, and left as it was.
    let r = c
        .send(
            "PATCH",
            &format!("/api/v1/highlights/{highlight}"),
            &me,
            Some(json!({"note": "changed"})),
        )
        .await;
    assert_eq!(r.status, StatusCode::NOT_FOUND, "{:?}", r.body);
    assert!(!r.text.contains("private note"));
    let r = c
        .send(
            "DELETE",
            &format!("/api/v1/highlights/{highlight}"),
            &me,
            None,
        )
        .await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);

    // The rule test, even with a rewrite that would echo the text back.
    let r = c
        .send(
            "POST",
            "/api/v1/rules/test",
            &me,
            Some(json!({
                "entry_id": secret,
                "actions": [{"type": "rewrite", "from": "story", "to": "story"}],
            })),
        )
        .await;
    assert_eq!(r.status, StatusCode::NOT_FOUND, "{:?}", r.body);
    assert!(!r.text.contains("secret story"));

    // Importing playback: only the visible entry's.
    let r = c
        .send(
            "POST",
            "/api/v1/playback/import",
            &me,
            Some(json!({"items": [
                {"entry_id": secret, "position_secs": 5},
                {"entry_id": shown_ids[1], "position_secs": 5},
            ]})),
        )
        .await;
    assert_eq!(r.body["imported"], 1, "{:?}", r.body);

    // Unlocked, all of it works and nothing was changed meanwhile.
    assert_eq!(c.unlock(&me, PASSWORD).await.status, StatusCode::OK);
    let r = c.get(&format!("/api/v1/entries/{secret}"), &me).await;
    assert!(r.body["hidden_at"].is_null(), "{:?}", r.body);
    let r = c
        .get(&format!("/api/v1/entries/{secret}/playback"), &me)
        .await;
    assert!(r.body["updated_at"].is_null(), "{:?}", r.body);
    let r = c
        .send(
            "PATCH",
            &format!("/api/v1/highlights/{highlight}"),
            &me,
            Some(json!({"color": "green"})),
        )
        .await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
    assert_eq!(r.body["note"], "private note");
    let r = c
        .send(
            "POST",
            "/api/v1/rules/test",
            &me,
            Some(json!({
                "entry_id": secret,
                "actions": [{"type": "rewrite", "from": "story", "to": "story"}],
            })),
        )
        .await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
    assert!(r.text.contains("secret story"), "{:?}", r.body);
    assert_eq!(
        c.send(
            "DELETE",
            &format!("/api/v1/highlights/{highlight}"),
            &me,
            None
        )
        .await
        .status,
        StatusCode::NO_CONTENT
    );
}

#[sqlx::test(migrator = "lumen_store::MIGRATOR")]
async fn locked_state_changes_say_so_without_naming_hidden_entries(pool: sqlx::PgPool) {
    let c = Client::new(pool);
    let me = c.signup("myself").await;
    let shown = c
        .follow(&me, json!({"url": "https://shown.example/feed"}))
        .await;
    let hidden = c
        .follow(
            &me,
            json!({"url": "https://secret.example/feed", "hidden": true}),
        )
        .await;
    let shown_ids = c.entries(shown["feed_id"].as_i64().unwrap(), "shown").await;
    let secret = c
        .entries(hidden["feed_id"].as_i64().unwrap(), "secret")
        .await[0];
    let unknown = i64::from(i32::MAX);

    // Locked: the answer says the session is locked, and a hidden entry is
    // left out exactly as an unknown one is.
    let mark = |ids: Value| {
        let c = &c;
        let me = &me;
        async move {
            c.send(
                "POST",
                "/api/v1/entries/state",
                me,
                Some(json!({"ids": ids, "read": true})),
            )
            .await
        }
    };
    let with_hidden = mark(json!([secret, shown_ids[0]])).await;
    let with_unknown = mark(json!([unknown, shown_ids[0]])).await;
    assert_eq!(with_hidden.status, StatusCode::OK);
    assert_eq!(with_hidden.body, with_unknown.body);
    assert_eq!(
        with_hidden.body,
        json!({"ids": [shown_ids[0]], "hidden_locked": true})
    );

    // Unlocked: sent again, the hidden entry changes.
    assert_eq!(c.unlock(&me, PASSWORD).await.status, StatusCode::OK);
    let r = mark(json!([secret, unknown])).await;
    assert_eq!(r.body, json!({"ids": [secret], "hidden_locked": false}));
    let r = c.get(&format!("/api/v1/entries/{secret}"), &me).await;
    assert!(r.body["read_at"].is_string(), "{:?}", r.body);
}

#[sqlx::test(migrator = "lumen_store::MIGRATOR")]
async fn locked_folder_restore_leaves_hidden_feeds_where_they_are(pool: sqlx::PgPool) {
    let c = Client::new(pool);
    let me = c.signup("myself").await;
    // A feed hidden only through its folder.
    let r = c
        .send(
            "POST",
            "/api/v1/folders",
            &me,
            Some(json!({"name": "Private"})),
        )
        .await;
    let private = r.body["id"].as_i64().unwrap();
    let secret = c
        .follow(
            &me,
            json!({"url": "https://secret.example/feed", "folder_id": private}),
        )
        .await;
    let r = c
        .send(
            "PATCH",
            &format!("/api/v1/folders/{private}"),
            &me,
            Some(json!({"hidden": true})),
        )
        .await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
    let restore = json!({
        "folders": [{"id": 1, "name": "Out", "category": 0}],
        "subscriptions": [{"subscription_id": secret["id"], "folder_id": 1}],
    });

    // Locked: the hidden feed is skipped like an unknown one; it stays in
    // its hidden folder.
    let r = c
        .send(
            "POST",
            "/api/v1/folders/restore",
            &me,
            Some(restore.clone()),
        )
        .await;
    assert_eq!(r.status, StatusCode::CREATED, "{:?}", r.body);
    let lib = c.get("/api/v1/library", &me).await.body;
    assert!(
        lib["subscriptions"].as_array().unwrap().is_empty(),
        "{lib:?}"
    );
    assert_eq!(c.unlock(&me, PASSWORD).await.status, StatusCode::OK);
    let lib = c.get("/api/v1/library?include_hidden=true", &me).await.body;
    assert_eq!(lib["subscriptions"][0]["folder_id"], private);

    // Unlocked, it moves.
    let r = c
        .send("POST", "/api/v1/folders/restore", &me, Some(restore))
        .await;
    assert_eq!(r.status, StatusCode::CREATED, "{:?}", r.body);
    let out = r.body["folders"][0]["new_id"].clone();
    let lib = c.get("/api/v1/library?include_hidden=true", &me).await.body;
    assert_eq!(lib["subscriptions"][0]["folder_id"], out);
}

#[sqlx::test(migrator = "lumen_store::MIGRATOR")]
async fn deleting_a_folder_keeps_the_hidden_feeds_inside_hidden(pool: sqlx::PgPool) {
    let c = Client::new(pool);
    let me = c.signup("myself").await;
    // Two trees: a visible folder with a feed and a hidden subfolder with
    // one.
    let mut trees = Vec::new();
    for name in ["one", "two"] {
        let top = c
            .send("POST", "/api/v1/folders", &me, Some(json!({"name": name})))
            .await
            .body["id"]
            .as_i64()
            .unwrap();
        let private = c
            .send(
                "POST",
                "/api/v1/folders",
                &me,
                Some(json!({"name": "Private", "parent_id": top})),
            )
            .await
            .body["id"]
            .as_i64()
            .unwrap();
        c.follow(
            &me,
            json!({"url": format!("https://{name}.example/feed"), "folder_id": top}),
        )
        .await;
        c.follow(
            &me,
            json!({"url": format!("https://secret-{name}.example/feed"), "folder_id": private}),
        )
        .await;
        let r = c
            .send(
                "PATCH",
                &format!("/api/v1/folders/{private}"),
                &me,
                Some(json!({"hidden": true})),
            )
            .await;
        assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
        trees.push(top);
    }

    // Deleting the first unlocked (its feeds move to the top level), the
    // second locked with its feeds (the hidden one stays, at the top level).
    assert_eq!(c.unlock(&me, PASSWORD).await.status, StatusCode::OK);
    let r = c
        .send(
            "DELETE",
            &format!("/api/v1/folders/{}", trees[0]),
            &me,
            None,
        )
        .await;
    assert_eq!(r.status, StatusCode::NO_CONTENT);
    c.send("POST", "/api/v1/account/hidden/lock", &me, None)
        .await;
    let r = c
        .send(
            "DELETE",
            &format!("/api/v1/folders/{}?unsubscribe=true", trees[1]),
            &me,
            None,
        )
        .await;
    assert_eq!(r.status, StatusCode::NO_CONTENT);

    // Locked, only the visible feed that was kept shows.
    let lib = c.get("/api/v1/library", &me).await.body;
    let urls: Vec<&str> = lib["subscriptions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["url"].as_str().unwrap())
        .collect();
    assert_eq!(urls, ["https://one.example/feed"], "{lib:?}");
    assert!(lib["folders"].as_array().unwrap().is_empty());
    // Unlocked, both hidden feeds are there, hidden at the top level.
    assert_eq!(c.unlock(&me, PASSWORD).await.status, StatusCode::OK);
    let lib = c.get("/api/v1/library?include_hidden=true", &me).await.body;
    let mut hidden: Vec<(&str, &Value, &Value)> = lib["subscriptions"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|s| s["hidden"] == true)
        .map(|s| (s["url"].as_str().unwrap(), &s["folder_id"], &s["hidden"]))
        .collect();
    hidden.sort_by_key(|h| h.0);
    assert_eq!(
        hidden,
        [
            (
                "https://secret-one.example/feed",
                &Value::Null,
                &json!(true)
            ),
            (
                "https://secret-two.example/feed",
                &Value::Null,
                &json!(true)
            ),
        ],
        "{lib:?}"
    );
}

#[sqlx::test(migrator = "lumen_store::MIGRATOR")]
async fn locked_sessions_dont_see_rules_on_hidden_feeds(pool: sqlx::PgPool) {
    let c = Client::new(pool);
    let me = c.signup("myself").await;
    let shown = c
        .follow(&me, json!({"url": "https://shown.example/feed"}))
        .await;
    let secret = c
        .follow(
            &me,
            json!({"url": "https://secret.example/feed", "hidden": true}),
        )
        .await;
    let private = c
        .send(
            "POST",
            "/api/v1/folders",
            &me,
            Some(json!({"name": "Private"})),
        )
        .await
        .body["id"]
        .as_i64()
        .unwrap();
    c.send(
        "PATCH",
        &format!("/api/v1/folders/{private}"),
        &me,
        Some(json!({"hidden": true})),
    )
    .await;
    let rule = |name: &str, scope: Value| json!({"name": name, "scope": scope, "actions": [{"type": "star"}]});
    let shown_scope = json!({"kind": "feed", "id": shown["feed_id"]});
    let secret_scope = json!({"kind": "feed", "id": secret["feed_id"]});
    let private_scope = json!({"kind": "folder", "id": private});

    // Unlocked, rules can name hidden feeds and folders.
    assert_eq!(c.unlock(&me, PASSWORD).await.status, StatusCode::OK);
    let mut hidden_rules = Vec::new();
    for (name, scope) in [
        ("Shown rule", &shown_scope),
        ("Secret rule", &secret_scope),
        ("Private rule", &private_scope),
    ] {
        let r = c
            .send(
                "POST",
                "/api/v1/rules",
                &me,
                Some(rule(name, scope.clone())),
            )
            .await;
        assert_eq!(r.status, StatusCode::CREATED, "{:?}", r.body);
        if name != "Shown rule" {
            hidden_rules.push(r.body["id"].as_i64().unwrap());
        }
    }
    c.send("POST", "/api/v1/account/hidden/lock", &me, None)
        .await;

    // Locked: left out of the list and both exports.
    let r = c.get("/api/v1/rules", &me).await;
    assert_eq!(r.body.as_array().unwrap().len(), 1, "{:?}", r.body);
    assert_eq!(r.body[0]["name"], "Shown rule");
    for path in ["/api/v1/rules/export", "/api/v1/account/export"] {
        let r = c.get(path, &me).await;
        assert_eq!(r.status, StatusCode::OK, "{path}");
        assert!(r.text.contains("Shown rule"), "{path}");
        assert!(
            !r.text.contains("Secret rule") && !r.text.contains("Private rule"),
            "{path}: {}",
            r.text
        );
    }
    // By id: not found, and left as they were.
    for id in &hidden_rules {
        for (method, path, body) in [
            ("GET", format!("/api/v1/rules/{id}"), None),
            (
                "PUT",
                format!("/api/v1/rules/{id}"),
                Some(rule("Changed", json!({"kind": "all"}))),
            ),
            ("POST", format!("/api/v1/rules/{id}/run"), None),
            ("DELETE", format!("/api/v1/rules/{id}"), None),
        ] {
            let r = c.send(method, &path, &me, body).await;
            assert_eq!(r.status, StatusCode::NOT_FOUND, "{method} {path}");
        }
    }
    // As a scope: the same answer as a feed or folder you don't have.
    for (scope, unknown) in [
        (&secret_scope, json!({"kind": "feed", "id": 999_999})),
        (&private_scope, json!({"kind": "folder", "id": 999_999})),
    ] {
        let r = c
            .send("POST", "/api/v1/rules", &me, Some(rule("x", scope.clone())))
            .await;
        let foreign = c
            .send(
                "POST",
                "/api/v1/rules",
                &me,
                Some(rule("x", unknown.clone())),
            )
            .await;
        assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{:?}", r.body);
        assert_eq!(r.body, foreign.body);
        let r = c
            .send(
                "POST",
                "/api/v1/rules/import",
                &me,
                Some(json!({"rules": [rule("x", scope.clone())]})),
            )
            .await;
        let foreign = c
            .send(
                "POST",
                "/api/v1/rules/import",
                &me,
                Some(json!({"rules": [rule("x", unknown)]})),
            )
            .await;
        assert_eq!(
            r.body["errors"].as_array().unwrap().len(),
            1,
            "{:?}",
            r.body
        );
        assert_eq!(r.body, foreign.body);
    }
    let shown_rule = c.get("/api/v1/rules", &me).await.body[0]["id"].clone();
    let r = c
        .send(
            "PUT",
            &format!("/api/v1/rules/{shown_rule}"),
            &me,
            Some(rule("Shown rule", secret_scope.clone())),
        )
        .await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{:?}", r.body);

    // Unlocked, all three are there as they were.
    assert_eq!(c.unlock(&me, PASSWORD).await.status, StatusCode::OK);
    let r = c.get("/api/v1/rules", &me).await;
    let mut names: Vec<&str> = r
        .body
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["name"].as_str().unwrap())
        .collect();
    names.sort_unstable();
    assert_eq!(names, ["Private rule", "Secret rule", "Shown rule"]);
    let r = c.get("/api/v1/rules/export", &me).await;
    assert!(r.text.contains("Secret rule") && r.text.contains("Private rule"));
    let r = c
        .get(&format!("/api/v1/rules/{}", hidden_rules[0]), &me)
        .await;
    assert_eq!(r.status, StatusCode::OK);
}

#[sqlx::test(migrator = "lumen_store::MIGRATOR")]
async fn locked_opml_imports_reuse_their_own_folder(pool: sqlx::PgPool) {
    let c = Client::new(pool);
    let me = c.signup("myself").await;
    let news = c
        .send(
            "POST",
            "/api/v1/folders",
            &me,
            Some(json!({"name": "News"})),
        )
        .await
        .body["id"]
        .as_i64()
        .unwrap();
    c.send(
        "PATCH",
        &format!("/api/v1/folders/{news}"),
        &me,
        Some(json!({"hidden": true})),
    )
    .await;
    let opml = r#"<?xml version="1.0"?><opml version="2.0"><body>
        <outline text="News"><outline type="rss" text="A" xmlUrl="https://a.example/feed"/></outline>
        </body></opml>"#;

    // Locked: a folder of its own, made once however often the file is
    // imported.
    for _ in 0..3 {
        let r = c
            .send(
                "POST",
                "/api/v1/opml/import",
                &me,
                Some(json!({"opml": opml})),
            )
            .await;
        assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
    }
    let lib = c.get("/api/v1/library", &me).await.body;
    let folders = lib["folders"].as_array().unwrap();
    assert_eq!(folders.len(), 1, "{lib:?}");
    assert_ne!(folders[0]["id"], news);
    assert_eq!(lib["subscriptions"][0]["folder_id"], folders[0]["id"]);
    assert_eq!(c.unlock(&me, PASSWORD).await.status, StatusCode::OK);
    let lib = c.get("/api/v1/library?include_hidden=true", &me).await.body;
    assert_eq!(lib["folders"].as_array().unwrap().len(), 2, "{lib:?}");
}

/// An open `GET /api/v1/events` stream, read event by event.
struct EventStream {
    body: Body,
    buf: String,
}

impl EventStream {
    async fn open(c: &Client, who: &str) -> Self {
        let req = Request::builder()
            .uri("/api/v1/events")
            .header(header::COOKIE, who)
            .body(Body::empty())
            .unwrap();
        let resp = c.app.clone().oneshot(req).await.unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        Self {
            body: resp.into_body(),
            buf: String::new(),
        }
    }

    /// The next event: its name and data.
    async fn next(&mut self) -> (String, Value) {
        loop {
            if let Some(end) = self.buf.find("\n\n") {
                let block: String = self.buf.drain(..end + 2).collect();
                let mut name = None;
                let mut data = String::new();
                for line in block.lines() {
                    if let Some(v) = line.strip_prefix("event:") {
                        name = Some(v.trim().to_owned());
                    } else if let Some(v) = line.strip_prefix("data:") {
                        data.push_str(v.trim());
                    }
                }
                match name {
                    Some(name) => return (name, serde_json::from_str(&data).unwrap()),
                    None => continue,
                }
            }
            let frame = tokio::time::timeout(std::time::Duration::from_secs(10), self.body.frame())
                .await
                .expect("no event within 10 s")
                .expect("the stream ended")
                .unwrap();
            if let Ok(data) = frame.into_data() {
                self.buf.push_str(std::str::from_utf8(&data).unwrap());
            }
        }
    }

    /// The events before the marker `preferences_changed` with `version`,
    /// as `name` or `name data`.
    async fn until(&mut self, version: i64) -> Vec<String> {
        let mut out = Vec::new();
        loop {
            let (name, data) = self.next().await;
            if name == "preferences_changed" && data["version"] == version {
                return out;
            }
            let mut fields = data.as_object().unwrap().clone();
            fields.remove("type");
            out.push(if fields.is_empty() {
                name
            } else {
                format!("{name} {}", Value::Object(fields))
            });
        }
    }
}

/// A session with hidden feeds locked hears nothing about them on its event
/// stream: not their new entries or fetch status, nor what an unlocked
/// session of the same account does to their entries. Unlocking, locking
/// and the idle lock take effect on a stream that is already open.
#[sqlx::test(migrator = "lumen_store::MIGRATOR")]
async fn locked_event_streams_leave_out_hidden_feeds(pool: sqlx::PgPool) {
    use lumen_api::events::Event;

    let c = Client::new(pool);
    let locked = c.signup("myself").await;
    let shown = c
        .follow(&locked, json!({"url": "https://shown.example/feed"}))
        .await;
    let secret = c
        .follow(
            &locked,
            json!({"url": "https://secret.example/feed", "hidden": true}),
        )
        .await;
    let shown_feed = shown["feed_id"].as_i64().unwrap();
    let secret_feed = secret["feed_id"].as_i64().unwrap();
    let shown_entry = c.entries(shown_feed, "shown").await[0];
    let secret_entry = c.entries(secret_feed, "secret").await[0];
    let open = c.login("myself").await;
    assert_eq!(c.unlock(&open, PASSWORD).await.status, StatusCode::OK);
    let uid: i64 = sqlx::query_scalar("SELECT id FROM users WHERE username = 'myself'")
        .fetch_one(c.store.pool())
        .await
        .unwrap();
    let mut locked_stream = EventStream::open(&c, &locked).await;
    let mut open_stream = EventStream::open(&c, &open).await;
    let marker = |version: i64| c.events.send(uid, Event::PreferencesChanged { version });
    let added = |feed_id: i64| {
        c.events.send(
            uid,
            Event::EntriesAdded {
                feed_id,
                count: 2,
                stored_seq: 1,
            },
        );
    };

    // A refresh's events: only the shown feed's reach the locked session.
    added(secret_feed);
    added(shown_feed);
    c.events.send(
        uid,
        Event::FeedUpdated {
            feed_id: secret_feed,
        },
    );
    c.events.send(
        uid,
        Event::FeedRefreshed {
            feed_id: secret_feed,
            new_entries: Some(2),
            error: None,
        },
    );
    c.events.send(
        uid,
        Event::FeedUpdated {
            feed_id: shown_feed,
        },
    );
    marker(1);
    let shown_added =
        format!(r#"entries_added {{"count":2,"feed_id":{shown_feed},"stored_seq":1}}"#);
    let secret_added =
        format!(r#"entries_added {{"count":2,"feed_id":{secret_feed},"stored_seq":1}}"#);
    assert_eq!(
        locked_stream.until(1).await,
        [
            shown_added.clone(),
            format!(r#"feed_updated {{"feed_id":{shown_feed}}}"#),
        ]
    );
    assert_eq!(
        open_stream.until(1).await,
        [
            secret_added.clone(),
            shown_added.clone(),
            format!(r#"feed_updated {{"feed_id":{secret_feed}}}"#),
            format!(r#"feed_refreshed {{"error":null,"feed_id":{secret_feed},"new_entries":2}}"#),
            format!(r#"feed_updated {{"feed_id":{shown_feed}}}"#),
        ]
    );

    // The unlocked session reads, plays and highlights hidden entries: the
    // locked one hears only about the shown entry.
    let r = c
        .send(
            "POST",
            "/api/v1/entries/state",
            &open,
            Some(json!({"ids": [secret_entry, shown_entry], "read": true})),
        )
        .await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
    let r = c
        .send(
            "POST",
            "/api/v1/entries/state",
            &open,
            Some(json!({"ids": [secret_entry], "starred": true})),
        )
        .await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
    let r = c
        .send(
            "PUT",
            &format!("/api/v1/entries/{secret_entry}/playback"),
            &open,
            Some(json!({"position_secs": 30})),
        )
        .await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
    let r = c
        .send(
            "POST",
            &format!("/api/v1/entries/{secret_entry}/highlights"),
            &open,
            Some(json!({"quote": "secret", "start_offset": 0, "end_offset": 6})),
        )
        .await;
    assert_eq!(r.status, StatusCode::CREATED, "{:?}", r.body);
    marker(2);
    let both = sorted(vec![secret_entry, shown_entry]);
    assert_eq!(
        locked_stream.until(2).await,
        [format!(r#"entries_changed {{"ids":[{shown_entry}]}}"#)]
    );
    assert_eq!(
        open_stream.until(2).await,
        [
            format!(r#"entries_changed {{"ids":[{},{}]}}"#, both[0], both[1]),
            format!(r#"entries_changed {{"ids":[{secret_entry}]}}"#),
            format!(r#"playback_changed {{"entry_id":{secret_entry}}}"#),
            format!(r#"highlights_changed {{"entry_id":{secret_entry}}}"#),
        ]
    );

    // Unlocking the locked session lets its open stream hear about them.
    assert_eq!(c.unlock(&locked, PASSWORD).await.status, StatusCode::OK);
    added(secret_feed);
    marker(3);
    assert_eq!(
        locked_stream.until(3).await,
        ["hidden_changed".to_owned(), secret_added.clone()]
    );
    assert_eq!(
        open_stream.until(3).await,
        ["hidden_changed".to_owned(), secret_added.clone()]
    );

    // Locking the other one stops it.
    let r = c
        .send("POST", "/api/v1/account/hidden/lock", &open, None)
        .await;
    assert_eq!(r.status, StatusCode::NO_CONTENT);
    added(secret_feed);
    marker(4);
    assert_eq!(
        locked_stream.until(4).await,
        ["hidden_changed".to_owned(), secret_added.clone()]
    );
    assert_eq!(open_stream.until(4).await, ["hidden_changed"]);

    // The idle lock (no request, no event) takes effect too.
    sqlx::query("UPDATE sessions SET hidden_until = now() + interval '1 second'")
        .execute(c.store.pool())
        .await
        .unwrap();
    c.events.send(uid, Event::HiddenChanged);
    added(secret_feed);
    marker(5);
    assert_eq!(
        locked_stream.until(5).await,
        ["hidden_changed".to_owned(), secret_added.clone()]
    );
    tokio::time::sleep(std::time::Duration::from_millis(1500)).await;
    added(secret_feed);
    marker(6);
    assert!(locked_stream.until(6).await.is_empty());
    open_stream.until(6).await;

    // A feed hidden while the stream is open is left out from then on.
    let r = c
        .send(
            "PATCH",
            &format!("/api/v1/subscriptions/{}", shown["id"]),
            &open,
            Some(json!({"hidden": true})),
        )
        .await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
    added(shown_feed);
    marker(7);
    assert_eq!(locked_stream.until(7).await, ["library_changed"]);
    assert_eq!(open_stream.until(7).await, ["library_changed"]);
}

/// A locked session can't tell its hidden folders and subscriptions from
/// someone else's: naming one answers exactly as naming another account's
/// does. Before, a hidden folder as a parent or destination was a
/// 404 and someone else's a 422, and a hidden id in the path was refused
/// before the body was checked while someone else's was not.
#[sqlx::test(migrator = "lumen_store::MIGRATOR")]
async fn locked_sessions_cant_tell_hidden_from_someone_elses(pool: sqlx::PgPool) {
    let c = Client::new(pool);
    let me = c.signup("myself").await;
    let r = c
        .send(
            "PUT",
            "/api/v1/admin/settings",
            &me,
            Some(json!({"registration": "open"})),
        )
        .await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
    let other = c.signup("someone").await;

    let shown = c
        .follow(&me, json!({"url": "https://shown.example/feed"}))
        .await["id"]
        .as_i64()
        .unwrap();
    let hidden_sub = c
        .follow(
            &me,
            json!({"url": "https://secret.example/feed", "hidden": true}),
        )
        .await["id"]
        .as_i64()
        .unwrap();
    let theirs_sub = c
        .follow(&other, json!({"url": "https://theirs.example/feed"}))
        .await["id"]
        .as_i64()
        .unwrap();
    let folder = |who: String, name: &'static str| {
        let c = &c;
        async move {
            let r = c
                .send("POST", "/api/v1/folders", &who, Some(json!({"name": name})))
                .await;
            assert_eq!(r.status, StatusCode::CREATED, "{:?}", r.body);
            r.body["id"].as_i64().unwrap()
        }
    };
    let visible = folder(me.clone(), "Shown").await;
    let hidden = folder(me.clone(), "Private").await;
    let theirs = folder(other.clone(), "Theirs").await;
    let r = c
        .send(
            "PATCH",
            &format!("/api/v1/folders/{hidden}"),
            &me,
            Some(json!({"hidden": true})),
        )
        .await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);

    // Each request once with the hidden id, once with the other account's:
    // the same answer, status and body.
    let same = |method: &'static str, hidden_req: (String, Value), theirs_req: (String, Value)| {
        let (c, me) = (&c, &me);
        async move {
            let a = c.send(method, &hidden_req.0, me, Some(hidden_req.1)).await;
            let b = c.send(method, &theirs_req.0, me, Some(theirs_req.1)).await;
            assert_eq!(
                (a.status, &a.body),
                (b.status, &b.body),
                "{method} {}",
                hidden_req.0
            );
            a.status
        }
    };
    // A hidden folder named as a parent or destination.
    for (method, path, key) in [
        ("POST", "/api/v1/folders".to_owned(), "parent_id"),
        ("PATCH", format!("/api/v1/folders/{visible}"), "parent_id"),
        (
            "PATCH",
            format!("/api/v1/subscriptions/{shown}"),
            "folder_id",
        ),
    ] {
        let body = |id: i64| json!({"name": "Inside", key: id});
        let status = same(method, (path.clone(), body(hidden)), (path, body(theirs))).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    }
    let follow = |id: i64| json!({"url": "https://new.example/feed", "folder_id": id});
    let path = "/api/v1/subscriptions".to_owned();
    let status = same(
        "POST",
        (path.clone(), follow(hidden)),
        (path, follow(theirs)),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    let mv = |id: i64| json!({"ids": [shown], "action": {"op": "move", "folder_id": id}});
    let path = "/api/v1/subscriptions/bulk".to_owned();
    let status = same("POST", (path.clone(), mv(hidden)), (path, mv(theirs))).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);

    // A hidden folder or subscription changed by id, with a body that is
    // wrong anyway: not found, as someone else's.
    let bad_color = json!({"color": "not a colour"});
    let status = same(
        "PATCH",
        (format!("/api/v1/folders/{hidden}"), bad_color.clone()),
        (format!("/api/v1/folders/{theirs}"), bad_color),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let bad_interval = json!({"refresh_interval_secs": 1});
    let status = same(
        "PATCH",
        (
            format!("/api/v1/subscriptions/{hidden_sub}"),
            bad_interval.clone(),
        ),
        (format!("/api/v1/subscriptions/{theirs_sub}"), bad_interval),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let interval = |id: i64| json!({"ids": [id], "action": {"op": "set_interval", "refresh_interval_secs": 1}});
    let path = "/api/v1/subscriptions/bulk".to_owned();
    let status = same(
        "POST",
        (path.clone(), interval(hidden_sub)),
        (path, interval(theirs_sub)),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // Unlocked, the hidden ones are the session's own again.
    assert_eq!(c.unlock(&me, PASSWORD).await.status, StatusCode::OK);
    let r = c
        .send(
            "PATCH",
            &format!("/api/v1/subscriptions/{shown}"),
            &me,
            Some(json!({"folder_id": hidden})),
        )
        .await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
    // Someone else's stay out of reach.
    let r = c
        .send(
            "PATCH",
            &format!("/api/v1/folders/{theirs}"),
            &me,
            Some(json!({"name": "Mine now"})),
        )
        .await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
}
