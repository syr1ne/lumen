//! End-to-end tests of rules and smart folders through the `/api/v1` router
//! against a real Postgres database (`DATABASE_URL`).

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
        let guard = Guard::new(PrivateNetworks::Block, ["127.0.0.1"]);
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

    async fn send(&self, method: &str, path: &str, cookie: &str, body: Option<Value>) -> Reply {
        let req = Request::builder()
            .method(method)
            .uri(path)
            .header("sec-fetch-site", "same-origin")
            .header(header::COOKIE, cookie);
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

    async fn get(&self, path: &str, cookie: &str) -> Reply {
        self.send("GET", path, cookie, None).await
    }

    async fn post(&self, path: &str, cookie: &str, body: Value) -> Reply {
        self.send("POST", path, cookie, Some(body)).await
    }

    /// Signs up; the first account opens registration so others can join.
    async fn signup(&self, email: &str) -> String {
        let req = Request::builder()
            .method("POST")
            .uri("/api/v1/auth/signup")
            .header("sec-fetch-site", "same-origin")
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(
                json!({"email": email, "password": "a long password"}).to_string(),
            ))
            .unwrap();
        let resp = self.app.clone().oneshot(req).await.unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        let cookie = resp.headers()[header::SET_COOKIE]
            .to_str()
            .unwrap()
            .split(';')
            .next()
            .unwrap()
            .to_owned();
        let open = self
            .send(
                "PUT",
                "/api/v1/admin/settings",
                &cookie,
                Some(json!({"registration": "open"})),
            )
            .await;
        let _ = open; // Only the admin can; later accounts get 403, which is fine.
        cookie
    }

    /// Subscribes to `url` (optionally in a folder); returns the feed id.
    async fn subscribe(&self, cookie: &str, url: &str, folder_id: Option<i64>) -> i64 {
        let sub = self
            .post(
                "/api/v1/subscriptions",
                cookie,
                json!({"url": url, "folder_id": folder_id}),
            )
            .await;
        assert_eq!(sub.status, StatusCode::CREATED, "{:?}", sub.body);
        sub.body["feed_id"].as_i64().unwrap()
    }

    /// Stores entries titled `titles` (newest first) as a refresh would.
    async fn entries(&self, feed_id: i64, titles: &[&str]) -> Vec<i64> {
        let now = chrono::Utc::now();
        let items: Vec<NewEntry> = titles
            .iter()
            .enumerate()
            .map(|(n, t)| NewEntry {
                guid: format!("{feed_id}-{n}"),
                dedupe_hash: format!("{feed_id}-{n}"),
                title: Some((*t).to_owned()),
                summary: Some(format!("About {t}")),
                content_html: Some(format!("<p>Body of {t}</p>")),
                categories: vec!["news".into()],
                published_at: Some(now - chrono::Duration::minutes(n as i64)),
                ..Default::default()
            })
            .collect();
        self.store.insert_entries(feed_id, &items).await.unwrap()
    }
}

fn titles(page: &Value) -> Vec<String> {
    page["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["title"].as_str().unwrap_or_default().to_owned())
        .collect()
}

#[sqlx::test(migrator = "lumen_store::MIGRATOR")]
async fn rule_crud_validation_and_ownership(pool: sqlx::PgPool) {
    let c = Client::new(pool);
    let me = c.signup("me@example.com").await;
    let other = c.signup("other@example.com").await;
    let folder = c
        .post("/api/v1/folders", &me, json!({"name": "Tech"}))
        .await
        .body["id"]
        .as_i64()
        .unwrap();
    let feed = c.subscribe(&me, "example.com/feed.xml", Some(folder)).await;

    let body = json!({
        "name": "Mute sponsors",
        "scope": {"kind": "folder", "id": folder},
        "conditions": {"any": [[
            {"field": "entry_title", "op": "regex", "value": "(?i)sponsor"},
            {"field": "feed_title", "op": "not_contains", "value": "rust"}
        ]]},
        "actions": [{"type": "mark_read"}, {"type": "notify"}]
    });
    let created = c.post("/api/v1/rules", &me, body.clone()).await;
    assert_eq!(created.status, StatusCode::CREATED, "{:?}", created.body);
    let id = created.body["id"].as_i64().unwrap();
    assert_eq!(created.body["enabled"], true);
    assert_eq!(created.body["trigger"], "new_entry");
    assert_eq!(
        created.body["scope"],
        json!({"kind": "folder", "id": folder})
    );
    assert_eq!(created.body["actions"][1], json!({"type": "notify"}));
    let version = created.body["updated_at"].as_str().unwrap().to_owned();

    // Validation errors are 422 with a message.
    for (bad, words) in [
        (json!({"name": "x", "actions": []}), "at least one"),
        (json!({"name": " ", "actions": [{"type": "star"}]}), "name"),
        (
            json!({"name": "x", "actions": [{"type": "star"}],
                   "conditions": {"any": [[{"field": "entry_title", "op": "regex", "value": "("}]]}}),
            "invalid regex",
        ),
        (
            json!({"name": "x", "actions": [{"type": "star"}],
                   "conditions": {"any": [[{"field": "view", "op": "contains", "value": "x"}]]}}),
            "can't be used",
        ),
        (
            json!({"name": "x", "actions": [{"type": "rewrite", "from": ""}]}),
            "text to find",
        ),
    ] {
        let r = c.post("/api/v1/rules", &me, bad).await;
        assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{:?}", r.body);
        assert!(
            r.body["message"].as_str().unwrap().contains(words),
            "{:?}",
            r.body
        );
    }
    // Unknown actions (webhooks are gone) don't parse.
    let r = c
        .post(
            "/api/v1/rules",
            &me,
            json!({"name": "x", "actions": [{"type": "webhook", "urls": []}]}),
        )
        .await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);

    // Someone else's folder or feed can't be a scope.
    let mut theirs = body.clone();
    theirs["scope"] = json!({"kind": "feed", "id": feed});
    let r = c.post("/api/v1/rules", &other, theirs.clone()).await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    theirs["scope"] = json!({"kind": "folder", "id": folder});
    let r = c.post("/api/v1/rules", &other, theirs).await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);

    // Optimistic concurrency: the loaded version wins once, then is stale.
    let mut update = body.clone();
    update["name"] = json!("Renamed");
    update["updated_at"] = json!(version);
    let r = c
        .send(
            "PUT",
            &format!("/api/v1/rules/{id}"),
            &me,
            Some(update.clone()),
        )
        .await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
    assert_eq!(r.body["name"], "Renamed");
    let r = c
        .send(
            "PUT",
            &format!("/api/v1/rules/{id}"),
            &me,
            Some(update.clone()),
        )
        .await;
    assert_eq!(r.status, StatusCode::CONFLICT);
    assert_eq!(r.body["error"], "stale");

    let list = c.get("/api/v1/rules", &me).await;
    assert_eq!(list.body.as_array().unwrap().len(), 1);

    // Another account sees none of it: every route is 404 for them.
    assert!(
        c.get("/api/v1/rules", &other)
            .await
            .body
            .as_array()
            .unwrap()
            .is_empty()
    );
    let path = format!("/api/v1/rules/{id}");
    assert_eq!(c.get(&path, &other).await.status, StatusCode::NOT_FOUND);
    update.as_object_mut().unwrap().remove("updated_at");
    assert_eq!(
        c.send("PUT", &path, &other, Some(update)).await.status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        c.send("DELETE", &path, &other, None).await.status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        c.post(&format!("{path}/run"), &other, json!({}))
            .await
            .status,
        StatusCode::NOT_FOUND
    );
    let ids = c.entries(feed, &["One"]).await;
    let r = c
        .post("/api/v1/rules/test", &other, json!({"entry_id": ids[0]}))
        .await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);

    assert_eq!(
        c.send("DELETE", &path, &me, None).await.status,
        StatusCode::NO_CONTENT
    );
    assert_eq!(c.get(&path, &me).await.status, StatusCode::NOT_FOUND);
}

#[sqlx::test(migrator = "lumen_store::MIGRATOR")]
async fn rewrites_preview_run_and_hide(pool: sqlx::PgPool) {
    let c = Client::new(pool);
    let me = c.signup("me@example.com").await;
    let other = c.signup("other@example.com").await;
    let feed = c.subscribe(&me, "example.com/feed.xml", None).await;
    assert_eq!(
        c.subscribe(&other, "example.com/feed.xml", None).await,
        feed
    );
    let ids = c
        .entries(feed, &["Rust 2.0 [ad]", "Weekly", "Rust tips"])
        .await;

    // A rewrite applies to what I'm served, list and reader, not to the
    // shared entry: the other subscriber sees the original.
    let rewrite = json!({
        "name": "Tidy",
        "conditions": {"any": [[{"field": "entry_content", "op": "contains", "value": "rust"}]]},
        "actions": [
            {"type": "rewrite", "from": " [AD]", "to": ""},
            {"type": "rewrite", "from": "Body of (\\w+)", "to": "<b>$1</b><script>x()</script>",
             "regex": true, "target": "content"}
        ]
    });
    let rule = c.post("/api/v1/rules", &me, rewrite.clone()).await;
    assert_eq!(rule.status, StatusCode::CREATED, "{:?}", rule.body);
    let rule_id = rule.body["id"].as_i64().unwrap();
    let page = c.get("/api/v1/entries", &me).await;
    assert_eq!(titles(&page.body), ["Rust 2.0", "Weekly", "Rust tips"]);
    let entry = c.get(&format!("/api/v1/entries/{}", ids[0]), &me).await;
    assert_eq!(entry.body["title"], "Rust 2.0");
    let html = entry.body["content_html"].as_str().unwrap();
    assert!(
        html.contains("<b>Rust</b>") && !html.contains("script"),
        "{html}"
    );
    let theirs = c.get("/api/v1/entries", &other).await;
    assert_eq!(titles(&theirs.body)[0], "Rust 2.0 [ad]");

    // Disabling the rule takes effect at once (the cache is invalidated).
    let mut off = rewrite.clone();
    off["enabled"] = json!(false);
    c.send("PUT", &format!("/api/v1/rules/{rule_id}"), &me, Some(off))
        .await;
    assert_eq!(
        titles(&c.get("/api/v1/entries", &me).await.body)[0],
        "Rust 2.0 [ad]"
    );

    // The editor's preview: conditions against one entry, rewrites applied.
    let preview = c
        .post(
            "/api/v1/rules/test",
            &me,
            json!({
                "entry_id": ids[0],
                "conditions": rewrite["conditions"],
                "actions": rewrite["actions"],
            }),
        )
        .await;
    assert_eq!(preview.status, StatusCode::OK, "{:?}", preview.body);
    assert_eq!(preview.body["matched"], true);
    assert_eq!(preview.body["rewritten"]["title"], "Rust 2.0");
    let miss = c
        .post(
            "/api/v1/rules/test",
            &me,
            json!({"entry_id": ids[1], "conditions": rewrite["conditions"]}),
        )
        .await;
    assert_eq!(miss.body["matched"], false);
    assert_eq!(miss.body["in_scope"], true);
    assert!(miss.body["rewritten"].is_null());
    let bad = c
        .post(
            "/api/v1/rules/test",
            &me,
            json!({"entry_id": ids[1], "conditions": {"any": [[{"field": "entry_url", "op": "regex", "value": "["}]]}}),
        )
        .await;
    assert_eq!(bad.status, StatusCode::UNPROCESSABLE_ENTITY);

    // Run on existing: hide and mark read what matches, for me only.
    let hide = c
        .post(
            "/api/v1/rules",
            &me,
            json!({
                "name": "No Rust",
                "scope": {"kind": "feed", "id": feed},
                "conditions": {"any": [[{"field": "entry_title", "op": "contains", "value": "rust"}]]},
                "actions": [{"type": "hide"}, {"type": "mark_read"}, {"type": "notify"}]
            }),
        )
        .await;
    let hide_id = hide.body["id"].as_i64().unwrap();
    let run = c
        .post(&format!("/api/v1/rules/{hide_id}/run"), &me, json!({}))
        .await;
    assert_eq!(run.status, StatusCode::OK, "{:?}", run.body);
    assert_eq!(run.body, json!({"checked": 3, "matched": 2}));
    assert_eq!(
        titles(&c.get("/api/v1/entries", &me).await.body),
        ["Weekly"]
    );
    let library = c.get("/api/v1/library", &me).await;
    assert_eq!(library.body["subscriptions"][0]["unread_count"], 1);
    // Hidden entries still open by id.
    let hidden = c.get(&format!("/api/v1/entries/{}", ids[0]), &me).await;
    assert_eq!(hidden.status, StatusCode::OK);
    assert!(hidden.body["hidden_at"].is_string());
    // The other subscriber is untouched.
    assert_eq!(
        titles(&c.get("/api/v1/entries", &other).await.body).len(),
        3
    );
    let library = c.get("/api/v1/library", &other).await;
    assert_eq!(library.body["subscriptions"][0]["unread_count"], 3);

    // Un-hide by hand.
    let shown = c
        .post(
            "/api/v1/entries/state",
            &me,
            json!({"ids": [ids[0]], "hidden": false}),
        )
        .await;
    assert_eq!(shown.body["ids"], json!([ids[0]]));
    assert_eq!(titles(&c.get("/api/v1/entries", &me).await.body).len(), 2);

    // A rule with only rewrites has nothing to run.
    let r = c
        .post(&format!("/api/v1/rules/{rule_id}/run"), &me, json!({}))
        .await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
}

#[sqlx::test(migrator = "lumen_store::MIGRATOR")]
async fn smart_folders_timeline_counts_and_ownership(pool: sqlx::PgPool) {
    let c = Client::new(pool);
    let me = c.signup("me@example.com").await;
    let other = c.signup("other@example.com").await;
    let folder = c
        .post("/api/v1/folders", &me, json!({"name": "Tech"}))
        .await
        .body["id"]
        .as_i64()
        .unwrap();
    let tech = c.subscribe(&me, "example.com/tech.xml", Some(folder)).await;
    let misc = c.subscribe(&me, "example.com/misc.xml", None).await;
    let tech_ids = c
        .entries(tech, &["Rust 1", "Go 1", "Rust 2", "Rust 3", "Zig"])
        .await;
    c.entries(misc, &["Rust elsewhere"]).await;

    let body = json!({
        "name": "Rust in Tech",
        "parent_folder_id": folder,
        "query": {
            "folder_id": folder,
            "max_age_days": 7,
            "conditions": {"any": [[{"field": "entry_title", "op": "regex", "value": "^Rust \\d"}]]}
        }
    });
    let created = c.post("/api/v1/smart-folders", &me, body.clone()).await;
    assert_eq!(created.status, StatusCode::CREATED, "{:?}", created.body);
    let id = created.body["id"].as_i64().unwrap();
    assert_eq!(created.body["query"]["unread_only"], false);
    let plain = c
        .post(
            "/api/v1/smart-folders",
            &me,
            json!({"name": "Unread", "query": {"unread_only": true}}),
        )
        .await;
    let plain_id = plain.body["id"].as_i64().unwrap();

    // Paging: two per page, keyset cursor, the rules engine filters.
    let page1 = c
        .get(
            &format!("/api/v1/entries?smart_folder_id={id}&limit=2"),
            &me,
        )
        .await;
    assert_eq!(page1.status, StatusCode::OK, "{:?}", page1.body);
    assert_eq!(titles(&page1.body), ["Rust 1", "Rust 2"]);
    let cursor = page1.body["next_cursor"].as_str().unwrap();
    let page2 = c
        .get(
            &format!("/api/v1/entries?smart_folder_id={id}&limit=2&cursor={cursor}"),
            &me,
        )
        .await;
    assert_eq!(titles(&page2.body), ["Rust 3"]);
    assert!(page2.body["next_cursor"].is_null());

    // Counts: exact, with and without conditions; reading changes them.
    c.post(
        "/api/v1/entries/state",
        &me,
        json!({"ids": [tech_ids[0]], "read": true}),
    )
    .await;
    let counts = c.get("/api/v1/smart-folders/counts", &me).await;
    assert_eq!(
        counts.body,
        json!([
            {"id": id, "unread_count": 2, "exact": true},
            {"id": plain_id, "unread_count": 5, "exact": true}
        ])
    );
    let unread = c
        .get(
            &format!("/api/v1/entries?smart_folder_id={id}&unread=true"),
            &me,
        )
        .await;
    assert_eq!(titles(&unread.body), ["Rust 2", "Rust 3"]);
    let plain_page = c
        .get(
            &format!("/api/v1/entries?smart_folder_id={plain_id}&limit=5"),
            &me,
        )
        .await;
    assert_eq!(titles(&plain_page.body).len(), 5);
    assert!(plain_page.body["next_cursor"].is_null());

    // Invalid queries and combinations are 422; stale versions 409.
    let r = c
        .get(
            &format!("/api/v1/entries?smart_folder_id={id}&starred=true"),
            &me,
        )
        .await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    let r = c
        .post(
            "/api/v1/smart-folders",
            &me,
            json!({"name": "x", "query": {"view": 9}}),
        )
        .await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    let mut update = body.clone();
    update["name"] = json!("Rust!");
    update["updated_at"] = created.body["updated_at"].clone();
    let path = format!("/api/v1/smart-folders/{id}");
    let r = c.send("PUT", &path, &me, Some(update.clone())).await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
    let r = c.send("PUT", &path, &me, Some(update.clone())).await;
    assert_eq!(r.status, StatusCode::CONFLICT);

    // Another account: no folders listed, 404 everywhere, and my folder
    // can't be used in their query.
    assert!(
        c.get("/api/v1/smart-folders", &other)
            .await
            .body
            .as_array()
            .unwrap()
            .is_empty()
    );
    assert!(
        c.get("/api/v1/smart-folders/counts", &other)
            .await
            .body
            .as_array()
            .unwrap()
            .is_empty()
    );
    assert_eq!(c.get(&path, &other).await.status, StatusCode::NOT_FOUND);
    update.as_object_mut().unwrap().remove("updated_at");
    update.as_object_mut().unwrap().remove("parent_folder_id");
    update["query"] = json!({});
    assert_eq!(
        c.send("PUT", &path, &other, Some(update)).await.status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        c.get(&format!("/api/v1/entries?smart_folder_id={id}"), &other)
            .await
            .status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        c.send("DELETE", &path, &other, None).await.status,
        StatusCode::NOT_FOUND
    );
    let r = c.post("/api/v1/smart-folders", &other, body).await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);

    assert_eq!(
        c.send("DELETE", &path, &me, None).await.status,
        StatusCode::NO_CONTENT
    );
}

#[sqlx::test(migrator = "lumen_store::MIGRATOR")]
async fn preview_counts_recent_entries_within_bounds(pool: sqlx::PgPool) {
    let c = Client::new(pool);
    let me = c.signup("me@example.com").await;
    let other = c.signup("other@example.com").await;
    let folder = c
        .post("/api/v1/folders", &me, json!({"name": "Tech"}))
        .await
        .body["id"]
        .as_i64()
        .unwrap();
    let tech = c.subscribe(&me, "example.com/tech.xml", Some(folder)).await;
    let misc = c.subscribe(&me, "example.com/misc.xml", None).await;
    c.entries(tech, &["Rust 1", "Go 1", "Rust 2", "Rust 3", "Zig"])
        .await;
    c.entries(misc, &["Rust elsewhere"]).await;
    let rust = json!({"any": [[{"field": "entry_title", "op": "contains", "value": "rust"}]]});

    let r = c
        .post("/api/v1/rules/preview", &me, json!({"conditions": rust}))
        .await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
    assert_eq!(r.body["checked"], 6);
    assert_eq!(r.body["matched"], 4);
    let samples = r.body["samples"].as_array().unwrap();
    assert_eq!(samples.len(), 4);
    assert!(
        samples
            .iter()
            .all(|s| s["title"].as_str().unwrap().contains("Rust"))
    );
    assert!(samples[0]["feed_title"].is_string() && samples[0]["id"].is_i64());

    // The scope narrows what is looked at; `limit` bounds it (newest first).
    let r = c
        .post(
            "/api/v1/rules/preview",
            &me,
            json!({"conditions": rust, "scope": {"kind": "folder", "id": folder}}),
        )
        .await;
    assert_eq!(
        (r.body["checked"].as_i64(), r.body["matched"].as_i64()),
        (Some(5), Some(3))
    );
    let r = c
        .post(
            "/api/v1/rules/preview",
            &me,
            json!({"conditions": rust, "scope": {"kind": "feed", "id": tech}, "limit": 2}),
        )
        .await;
    assert_eq!(
        (r.body["checked"].as_i64(), r.body["matched"].as_i64()),
        (Some(2), Some(1))
    );
    // No conditions: everything in scope matches.
    let r = c.post("/api/v1/rules/preview", &me, json!({})).await;
    assert_eq!(r.body["matched"], 6);
    // Another account sees none of these entries, even naming the feed.
    let r = c
        .post(
            "/api/v1/rules/preview",
            &other,
            json!({"conditions": rust, "scope": {"kind": "feed", "id": tech}}),
        )
        .await;
    assert_eq!(
        (r.body["checked"].as_i64(), r.body["matched"].as_i64()),
        (Some(0), Some(0))
    );

    // Out of bounds or invalid: 422 with the reason, nothing scanned.
    for bad in [
        json!({"limit": 0}),
        json!({"limit": 1001}),
        json!({"conditions": {"any": [[{"field": "entry_title", "op": "regex", "value": "("}]]}}),
        json!({"conditions": {"any": [[{"field": "media_count", "op": "gt", "value": "lots"}]]}}),
        json!({"conditions": {"any": [[{"field": "status", "op": "contains", "value": "read"}]]}}),
    ] {
        let r = c.post("/api/v1/rules/preview", &me, bad.clone()).await;
        assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{bad}");
    }

    // Rate-limited per account: the editor previews as you type.
    let mut limited = false;
    for _ in 0..70 {
        let r = c
            .post("/api/v1/rules/preview", &me, json!({"limit": 1}))
            .await;
        if r.status == StatusCode::TOO_MANY_REQUESTS {
            limited = true;
            break;
        }
        assert_eq!(r.status, StatusCode::OK);
    }
    assert!(limited, "previews are rate-limited");
    let r = c.post("/api/v1/rules/preview", &other, json!({})).await;
    assert_eq!(r.status, StatusCode::OK, "another account isn't");
}

#[sqlx::test(migrator = "lumen_store::MIGRATOR")]
async fn import_and_export_rules(pool: sqlx::PgPool) {
    let c = Client::new(pool);
    let me = c.signup("me@example.com").await;
    let other = c.signup("other@example.com").await;
    let folder = c
        .post("/api/v1/folders", &me, json!({"name": "Tech"}))
        .await
        .body["id"]
        .as_i64()
        .unwrap();
    for body in [
        json!({"name": "Star releases", "scope": {"kind": "folder", "id": folder},
               "conditions": {"any": [[{"field": "entry_title", "op": "contains", "value": "release"}]]},
               "actions": [{"type": "star"}]}),
        json!({"name": "Read long ones on the site", "enabled": false,
               "actions": [{"type": "open_website"}, {"type": "full_text"}]}),
    ] {
        assert_eq!(
            c.post("/api/v1/rules", &me, body).await.status,
            StatusCode::CREATED
        );
    }

    // Export: portable rules, no ids or versions, as a download.
    let resp = c.get("/api/v1/rules/export", &me).await;
    assert_eq!(resp.status, StatusCode::OK);
    let exported = resp.body.as_array().unwrap().clone();
    assert_eq!(exported.len(), 2);
    assert_eq!(exported[0]["name"], "Star releases");
    assert!(exported[0].get("id").is_none() && exported[0].get("updated_at").is_none());
    assert_eq!(exported[1]["enabled"], false);
    assert_eq!(
        exported[1]["actions"],
        json!([{"type": "open_website"}, {"type": "full_text"}])
    );

    // Into another account: the folder-scoped rule can't come along, and
    // by default nothing is imported while anything is wrong.
    let mut batch = exported.clone();
    batch.push(json!({"name": "Broken", "actions": [{"type": "star"}],
        "conditions": {"any": [[{"field": "entry_title", "op": "regex", "value": "("}]]}}));
    batch.push(json!("not a rule"));
    batch.push(json!({"name": "Webhook", "actions": [{"type": "webhook"}]}));
    let r = c
        .post("/api/v1/rules/import", &other, json!({"rules": batch}))
        .await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
    assert!(r.body["created"].as_array().unwrap().is_empty());
    let errors = r.body["errors"].as_array().unwrap();
    let indexes: Vec<i64> = errors
        .iter()
        .map(|e| e["index"].as_i64().unwrap())
        .collect();
    assert_eq!(indexes, [0, 2, 3, 4]);
    assert_eq!(errors[0]["name"], "Star releases");
    assert!(
        errors[0]["message"]
            .as_str()
            .unwrap()
            .contains("folder or feed")
    );
    assert!(
        errors[1]["message"]
            .as_str()
            .unwrap()
            .contains("invalid regex")
    );
    assert_eq!(errors[2]["name"], Value::Null);
    assert!(
        errors[3]["message"]
            .as_str()
            .unwrap()
            .contains("isn't a Lumen rule")
    );
    assert!(
        c.get("/api/v1/rules", &other)
            .await
            .body
            .as_array()
            .unwrap()
            .is_empty()
    );

    // With skip_invalid the valid one is created, the rest reported.
    let r = c
        .post(
            "/api/v1/rules/import",
            &other,
            json!({"rules": batch, "skip_invalid": true}),
        )
        .await;
    let created = r.body["created"].as_array().unwrap();
    assert_eq!(created.len(), 1);
    assert_eq!(created[0]["name"], "Read long ones on the site");
    assert_eq!(created[0]["enabled"], false);
    assert_eq!(r.body["errors"].as_array().unwrap().len(), 4);

    // Back into the same account: the folder exists there, so all import.
    let r = c
        .post("/api/v1/rules/import", &me, json!({"rules": exported}))
        .await;
    assert_eq!(r.body["created"].as_array().unwrap().len(), 2);
    assert!(r.body["errors"].as_array().unwrap().is_empty());
    assert_eq!(
        c.get("/api/v1/rules", &me)
            .await
            .body
            .as_array()
            .unwrap()
            .len(),
        4
    );

    // Empty and oversized imports are refused outright.
    let r = c
        .post("/api/v1/rules/import", &me, json!({"rules": []}))
        .await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    let many = vec![json!({"name": "x", "actions": [{"type": "star"}]}); 201];
    let r = c
        .post("/api/v1/rules/import", &me, json!({"rules": many}))
        .await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    // The 200-rule limit is checked before anything is created.
    let near = vec![json!({"name": "x", "actions": [{"type": "star"}]}); 197];
    let r = c
        .post("/api/v1/rules/import", &me, json!({"rules": near}))
        .await;
    assert!(r.body["created"].as_array().unwrap().is_empty());
    let errors = r.body["errors"].as_array().unwrap();
    assert_eq!(errors.len(), 1);
    assert_eq!(errors[0]["index"], 196);
    assert!(
        errors[0]["message"]
            .as_str()
            .unwrap()
            .contains("at most 200")
    );
}

#[sqlx::test(migrator = "lumen_store::MIGRATOR")]
async fn rules_choose_how_the_reader_opens_an_entry(pool: sqlx::PgPool) {
    let c = Client::new(pool);
    let me = c.signup("me@example.com").await;
    let other = c.signup("other@example.com").await;
    let feed = c.subscribe(&me, "example.com/feed.xml", None).await;
    c.subscribe(&other, "example.com/feed.xml", None).await;
    let now = chrono::Utc::now();
    let ids = c
        .store
        .insert_entries(
            feed,
            &[("Long read", true), ("Paper", true), ("No link", false)]
                .iter()
                .enumerate()
                .map(|(n, (title, link))| NewEntry {
                    guid: format!("g{n}"),
                    dedupe_hash: format!("h{n}"),
                    title: Some((*title).to_owned()),
                    url: link.then(|| format!("https://site.example/{n}")),
                    published_at: Some(now - chrono::Duration::minutes(n as i64)),
                    ..Default::default()
                })
                .collect::<Vec<_>>(),
        )
        .await
        .unwrap();
    let rule = |name: &str, title: &str, action: &str| {
        json!({"name": name,
               "conditions": {"any": [[{"field": "entry_title", "op": "contains", "value": title}]]},
               "actions": [{"type": action}]})
    };
    for body in [
        rule("Long reads in full", "long", "full_text"),
        rule("Papers on the site", "paper", "open_website"),
        rule("Everything in full", "", "full_text"),
    ] {
        let r = c.post("/api/v1/rules", &me, body).await;
        assert_eq!(r.status, StatusCode::CREATED, "{:?}", r.body);
    }
    let mode = |who: &str, id: i64| {
        let who = who.to_owned();
        let c = &c;
        async move { c.get(&format!("/api/v1/entries/{id}"), &who).await.body["open_mode"].clone() }
    };
    assert_eq!(mode(&me, ids[0]).await, "full_text");
    // The website wins over full text.
    assert_eq!(mode(&me, ids[1]).await, "website");
    // Nothing to open without a link.
    assert_eq!(mode(&me, ids[2]).await, Value::Null);
    // Another reader of the same feed isn't affected.
    assert_eq!(mode(&other, ids[0]).await, Value::Null);
}

#[sqlx::test(migrator = "lumen_store::MIGRATOR")]
async fn smart_folders_search_words(pool: sqlx::PgPool) {
    let c = Client::new(pool);
    let me = c.signup("me@example.com").await;
    let feed = c.subscribe(&me, "example.com/feed.xml", None).await;
    c.entries(
        feed,
        &[
            "Rust release notes",
            "Rust game jam",
            "Python release",
            "Gardening",
        ],
    )
    .await;
    let created = c
        .post(
            "/api/v1/smart-folders",
            &me,
            json!({"name": "Releases", "query": {"search": "  release -python  "}}),
        )
        .await;
    assert_eq!(created.status, StatusCode::CREATED, "{:?}", created.body);
    assert_eq!(
        created.body["query"]["search"], "release -python",
        "stored trimmed"
    );
    let id = created.body["id"].as_i64().unwrap();
    let page = c
        .get(&format!("/api/v1/entries?smart_folder_id={id}"), &me)
        .await;
    assert_eq!(titles(&page.body), ["Rust release notes"]);
    let counts = c.get("/api/v1/smart-folders/counts", &me).await;
    assert_eq!(counts.body[0]["unread_count"], 1);

    // Words combine with conditions, and a search typed in the folder
    // narrows it further.
    let both = c
        .post(
            "/api/v1/smart-folders",
            &me,
            json!({"name": "Rust", "query": {"search": "rust",
                   "conditions": {"any": [[{"field": "entry_title", "op": "not_contains", "value": "jam"}]]}}}),
        )
        .await;
    let both_id = both.body["id"].as_i64().unwrap();
    let page = c
        .get(&format!("/api/v1/entries?smart_folder_id={both_id}"), &me)
        .await;
    assert_eq!(titles(&page.body), ["Rust release notes"]);
    let wide = c
        .post(
            "/api/v1/smart-folders",
            &me,
            json!({"name": "All rust", "query": {"search": "rust"}}),
        )
        .await;
    let wide_id = wide.body["id"].as_i64().unwrap();
    let page = c
        .get(
            &format!("/api/v1/entries?smart_folder_id={wide_id}&q=jam"),
            &me,
        )
        .await;
    assert_eq!(page.status, StatusCode::OK, "{:?}", page.body);
    assert_eq!(titles(&page.body), ["Rust game jam"]);

    // Blank words are no words; too many are refused.
    let blank = c
        .post(
            "/api/v1/smart-folders",
            &me,
            json!({"name": "Blank", "query": {"search": "   "}}),
        )
        .await;
    assert!(blank.body["query"].get("search").is_none());
    let long = c
        .post(
            "/api/v1/smart-folders",
            &me,
            json!({"name": "Long", "query": {"search": "w".repeat(201)}}),
        )
        .await;
    assert_eq!(long.status, StatusCode::UNPROCESSABLE_ENTITY);
}
