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

    async fn signup(&self, username: &str) -> String {
        let req = Request::builder()
            .method("POST")
            .uri("/api/v1/auth/signup")
            .header("sec-fetch-site", "same-origin")
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(
                json!({ "username": username, "password": "a long password" }).to_string(),
            ))
            .unwrap();
        let resp = self.app.clone().oneshot(req).await.unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        let cookie = resp.headers()[header::SET_COOKIE].to_str().unwrap();
        cookie.split(';').next().unwrap().to_owned()
    }

    /// An admin and a second account (registration opened).
    async fn two_users(&self) -> (String, String) {
        let admin = self.signup("owner").await;
        let r = self
            .send(
                "PUT",
                "/api/v1/admin/settings",
                &admin,
                Some(json!({"registration": "open"})),
            )
            .await;
        assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
        let other = self.signup("other").await;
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
    let me = c.signup("myself").await;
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
    let me = c.signup("myself").await;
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

/// Another account's subscriptions, folders, entries, highlights, rules,
/// sessions and push devices can't be read or changed by id, used as a
/// folder or a rule's scope, or swept up by bulk changes and undo: each is
/// "not found" or refused, and stays as it was.
#[sqlx::test(migrator = "lumen_store::MIGRATOR")]
async fn ids_from_another_account_reach_nothing(pool: sqlx::PgPool) {
    let c = Client::new(pool);
    let (a, b) = c.two_users().await;
    // A's things.
    let folder = c.folder(&a, "Mine", None).await;
    let sub = c
        .follow(
            &a,
            "https://a-only.example/feed",
            json!({"folder_id": folder}),
        )
        .await;
    let sub_id = sub["id"].as_i64().unwrap();
    let feed_id = sub["feed_id"].as_i64().unwrap();
    let entry = c
        .store
        .insert_entries(
            feed_id,
            &[NewEntry {
                guid: "a1".into(),
                dedupe_hash: "a1".into(),
                title: Some("A's story".into()),
                ..Default::default()
            }],
        )
        .await
        .unwrap()[0];
    let r = c
        .send(
            "POST",
            &format!("/api/v1/entries/{entry}/highlights"),
            &a,
            Some(json!({"quote": "story", "start_offset": 0, "end_offset": 5, "note": "a's note"})),
        )
        .await;
    assert_eq!(r.status, StatusCode::CREATED, "{:?}", r.body);
    let highlight = r.body["id"].as_i64().unwrap();
    let r = c
        .send(
            "POST",
            "/api/v1/rules",
            &a,
            Some(json!({"name": "A's rule", "actions": [{"type": "star"}]})),
        )
        .await;
    assert_eq!(r.status, StatusCode::CREATED, "{:?}", r.body);
    let rule = r.body["id"].as_i64().unwrap();
    let a_session = c.send("GET", "/api/v1/auth/session", &a, None).await.body["session_id"]
        .as_i64()
        .unwrap();

    // B's own folder and feed, for moves.
    let b_folder = c.folder(&b, "Theirs", None).await;
    let b_sub = c.follow(&b, "https://b-only.example/feed", json!({})).await["id"]
        .as_i64()
        .unwrap();

    let refused = |r: &Reply| {
        matches!(
            r.status,
            StatusCode::NOT_FOUND | StatusCode::UNPROCESSABLE_ENTITY | StatusCode::FORBIDDEN
        )
    };
    for (method, path, body) in [
        (
            "PATCH",
            format!("/api/v1/subscriptions/{sub_id}"),
            Some(json!({"title": "x"})),
        ),
        ("DELETE", format!("/api/v1/subscriptions/{sub_id}"), None),
        (
            "POST",
            format!("/api/v1/subscriptions/{sub_id}/refresh"),
            None,
        ),
        (
            "PATCH",
            format!("/api/v1/folders/{folder}"),
            Some(json!({"name": "x"})),
        ),
        ("DELETE", format!("/api/v1/folders/{folder}"), None),
        ("GET", format!("/api/v1/entries/{entry}"), None),
        ("GET", format!("/api/v1/entries/{entry}/highlights"), None),
        ("GET", format!("/api/v1/entries/{entry}/playback"), None),
        (
            "PUT",
            format!("/api/v1/entries/{entry}/playback"),
            Some(json!({"position_secs": 3})),
        ),
        ("POST", format!("/api/v1/entries/{entry}/fulltext"), None),
        (
            "POST",
            format!("/api/v1/entries/{entry}/highlights"),
            Some(json!({"quote": "story", "start_offset": 0, "end_offset": 5})),
        ),
        (
            "PATCH",
            format!("/api/v1/highlights/{highlight}"),
            Some(json!({"note": "x"})),
        ),
        ("DELETE", format!("/api/v1/highlights/{highlight}"), None),
        ("GET", format!("/api/v1/rules/{rule}"), None),
        (
            "PUT",
            format!("/api/v1/rules/{rule}"),
            Some(json!({"name": "x", "actions": [{"type": "star"}]})),
        ),
        ("DELETE", format!("/api/v1/rules/{rule}"), None),
        ("POST", format!("/api/v1/rules/{rule}/run"), None),
        (
            "POST",
            "/api/v1/rules/test".to_owned(),
            Some(json!({"entry_id": entry})),
        ),
        (
            "POST",
            "/api/v1/rules".to_owned(),
            Some(
                json!({"name": "x", "scope": {"kind": "folder", "id": folder},
                        "actions": [{"type": "star"}]}),
            ),
        ),
        (
            "DELETE",
            format!("/api/v1/account/sessions/{a_session}"),
            None,
        ),
        (
            "POST",
            "/api/v1/folders".to_owned(),
            Some(json!({"name": "x", "parent_id": folder})),
        ),
        (
            "PATCH",
            format!("/api/v1/folders/{b_folder}"),
            Some(json!({"parent_id": folder})),
        ),
        (
            "PATCH",
            format!("/api/v1/subscriptions/{b_sub}"),
            Some(json!({"folder_id": folder})),
        ),
        (
            "POST",
            "/api/v1/subscriptions".to_owned(),
            Some(json!({"url": "https://new.example/feed", "folder_id": folder})),
        ),
        (
            "POST",
            "/api/v1/subscriptions/bulk".to_owned(),
            Some(json!({"ids": [sub_id], "action": {"op": "unsubscribe"}})),
        ),
        (
            "POST",
            "/api/v1/subscriptions/bulk".to_owned(),
            Some(json!({"ids": [b_sub], "action": {"op": "move", "folder_id": folder}})),
        ),
        (
            "POST",
            "/api/v1/refresh".to_owned(),
            Some(json!({"folder_id": folder})),
        ),
        ("GET", format!("/api/v1/opml?folder={folder}"), None),
    ] {
        let r = c.send(method, &path, &b, body).await;
        assert!(refused(&r), "{method} {path}: {} {:?}", r.status, r.body);
        let text = r.body.to_string();
        assert!(
            !text.contains("a's note") && !text.contains("A's story"),
            "{method} {path}"
        );
    }

    // State changes and marks skip what B can't see.
    let r = c
        .send(
            "POST",
            "/api/v1/entries/state",
            &b,
            Some(json!({"ids": [entry], "starred": true, "hidden": true})),
        )
        .await;
    assert_eq!(r.body["ids"], json!([]));
    let r = c
        .send(
            "POST",
            "/api/v1/playback/import",
            &b,
            Some(json!({"items": [{"entry_id": entry, "position_secs": 3}]})),
        )
        .await;
    assert_eq!(r.body["imported"], 0);
    let r = c
        .send(
            "POST",
            "/api/v1/entries/mark-read",
            &b,
            Some(json!({"scope": "feed", "id": feed_id})),
        )
        .await;
    assert_eq!(r.body["count"], 0);
    // Undo can't move A's subscription into a folder B restores.
    let r = c
        .send(
            "POST",
            "/api/v1/folders/restore",
            &b,
            Some(json!({"folders": [{"id": 1, "name": "R"}],
                        "subscriptions": [{"subscription_id": sub_id, "folder_id": 1}]})),
        )
        .await;
    assert_eq!(r.status, StatusCode::CREATED, "{:?}", r.body);

    // A's things are as they were.
    let lib = c.library(&a).await;
    assert_eq!(subs(&lib).len(), 1);
    assert_eq!(subs(&lib)[0]["folder_id"], folder);
    assert!(subs(&lib)[0]["custom_title"].is_null());
    assert_eq!(lib["folders"][0]["name"], "Mine");
    let e = c
        .send("GET", &format!("/api/v1/entries/{entry}"), &a, None)
        .await;
    assert!(e.body["starred_at"].is_null() && e.body["hidden_at"].is_null());
    let h = c
        .send(
            "GET",
            &format!("/api/v1/entries/{entry}/highlights"),
            &a,
            None,
        )
        .await;
    assert_eq!(h.body["items"][0]["note"], "a's note");
    let r = c
        .send("GET", &format!("/api/v1/rules/{rule}"), &a, None)
        .await;
    assert_eq!(r.body["name"], "A's rule");
    assert_eq!(
        c.send("GET", "/api/v1/auth/session", &a, None).await.status,
        StatusCode::OK
    );
    // And B's lists hold none of it.
    for path in [
        "/api/v1/entries",
        "/api/v1/highlights",
        "/api/v1/rules",
        "/api/v1/playback",
    ] {
        let r = c.send("GET", path, &b, None).await;
        let text = r.body.to_string();
        assert!(
            !text.contains("A's story") && !text.contains("a's note"),
            "{path}: {text}"
        );
    }
}

/// A drag between the sidebar's categories (ADR 0021): a folder moves and
/// takes the new category with everything inside in one PATCH, and a feed
/// changes category and folder in one PATCH.
#[sqlx::test(migrator = "lumen_store::MIGRATOR")]
async fn folders_and_feeds_move_between_categories(pool: sqlx::PgPool) {
    let c = Client::new(pool);
    let me = c.signup("owner").await;
    let news = c.folder_in(&me, "News", 0).await;
    let tech = c.folder(&me, "Tech", Some(news)).await;
    let clips = c.folder_in(&me, "Clips", 3).await;
    let inside = c
        .follow(&me, "https://t.example/feed", json!({"folder_id": tech}))
        .await;
    let loose = c.follow(&me, "https://l.example/feed", json!({})).await;

    // A subfolder of Articles into a Videos folder, feeds and all.
    let r = c
        .send(
            "PATCH",
            &format!("/api/v1/folders/{tech}"),
            &me,
            Some(json!({"parent_id": clips, "category": 3, "sort_order": 2.0})),
        )
        .await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
    assert_eq!(
        (
            &r.body["parent_id"],
            &r.body["category"],
            &r.body["sort_order"]
        ),
        (&json!(clips), &json!(3), &json!(2.0))
    );
    let lib = c.library(&me).await;
    let sub = |id: &Value| subs(&lib).iter().find(|s| s["id"] == *id).unwrap().clone();
    assert_eq!(sub(&inside["id"])["view_type"], 3);

    // Into a folder of another category than the one sent: refused, nothing changes.
    let r = c
        .send(
            "PATCH",
            &format!("/api/v1/folders/{tech}"),
            &me,
            Some(json!({"parent_id": news, "category": 3})),
        )
        .await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{:?}", r.body);
    // Back to the top level of Articles.
    let r = c
        .send(
            "PATCH",
            &format!("/api/v1/folders/{tech}"),
            &me,
            Some(json!({"parent_id": null, "category": 0})),
        )
        .await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
    assert_eq!(
        (&r.body["parent_id"], &r.body["category"]),
        (&Value::Null, &json!(0))
    );

    // A feed into the Videos folder: its category and folder in one PATCH.
    let r = c
        .send(
            "PATCH",
            &format!("/api/v1/subscriptions/{}", loose["id"]),
            &me,
            Some(json!({"folder_id": clips, "view_type": 3})),
        )
        .await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
    let lib = c.library(&me).await;
    let moved = subs(&lib).iter().find(|s| s["id"] == loose["id"]).unwrap();
    assert_eq!(
        (&moved["folder_id"], &moved["view_type"]),
        (&json!(clips), &json!(3))
    );
}

/// A folder PATCH is all or nothing (lu-dnb): when one part is refused (the
/// name, the place, the move into another category), the settings sent
/// with it aren't saved either.
#[sqlx::test(migrator = "lumen_store::MIGRATOR")]
async fn folder_patch_is_all_or_nothing(pool: sqlx::PgPool) {
    let c = Client::new(pool);
    let me = c.signup("owner").await;
    let news = c.folder_in(&me, "News", 0).await;
    let tech = c.folder(&me, "Tech", Some(news)).await;
    let clips = c.folder_in(&me, "Clips", 3).await;
    let inside = c
        .follow(&me, "https://t.example/feed", json!({"folder_id": tech}))
        .await;
    let before = c.library(&me).await;

    for (folder, body) in [
        // Settings, then a name that is refused.
        (news, json!({"color": "red", "icon": "🦀", "name": "  \n "})),
        // Settings, then a move into its own subfolder.
        (
            news,
            json!({"color": "red", "hidden": true, "parent_id": tech}),
        ),
        // Settings and a category, then a refused name.
        (
            news,
            json!({"refresh_interval_secs": 900, "category": 2, "name": ""}),
        ),
        // Settings, a move into another category, then a refused name.
        (
            tech,
            json!({"color": "red", "parent_id": clips, "category": 3, "name": ""}),
        ),
        // Settings, then a move into a folder of another category.
        (tech, json!({"color": "red", "parent_id": clips})),
    ] {
        let r = c
            .send(
                "PATCH",
                &format!("/api/v1/folders/{folder}"),
                &me,
                Some(body.clone()),
            )
            .await;
        assert_eq!(
            r.status,
            StatusCode::UNPROCESSABLE_ENTITY,
            "{body}: {:?}",
            r.body
        );
        let after = c.library(&me).await;
        assert_eq!(after["folders"], before["folders"], "{body}");
        assert_eq!(after["subscriptions"], before["subscriptions"], "{body}");
    }
    let lib = c.library(&me).await;
    let sub = subs(&lib).iter().find(|s| s["id"] == inside["id"]).unwrap();
    assert_eq!(
        (&sub["folder_id"], &sub["view_type"]),
        (&json!(tech), &json!(0))
    );

    // All of it together, when every part is allowed.
    let r = c
        .send(
            "PATCH",
            &format!("/api/v1/folders/{tech}"),
            &me,
            Some(json!({"color": "red", "parent_id": clips, "category": 3, "name": "Clips 2"})),
        )
        .await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
    assert_eq!(
        (
            &r.body["color"],
            &r.body["parent_id"],
            &r.body["category"],
            &r.body["name"]
        ),
        (&json!("red"), &json!(clips), &json!(3), &json!("Clips 2"))
    );
}

/// Bulk "mark read" and "refresh", and undoing an unsubscribe, over several
/// feeds at once (lu-dnb): what each counts, what it skips, and that one
/// foreign or hidden id refuses the whole request.
#[sqlx::test(migrator = "lumen_store::MIGRATOR")]
async fn bulk_read_refresh_and_restore_cover_every_feed(pool: sqlx::PgPool) {
    let c = Client::new(pool);
    let (me, other) = c.two_users().await;
    let mut ids = Vec::new();
    let mut feeds = Vec::new();
    let mut entries = Vec::new();
    for (host, n) in [("a", 2), ("b", 1), ("c", 1)] {
        let sub = c
            .follow(&me, &format!("https://{host}.example/feed"), json!({}))
            .await;
        ids.push(sub["id"].as_i64().unwrap());
        let feed = sub["feed_id"].as_i64().unwrap();
        feeds.push(feed);
        let new: Vec<NewEntry> = (0..n)
            .map(|i| NewEntry {
                guid: format!("{host}{i}"),
                dedupe_hash: format!("{host}{i}"),
                ..Default::default()
            })
            .collect();
        entries.push(c.store.insert_entries(feed, &new).await.unwrap());
    }
    let theirs = c.follow(&other, "https://a.example/feed", json!({})).await["id"]
        .as_i64()
        .unwrap();
    let unread = |lib: &Value| -> Vec<i64> {
        ids.iter()
            .map(|id| {
                subs(lib).iter().find(|s| s["id"] == *id).unwrap()["unread_count"]
                    .as_i64()
                    .unwrap()
            })
            .collect()
    };
    let r = c
        .send(
            "POST",
            "/api/v1/entries/state",
            &me,
            Some(json!({"ids": [entries[0][0]], "read": true})),
        )
        .await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);

    // Mark read: refused whole for a foreign id; `until` in the past marks
    // nothing; otherwise every unread entry of the feeds named.
    let r = c
        .bulk(&me, &[ids[0], theirs], json!({"op": "mark_read"}))
        .await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    let past = (chrono::Utc::now() - chrono::Duration::hours(1)).to_rfc3339();
    let r = c
        .bulk(&me, &ids[..2], json!({"op": "mark_read", "until": past}))
        .await;
    assert_eq!(r.body["count"], 0, "{:?}", r.body);
    assert_eq!(unread(&c.library(&me).await), vec![1, 1, 1]);
    let r = c
        .bulk(&me, &[ids[1], ids[0], ids[0]], json!({"op": "mark_read"}))
        .await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
    assert_eq!(r.body["count"], 2);
    assert_eq!(unread(&c.library(&me).await), vec![0, 0, 1]);
    // The other account's subscription to the same feed is untouched.
    assert_eq!(subs(&c.library(&other).await)[0]["unread_count"], 2);

    // Refresh: one job per feed named; paused feeds are skipped.
    let drain = || async {
        let jobs = c
            .store
            .claim_jobs("test", 100, std::time::Duration::from_secs(600))
            .await
            .unwrap();
        for j in &jobs {
            assert!(c.store.complete_job(j.id, "test").await.unwrap());
        }
        jobs
    };
    drain().await;
    let r = c
        .bulk(&me, &[ids[2]], json!({"op": "set_paused", "paused": true}))
        .await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
    let r = c.bulk(&me, &ids, json!({"op": "refresh"})).await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
    assert_eq!(r.body["count"], 2);
    let jobs = c
        .store
        .claim_jobs("test", 100, std::time::Duration::from_secs(600))
        .await
        .unwrap();
    let mut queued: Vec<i64> = jobs
        .iter()
        .map(|j| j.payload["feed_id"].as_i64().unwrap())
        .collect();
    queued.sort_unstable();
    assert_eq!(queued, vec![feeds[0], feeds[1]]);
    assert!(jobs.iter().all(|j| j.payload["force"] == false));
    // Already queued (the jobs above are still held): counted again, not
    // queued twice.
    let r = c.bulk(&me, &ids, json!({"op": "refresh"})).await;
    assert_eq!(r.body["count"], 2);
    assert!(drain().await.is_empty());
    for j in &jobs {
        assert!(c.store.complete_job(j.id, "test").await.unwrap());
    }
    let r = c
        .bulk(&me, &[ids[0], theirs], json!({"op": "refresh"}))
        .await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);

    // A hidden one, while locked: as if it didn't exist.
    let r = c
        .bulk(&me, &[ids[2]], json!({"op": "set_hidden", "hidden": true}))
        .await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
    for action in [json!({"op": "mark_read"}), json!({"op": "refresh"})] {
        let r = c.bulk(&me, &ids, action.clone()).await;
        assert_eq!(r.status, StatusCode::NOT_FOUND, "{action}");
    }

    // Undo an unsubscribe of several feeds: in the order sent, skipping
    // ones already followed (also twice in one request); a folder of
    // another category, or hidden from this session, puts a feed at the
    // top level; positions left out follow the ones before.
    let videos = c.folder_in(&me, "Videos", 3).await;
    let secret = c.folder_in(&me, "Secret", 0).await;
    let r = c
        .send(
            "PATCH",
            &format!("/api/v1/folders/{secret}"),
            &me,
            Some(json!({"hidden": true})),
        )
        .await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
    let snap = |url: &str, extra: Value| {
        let mut s = json!({"url": url, "view_type": 0});
        s.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        s
    };
    let body = json!({"subscriptions": [
        snap("https://x.example/feed", json!({})),
        snap("https://a.example/feed", json!({})),
        snap("https://y.example/feed",
             json!({"sort_order": 10.0, "hidden": true, "folder_id": videos,
                    "refresh_interval_secs": 3600, "paused": true, "full_text": true,
                    "mute_notifications": true, "title": "Why"})),
        snap("https://x.example/feed", json!({"sort_order": 99.0})),
        snap("https://z.example/feed", json!({"folder_id": videos, "view_type": 3})),
        snap("https://w.example/feed", json!({"folder_id": secret})),
    ]});
    let r = c
        .send("POST", "/api/v1/subscriptions/restore", &me, Some(body))
        .await;
    assert_eq!(r.status, StatusCode::CREATED, "{:?}", r.body);
    let back = r.body.as_array().unwrap();
    let urls: Vec<&str> = back.iter().map(|s| s["url"].as_str().unwrap()).collect();
    assert_eq!(
        urls,
        [
            "https://x.example/feed",
            "https://y.example/feed",
            "https://z.example/feed",
            "https://w.example/feed"
        ]
    );
    let field = |key: &str| back.iter().map(|s| s[key].clone()).collect::<Vec<_>>();
    assert_eq!(
        field("sort_order"),
        [json!(4.0), json!(10.0), json!(11.0), json!(12.0)]
    );
    assert_eq!(
        field("folder_id"),
        [Value::Null, Value::Null, json!(videos), Value::Null]
    );
    assert_eq!(field("view_type"), [json!(0), json!(0), json!(3), json!(0)]);
    assert_eq!(
        field("hidden"),
        [json!(false), json!(true), json!(false), json!(false)]
    );
    assert_eq!(back[1]["custom_title"], "Why");
    assert_eq!(back[1]["refresh_interval_secs"], 3600);
    assert_eq!(back[1]["paused"], true);
    assert_eq!(back[1]["full_text"], true);
    assert_eq!(back[1]["mute_notifications"], true);
    // New feeds are fetched at once.
    let jobs = drain().await;
    let mut queued: Vec<i64> = jobs
        .iter()
        .map(|j| j.payload["feed_id"].as_i64().unwrap())
        .collect();
    queued.sort_unstable();
    let mut new_feeds: Vec<i64> = back
        .iter()
        .map(|s| s["feed_id"].as_i64().unwrap())
        .collect();
    new_feeds.sort_unstable();
    assert_eq!(queued, new_feeds);
    // One bad address refuses the whole request before anything changes.
    let r = c
        .send(
            "POST",
            "/api/v1/subscriptions/restore",
            &me,
            Some(json!({"subscriptions": [
                snap("https://v.example/feed", json!({})),
                snap("file:///etc/passwd", json!({})),
            ]})),
        )
        .await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(
        !subs(&c.library(&me).await)
            .iter()
            .any(|s| s["url"] == "https://v.example/feed")
    );
}

/// Undoing a folder delete (lu-dnb): where each folder goes (its restored
/// parent, an existing folder of yours, else the top level), its category
/// and position, and which subscriptions move back in.
#[sqlx::test(migrator = "lumen_store::MIGRATOR")]
async fn folder_restore_places_every_folder(pool: sqlx::PgPool) {
    let c = Client::new(pool);
    let (me, other) = c.two_users().await;
    let existing = c.folder_in(&me, "Existing", 0).await;
    c.folder_in(&me, "Videos", 3).await;
    let secret = c.folder_in(&me, "Secret", 0).await;
    let theirs = c.folder(&other, "Theirs", None).await;
    let article = c.follow(&me, "https://a.example/feed", json!({})).await["id"]
        .as_i64()
        .unwrap();
    let video = c
        .follow(&me, "https://v.example/feed", json!({"view_type": 3}))
        .await["id"]
        .as_i64()
        .unwrap();
    let hidden = c
        .follow(&me, "https://h.example/feed", json!({"view_type": 3}))
        .await["id"]
        .as_i64()
        .unwrap();
    let their_sub = c
        .follow(&other, "https://t.example/feed", json!({"view_type": 3}))
        .await["id"]
        .as_i64()
        .unwrap();
    for (path, body) in [
        (format!("/api/v1/folders/{secret}"), json!({"hidden": true})),
        (
            format!("/api/v1/subscriptions/{hidden}"),
            json!({"hidden": true}),
        ),
    ] {
        let r = c.send("PATCH", &path, &me, Some(body)).await;
        assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
    }
    let folder = |id: i64, parent: Value, sort: Value| {
        json!({"id": id, "parent_id": parent, "name": format!("F{id}"), "sort_order": sort,
               "category": 3, "icon": "🎬", "color": "teal", "refresh_interval_secs": 900,
               "full_text": true, "entry_order": "oldest", "pictures_layout": "grid"})
    };
    let body = json!({
        "folders": [
            folder(100, Value::Null, Value::Null),
            folder(101, json!(100), Value::Null),
            folder(102, json!(100), json!(7.5)),
            folder(103, json!(100), Value::Null),
            folder(104, json!(existing), Value::Null),
            folder(105, json!(theirs), Value::Null),
            folder(106, json!(secret), Value::Null),
            folder(107, json!(999_999), Value::Null),
        ],
        "subscriptions": [
            {"subscription_id": video, "folder_id": 100},
            {"subscription_id": article, "folder_id": 100},
            {"subscription_id": hidden, "folder_id": 101},
            {"subscription_id": their_sub, "folder_id": 101},
            {"subscription_id": article, "folder_id": 104},
        ],
    });
    let r = c
        .send("POST", "/api/v1/folders/restore", &me, Some(body))
        .await;
    assert_eq!(r.status, StatusCode::CREATED, "{:?}", r.body);
    let map: std::collections::HashMap<i64, i64> = r.body["folders"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| (p["old_id"].as_i64().unwrap(), p["new_id"].as_i64().unwrap()))
        .collect();
    assert_eq!(map.len(), 8);
    let lib = c.library(&me).await;
    let get = |old: i64| {
        lib["folders"]
            .as_array()
            .unwrap()
            .iter()
            .find(|f| f["id"] == map[&old])
            .unwrap()
            .clone()
    };
    let placed: Vec<(Value, Value, Value)> = (100..=107)
        .map(|old| {
            let f = get(old);
            (
                f["parent_id"].clone(),
                f["category"].clone(),
                f["sort_order"].clone(),
            )
        })
        .collect();
    assert_eq!(
        placed,
        [
            (Value::Null, json!(3), json!(4.0)),
            (json!(map[&100]), json!(3), json!(1.0)),
            (json!(map[&100]), json!(3), json!(7.5)),
            (json!(map[&100]), json!(3), json!(8.5)),
            (json!(existing), json!(0), json!(1.0)),
            (Value::Null, json!(3), json!(5.0)),
            (Value::Null, json!(3), json!(6.0)),
            (Value::Null, json!(3), json!(7.0)),
        ]
    );
    let f = get(101);
    assert_eq!(
        (
            &f["name"],
            &f["icon"],
            &f["color"],
            &f["refresh_interval_secs"]
        ),
        (&json!("F101"), &json!("🎬"), &json!("teal"), &json!(900))
    );
    assert_eq!(
        (
            &f["full_text"],
            &f["entry_order"],
            &f["pictures_layout"],
            &f["hidden"]
        ),
        (
            &json!(true),
            &json!("oldest"),
            &json!("grid"),
            &json!(false)
        )
    );
    // Feeds move back into folders of their category (the article into the
    // Articles subfolder, not the Videos one); the hidden one is hidden from
    // this session, and the last isn't yours.
    let lib = c.library(&me).await;
    let folder_of =
        |id: i64| subs(&lib).iter().find(|s| s["id"] == id).unwrap()["folder_id"].clone();
    assert_eq!(folder_of(video), json!(map[&100]));
    assert_eq!(folder_of(article), json!(map[&104]));
    let r = c
        .send(
            "POST",
            "/api/v1/account/hidden/unlock",
            &me,
            Some(json!({"password": "a long password"})),
        )
        .await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
    let lib = c
        .send("GET", "/api/v1/library?include_hidden=true", &me, None)
        .await
        .body;
    assert_eq!(
        subs(&lib).iter().find(|s| s["id"] == hidden).unwrap()["folder_id"],
        Value::Null
    );
    assert_eq!(subs(&c.library(&other).await)[0]["folder_id"], Value::Null);
    // Malformed, or one folder refused: nothing is made.
    let count = c.library(&me).await["folders"].as_array().unwrap().len();
    for bad in [
        json!({"folders": [{"id": 1, "name": "A", "parent_id": 2}, {"id": 2, "name": "B", "parent_id": 1}]}),
        json!({"folders": [{"id": 1, "name": "A"}, {"id": 1, "name": "B"}]}),
        json!({"folders": [{"id": 1, "name": "A"}, {"id": 2, "name": "B", "color": "plaid"}]}),
        json!({"folders": [{"id": 1, "name": "A"}, {"id": 2, "name": " ", "parent_id": 1}]}),
        json!({"folders": [{"id": 1, "name": "A"}, {"id": 2, "name": "B", "category": 9}]}),
    ] {
        let r = c
            .send("POST", "/api/v1/folders/restore", &me, Some(bad.clone()))
            .await;
        assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{:?}", r.body);
        let now = c.library(&me).await["folders"].as_array().unwrap().len();
        assert_eq!(now, count, "{bad}");
    }
}
