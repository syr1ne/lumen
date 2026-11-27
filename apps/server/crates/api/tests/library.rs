//! End-to-end tests of library management: feed and folder settings, bulk
//! changes, refresh, stats and undo (restore), against a real Postgres
//! database (`DATABASE_URL`; each test gets its own database).

use std::sync::Arc;

use axum::{
    Router,
    body::Body,
    http::{Request, StatusCode, header},
};
use http_body_util::BodyExt;
use lumen_api::{ApiConfig, AppState, events::Events, router};
use lumen_core::{FetchSettings, Fetcher, Guard, PrivateNetworks};
use lumen_store::{NewEntry, Store};
use serde_json::{Value, json};
use tokio::sync::Notify;
use tower::ServiceExt;

struct Client {
    app: Router,
    store: Store,
}

struct Reply {
    status: StatusCode,
    body: Value,
}

impl Client {
    fn new(pool: sqlx::PgPool) -> Self {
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
        Self {
            app: router(state),
            store,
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
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        Reply {
            status,
            body: serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        }
    }

    async fn signup(&self, email: &str) -> String {
        let req = Request::builder()
            .method("POST")
            .uri("/api/v1/auth/signup")
            .header("sec-fetch-site", "same-origin")
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(
                json!({ "email": email, "password": "a long password" }).to_string(),
            ))
            .unwrap();
        let resp = self.app.clone().oneshot(req).await.unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        let cookie = resp.headers()[header::SET_COOKIE].to_str().unwrap();
        cookie.split(';').next().unwrap().to_owned()
    }

    /// An admin and a second account (registration opened).
    async fn two_users(&self) -> (String, String) {
        let admin = self.signup("owner@example.com").await;
        let r = self
            .send(
                "PUT",
                "/api/v1/admin/settings",
                &admin,
                Some(json!({"registration": "open"})),
            )
            .await;
        assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
        let other = self.signup("other@example.com").await;
        (admin, other)
    }

    /// Follows `url`; returns the subscription.
    async fn follow(&self, who: &str, url: &str, extra: Value) -> Value {
        let mut body = json!({ "url": url });
        body.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        let r = self
            .send("POST", "/api/v1/subscriptions", who, Some(body))
            .await;
        assert_eq!(r.status, StatusCode::CREATED, "{:?}", r.body);
        r.body
    }

    async fn folder(&self, who: &str, name: &str, parent: Option<i64>) -> i64 {
        let r = self
            .send(
                "POST",
                "/api/v1/folders",
                who,
                Some(json!({"name": name, "parent_id": parent})),
            )
            .await;
        assert_eq!(r.status, StatusCode::CREATED, "{:?}", r.body);
        r.body["id"].as_i64().unwrap()
    }

    async fn folder_in(&self, who: &str, name: &str, category: i64) -> i64 {
        let r = self
            .send(
                "POST",
                "/api/v1/folders",
                who,
                Some(json!({"name": name, "category": category})),
            )
            .await;
        assert_eq!(r.status, StatusCode::CREATED, "{:?}", r.body);
        assert_eq!(r.body["category"], category);
        r.body["id"].as_i64().unwrap()
    }

    async fn library(&self, who: &str) -> Value {
        self.send("GET", "/api/v1/library", who, None).await.body
    }

    async fn bulk(&self, who: &str, ids: &[i64], action: Value) -> Reply {
        self.send(
            "POST",
            "/api/v1/subscriptions/bulk",
            who,
            Some(json!({"ids": ids, "action": action})),
        )
        .await
    }
}

fn subs(library: &Value) -> &Vec<Value> {
    library["subscriptions"].as_array().unwrap()
}

#[sqlx::test(migrator = "lumen_store::MIGRATOR")]
async fn bulk_changes_are_scoped_and_capped(pool: sqlx::PgPool) {
    let c = Client::new(pool);
    let (me, other) = c.two_users().await;
    let a = c.follow(&me, "https://a.example/feed", json!({})).await;
    let b = c.follow(&me, "https://b.example/feed", json!({})).await;
    let theirs = c.follow(&other, "https://a.example/feed", json!({})).await;
    let ids = [a["id"].as_i64().unwrap(), b["id"].as_i64().unwrap()];
    let folder = c.folder(&me, "News", None).await;

    let r = c
        .bulk(&me, &ids, json!({"op": "move", "folder_id": folder}))
        .await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
    assert_eq!(r.body["count"], 2);
    for s in subs(&c.library(&me).await) {
        assert_eq!(s["folder_id"], folder);
    }

    // Another user's subscription id, or their folder: refused, unchanged.
    let mixed = [ids[0], theirs["id"].as_i64().unwrap()];
    let r = c
        .bulk(&me, &mixed, json!({"op": "set_view", "view_type": 2}))
        .await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    let r = c.bulk(&other, &ids, json!({"op": "unsubscribe"})).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    let their_folder = c.folder(&other, "Theirs", None).await;
    let r = c
        .bulk(&me, &ids, json!({"op": "move", "folder_id": their_folder}))
        .await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(subs(&c.library(&me).await)[0]["view_type"], 0);

    // Caps and validation.
    let many: Vec<i64> = (1..=1001).collect();
    let r = c.bulk(&me, &many, json!({"op": "refresh"})).await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    let r = c
        .bulk(
            &me,
            &ids,
            json!({"op": "set_interval", "refresh_interval_secs": 5}),
        )
        .await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    let r = c
        .bulk(&me, &ids, json!({"op": "set_view", "view_type": 9}))
        .await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);

    // Settings. A new category moves the feeds out of the Articles folder.
    for action in [
        json!({"op": "set_interval", "refresh_interval_secs": 900}),
        json!({"op": "set_paused", "paused": true}),
        json!({"op": "set_full_text", "full_text": true}),
        json!({"op": "set_view", "view_type": 3}),
    ] {
        let r = c.bulk(&me, &ids, action).await;
        assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
    }
    for s in subs(&c.library(&me).await) {
        assert_eq!(s["refresh_interval_secs"], 900);
        assert_eq!(s["paused"], true);
        assert_eq!(s["full_text"], true);
        assert_eq!(s["hidden"], false);
        assert_eq!(s["view_type"], 3);
        assert_eq!(s["folder_id"], Value::Null);
    }
    // Moving them back into the Articles folder: refused (422).
    let r = c
        .bulk(&me, &ids, json!({"op": "move", "folder_id": folder}))
        .await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{:?}", r.body);
    // The other user's subscription to the same feed is untouched.
    let their_library = c.library(&other).await;
    let theirs_now = &subs(&their_library)[0];
    assert_eq!(theirs_now["paused"], false);
    assert_eq!(theirs_now["view_type"], 0);

    // Paused feeds aren't refreshed.
    let r = c.bulk(&me, &ids, json!({"op": "refresh"})).await;
    assert_eq!(r.body["count"], 0);

    // Hidden: gone from the library, and their ids are unknown while
    // hidden feeds are locked.
    let r = c
        .bulk(&me, &ids[..1], json!({"op": "set_hidden", "hidden": true}))
        .await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
    assert_eq!(subs(&c.library(&me).await).len(), 1);
    let r = c.bulk(&me, &ids, json!({"op": "unsubscribe"})).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    let r = c.bulk(&me, &ids[1..], json!({"op": "unsubscribe"})).await;
    assert_eq!(r.body["count"], 1);
    assert!(subs(&c.library(&me).await).is_empty());
}

#[sqlx::test(migrator = "lumen_store::MIGRATOR")]
async fn unsubscribe_then_restore_keeps_settings_and_state(pool: sqlx::PgPool) {
    let c = Client::new(pool);
    let me = c.signup("me@example.com").await;
    let folder = c.folder_in(&me, "Tech", 1).await;
    let sub = c
        .follow(
            &me,
            "https://a.example/feed",
            json!({"folder_id": folder, "title": "Mine", "view_type": 1}),
        )
        .await;
    let id = sub["id"].as_i64().unwrap();
    let feed = sub["feed_id"].as_i64().unwrap();
    let r = c
        .send(
            "PATCH",
            &format!("/api/v1/subscriptions/{id}"),
            &me,
            Some(
                json!({"refresh_interval_secs": 3600, "paused": true, "full_text": false,
                        "sort_order": 7.5}),
            ),
        )
        .await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
    let snapshot = r.body;
    let ids = c
        .store
        .insert_entries(
            feed,
            &[NewEntry {
                guid: "g".into(),
                dedupe_hash: "h".into(),
                title: Some("Saved".into()),
                ..Default::default()
            }],
        )
        .await
        .unwrap();
    c.send(
        "POST",
        "/api/v1/entries/state",
        &me,
        Some(json!({"ids": ids, "read": true})),
    )
    .await;

    let r = c
        .send("DELETE", &format!("/api/v1/subscriptions/{id}"), &me, None)
        .await;
    assert_eq!(r.status, StatusCode::NO_CONTENT);

    let r = c
        .send(
            "POST",
            "/api/v1/subscriptions/restore",
            &me,
            Some(json!({"subscriptions": [{
                "url": snapshot["url"], "folder_id": snapshot["folder_id"],
                "title": snapshot["custom_title"], "view_type": snapshot["view_type"],
                "sort_order": snapshot["sort_order"],
                "refresh_interval_secs": snapshot["refresh_interval_secs"],
                "paused": snapshot["paused"], "full_text": snapshot["full_text"],
                "hidden": snapshot["hidden"],
            }]})),
        )
        .await;
    assert_eq!(r.status, StatusCode::CREATED, "{:?}", r.body);
    let back = &r.body[0];
    assert_eq!(back["feed_id"], feed);
    assert_eq!(back["folder_id"], folder);
    assert_eq!(back["title"], "Mine");
    assert_eq!(back["view_type"], 1);
    assert_eq!(back["sort_order"], 7.5);
    assert_eq!(back["refresh_interval_secs"], 3600);
    assert_eq!(back["paused"], true);
    assert_eq!(back["full_text"], false);
    // The read state was never removed.
    assert_eq!(back["unread_count"], 0);

    // Restoring again skips what's already followed; bad input is refused.
    let r = c
        .send(
            "POST",
            "/api/v1/subscriptions/restore",
            &me,
            Some(json!({"subscriptions": [{"url": snapshot["url"], "view_type": 0}]})),
        )
        .await;
    assert_eq!(r.body, json!([]));
    let r = c
        .send(
            "POST",
            "/api/v1/subscriptions/restore",
            &me,
            Some(json!({"subscriptions": [{"url": "file:///etc/passwd", "view_type": 0}]})),
        )
        .await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
}

#[sqlx::test(migrator = "lumen_store::MIGRATOR")]
async fn folder_settings_delete_and_restore(pool: sqlx::PgPool) {
    let c = Client::new(pool);
    let (me, other) = c.two_users().await;
    let top = c.folder(&me, "Top", None).await;
    let child = c.folder(&me, "Child", Some(top)).await;
    let r = c
        .send(
            "PATCH",
            &format!("/api/v1/folders/{top}"),
            &me,
            Some(json!({"icon": "🦀", "color": "blue", "category": 2,
                        "refresh_interval_secs": 1800})),
        )
        .await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
    assert_eq!(r.body["icon"], "🦀");
    assert_eq!(r.body["category"], 2);
    // A subfolder has its parent's category, and can't change it alone.
    let lib = c.library(&me).await;
    let child_now = lib["folders"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["id"] == child)
        .unwrap()
        .clone();
    assert_eq!(child_now["category"], 2);
    let r = c
        .send(
            "PATCH",
            &format!("/api/v1/folders/{child}"),
            &me,
            Some(json!({"category": 4})),
        )
        .await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    let r = c
        .send(
            "PATCH",
            &format!("/api/v1/folders/{top}"),
            &me,
            Some(json!({"color": "chartreuse"})),
        )
        .await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    // How its timeline looks: set, refused when unknown, cleared.
    let r = c
        .send(
            "PATCH",
            &format!("/api/v1/folders/{top}"),
            &me,
            Some(json!({"entry_order": "oldest", "pictures_layout": "grid"})),
        )
        .await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
    assert_eq!(r.body["entry_order"], "oldest");
    assert_eq!(r.body["pictures_layout"], "grid");
    assert_eq!(r.body["color"], "blue");
    for bad in [
        json!({"entry_order": "random"}),
        json!({"pictures_layout": "list"}),
    ] {
        let r = c
            .send("PATCH", &format!("/api/v1/folders/{top}"), &me, Some(bad))
            .await;
        assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    }
    let r = c
        .send(
            "PATCH",
            &format!("/api/v1/folders/{top}"),
            &me,
            Some(json!({"entry_order": null})),
        )
        .await;
    assert_eq!(r.body["entry_order"], Value::Null);
    assert_eq!(r.body["pictures_layout"], "grid");
    let r = c
        .send(
            "PATCH",
            &format!("/api/v1/folders/{top}"),
            &other,
            Some(json!({"icon": "x"})),
        )
        .await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);

    // A subscription in the child folder gets the folder's category; another
    // category is refused.
    let r = c
        .send(
            "POST",
            "/api/v1/subscriptions",
            &me,
            Some(json!({"url": "https://b.example/feed", "folder_id": child, "view_type": 0})),
        )
        .await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{:?}", r.body);
    let sub = c
        .follow(&me, "https://a.example/feed", json!({"folder_id": child}))
        .await;
    assert_eq!(sub["view_type"], 2);
    let feed = sub["feed_id"].as_i64().unwrap();
    c.store
        .insert_entries(
            feed,
            &[NewEntry {
                guid: "g".into(),
                dedupe_hash: "h".into(),
                ..Default::default()
            }],
        )
        .await
        .unwrap();
    let all = c.send("GET", "/api/v1/entries?view=2", &me, None).await;
    assert_eq!(all.body["entries"].as_array().unwrap().len(), 1);
    let inside = c
        .send(
            "GET",
            &format!("/api/v1/entries?folder_id={top}"),
            &me,
            None,
        )
        .await;
    assert_eq!(inside.body["entries"].as_array().unwrap().len(), 1);

    // Refresh: the folder's feeds (another user's folder is not found).
    let r = c
        .send(
            "POST",
            "/api/v1/refresh",
            &me,
            Some(json!({"folder_id": top})),
        )
        .await;
    assert_eq!(r.status, StatusCode::ACCEPTED);
    assert_eq!(r.body["queued"], 1);
    let r = c
        .send(
            "POST",
            "/api/v1/refresh",
            &other,
            Some(json!({"folder_id": top})),
        )
        .await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    let r = c
        .send("POST", "/api/v1/refresh", &other, Some(json!({})))
        .await;
    assert_eq!(r.body["queued"], 0);

    // Stats.
    let r = c
        .send("GET", "/api/v1/subscriptions/stats", &me, None)
        .await;
    assert_eq!(r.body[0]["subscription_id"], sub["id"]);

    // Delete with its feeds, then undo.
    let lib = c.library(&me).await;
    let r = c
        .send(
            "DELETE",
            &format!("/api/v1/folders/{top}?unsubscribe=true"),
            &me,
            None,
        )
        .await;
    assert_eq!(r.status, StatusCode::NO_CONTENT);
    let after = c.library(&me).await;
    assert!(after["folders"].as_array().unwrap().is_empty());
    assert!(subs(&after).is_empty());

    let r = c
        .send(
            "POST",
            "/api/v1/folders/restore",
            &me,
            Some(json!({"folders": lib["folders"]})),
        )
        .await;
    assert_eq!(r.status, StatusCode::CREATED, "{:?}", r.body);
    let map: std::collections::HashMap<i64, i64> = r.body["folders"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| (p["old_id"].as_i64().unwrap(), p["new_id"].as_i64().unwrap()))
        .collect();
    let restored = c.library(&me).await;
    let folders = restored["folders"].as_array().unwrap();
    assert_eq!(folders.len(), 2);
    let new_top = folders.iter().find(|f| f["id"] == map[&top]).unwrap();
    assert_eq!(new_top["icon"], "🦀");
    assert_eq!(new_top["color"], "blue");
    assert_eq!(new_top["category"], 2);
    assert_eq!(new_top["hidden"], false);
    let new_child = folders.iter().find(|f| f["id"] == map[&child]).unwrap();
    assert_eq!(new_child["parent_id"], map[&top]);

    let r = c
        .send(
            "POST",
            "/api/v1/subscriptions/restore",
            &me,
            Some(
                json!({"subscriptions": [{"url": sub["url"], "folder_id": map[&child],
                                            "view_type": 2}]}),
            ),
        )
        .await;
    assert_eq!(r.status, StatusCode::CREATED, "{:?}", r.body);
    assert_eq!(r.body[0]["folder_id"], map[&child]);
}

#[sqlx::test(migrator = "lumen_store::MIGRATOR")]
async fn folder_delete_keeping_feeds_can_be_undone(pool: sqlx::PgPool) {
    let c = Client::new(pool);
    let me = c.signup("me@example.com").await;
    let top = c.folder(&me, "Top", None).await;
    let sub = c
        .follow(&me, "https://a.example/feed", json!({"folder_id": top}))
        .await;
    let lib = c.library(&me).await;
    c.send("DELETE", &format!("/api/v1/folders/{top}"), &me, None)
        .await;
    assert_eq!(subs(&c.library(&me).await)[0]["folder_id"], Value::Null);
    let r = c
        .send(
            "POST",
            "/api/v1/folders/restore",
            &me,
            Some(json!({"folders": lib["folders"],
                        "subscriptions": [{"subscription_id": sub["id"], "folder_id": top},
                                          {"subscription_id": 999_999, "folder_id": top}]})),
        )
        .await;
    assert_eq!(r.status, StatusCode::CREATED, "{:?}", r.body);
    let new_top = r.body["folders"][0]["new_id"].clone();
    assert_eq!(subs(&c.library(&me).await)[0]["folder_id"], new_top);
}

#[sqlx::test(migrator = "lumen_store::MIGRATOR")]
async fn refetch_queues_a_reported_job_and_is_rate_limited(pool: sqlx::PgPool) {
    let c = Client::new(pool);
    let (me, other) = c.two_users().await;
    let sub = c
        .follow(&me, "https://example.com/feed.xml", json!({}))
        .await;
    let id = sub["id"].as_i64().unwrap();
    let feed = sub["feed_id"].as_i64().unwrap();
    // Drop the first-fetch job subscribing queued.
    c.store
        .claim_jobs("test", 100, std::time::Duration::from_secs(600))
        .await
        .unwrap();

    let path = format!("/api/v1/subscriptions/{id}/refresh?force=true");
    let r = c.send("POST", &path, &me, None).await;
    assert_eq!(r.status, StatusCode::ACCEPTED, "{:?}", r.body);
    let jobs = c
        .store
        .claim_jobs("test", 100, std::time::Duration::from_secs(600))
        .await
        .unwrap();
    assert_eq!(jobs.len(), 1);
    assert_eq!(jobs[0].payload["feed_id"], feed);
    assert_eq!(jobs[0].payload["force"], true);
    assert!(jobs[0].payload["report_to"].as_i64().is_some());

    // Someone else's subscription isn't there.
    let r = c.send("POST", &path, &other, None).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);

    // Fetched a moment ago: not again yet.
    c.store
        .record_not_modified(feed, chrono::Utc::now() + chrono::Duration::hours(1))
        .await
        .unwrap();
    let r = c.send("POST", &path, &me, None).await;
    assert_eq!(r.status, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(r.body["error"], "rate_limited");
}
