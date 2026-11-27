//! End-to-end tests of lists and their public pages against a real Postgres
//! database (`DATABASE_URL`; each test gets its own database).

use std::sync::Arc;

use axum::{
    Router,
    body::Body,
    http::{HeaderMap, Request, StatusCode, header},
};
use http_body_util::BodyExt;
use lumen_api::{ApiConfig, AppState, events::Events, router};
use lumen_core::{FetchSettings, Fetcher, Guard, PrivateNetworks, RsshubSettings, opml};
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
    headers: HeaderMap,
    text: String,
    body: Value,
}

impl Client {
    fn new(pool: sqlx::PgPool) -> Self {
        Self::with_config(pool, ApiConfig::default())
    }

    fn with_config(pool: sqlx::PgPool, config: ApiConfig) -> Self {
        let store = Store::from_pool(pool);
        let guard = Guard::new(PrivateNetworks::Block, [""; 0]);
        let fetcher = Fetcher::new(&FetchSettings::default(), guard.clone()).unwrap();
        let state = AppState::new(
            store.clone(),
            config,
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

    /// `auth` is a session cookie (`lumen_session=…`). Requests look
    /// same-origin unless `fetch_site` says otherwise.
    async fn send_with(
        &self,
        method: &str,
        path: &str,
        auth: Option<&str>,
        body: Option<Value>,
        fetch_site: &str,
    ) -> Reply {
        let mut req = Request::builder()
            .method(method)
            .uri(path)
            .header("sec-fetch-site", fetch_site);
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
        let headers = resp.headers().clone();
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        let text = String::from_utf8_lossy(&bytes).into_owned();
        let body = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
        Reply {
            status,
            headers,
            text,
            body,
        }
    }

    async fn send(
        &self,
        method: &str,
        path: &str,
        auth: Option<&str>,
        body: Option<Value>,
    ) -> Reply {
        self.send_with(method, path, auth, body, "same-origin")
            .await
    }

    async fn get(&self, path: &str, auth: Option<&str>) -> Reply {
        self.send("GET", path, auth, None).await
    }

    /// Signs up and returns the session cookie.
    async fn signup(&self, email: &str) -> String {
        let r = self
            .send(
                "POST",
                "/api/v1/auth/signup",
                None,
                Some(json!({ "email": email, "password": "a long password" })),
            )
            .await;
        assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
        let set_cookie = r.headers[header::SET_COOKIE].to_str().unwrap();
        set_cookie.split(';').next().unwrap().to_owned()
    }

    /// An admin and a second account, with registration opened and the given
    /// feed cap.
    async fn two_users(&self, cap: u32) -> (String, String) {
        let admin = self.signup("owner@example.com").await;
        let r = self
            .send(
                "PUT",
                "/api/v1/admin/settings",
                Some(&admin),
                Some(json!({"registration": "open", "max_feeds_per_user": cap})),
            )
            .await;
        assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
        let other = self.signup("other@example.com").await;
        (admin, other)
    }

    /// Follows `url`; returns the feed id.
    async fn follow(&self, who: &str, url: &str, title: Option<&str>) -> i64 {
        let r = self
            .send(
                "POST",
                "/api/v1/subscriptions",
                Some(who),
                Some(json!({"url": url, "title": title})),
            )
            .await;
        assert_eq!(r.status, StatusCode::CREATED, "{:?}", r.body);
        r.body["feed_id"].as_i64().unwrap()
    }

    async fn create_list(&self, who: &str, body: Value) -> Value {
        let r = self
            .send("POST", "/api/v1/lists", Some(who), Some(body))
            .await;
        assert_eq!(r.status, StatusCode::CREATED, "{:?}", r.body);
        r.body
    }

    async fn add_feeds(&self, who: &str, list_id: i64, feed_ids: &[i64]) -> Reply {
        self.send(
            "POST",
            &format!("/api/v1/lists/{list_id}/feeds"),
            Some(who),
            Some(json!({ "feed_ids": feed_ids })),
        )
        .await
    }

    async fn entries(&self, feed_id: i64, items: &[(&str, &str)]) {
        let now = chrono::Utc::now();
        let entries: Vec<NewEntry> = items
            .iter()
            .enumerate()
            .map(|(n, (title, summary))| NewEntry {
                guid: format!("{feed_id}-{n}"),
                dedupe_hash: format!("{feed_id}-{n}"),
                url: Some(format!("https://site.example/{feed_id}/{n}?a=1&b=2")),
                title: Some((*title).to_owned()),
                summary: Some((*summary).to_owned()),
                published_at: Some(now - chrono::Duration::minutes(n as i64)),
                ..Default::default()
            })
            .collect();
        self.store.insert_entries(feed_id, &entries).await.unwrap();
    }
}

fn public(slug: &str) -> String {
    format!("/api/v1/public/lists/{slug}")
}

#[sqlx::test(migrator = "lumen_store::MIGRATOR")]
async fn lists_belong_to_their_owner(pool: sqlx::PgPool) {
    let c = Client::new(pool);
    let (a, b) = c.two_users(100).await;
    let f1 = c.follow(&a, "https://one.example/feed", None).await;
    let f2 = c.follow(&a, "https://two.example/feed", None).await;
    let fb = c.follow(&b, "https://bee.example/feed", None).await;
    c.entries(f1, &[("one-0", ""), ("one-1", ""), ("one-2", "")])
        .await;
    c.entries(f2, &[("two-0", "")]).await;

    let list = c
        .create_list(
            &a,
            json!({"title": "Morning", "description": "First reads"}),
        )
        .await;
    let id = list["id"].as_i64().unwrap();
    assert_eq!(list["is_public"], false);
    assert_eq!(list["share_slug"].as_str().unwrap().len(), 22);
    assert_eq!(list["feed_ids"], json!([]));
    let bad = c
        .send(
            "POST",
            "/api/v1/lists",
            Some(&a),
            Some(json!({"title": " "})),
        )
        .await;
    assert_eq!(bad.status, StatusCode::UNPROCESSABLE_ENTITY);

    // Only feeds a follows can go in; nothing is added when one isn't.
    let r = c.add_feeds(&a, id, &[f1, fb]).await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{:?}", r.body);
    let r = c.add_feeds(&a, id, &[f2, f1]).await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
    assert_eq!(r.body["feed_ids"], json!([f2, f1]));
    let r = c
        .send(
            "PUT",
            &format!("/api/v1/lists/{id}/feeds/order"),
            Some(&a),
            Some(json!({"feed_ids": [f1]})),
        )
        .await;
    assert_eq!(r.body["feed_ids"], json!([f1, f2]));

    // b gets 404 for everything about a's list.
    for (method, path, body) in [
        ("GET", format!("/api/v1/lists/{id}"), None),
        (
            "PATCH",
            format!("/api/v1/lists/{id}"),
            Some(json!({"title": "Mine now"})),
        ),
        ("DELETE", format!("/api/v1/lists/{id}"), None),
        ("POST", format!("/api/v1/lists/{id}/slug"), None),
        (
            "POST",
            format!("/api/v1/lists/{id}/feeds"),
            Some(json!({"feed_ids": [fb]})),
        ),
        (
            "PUT",
            format!("/api/v1/lists/{id}/feeds/order"),
            Some(json!({"feed_ids": [f2]})),
        ),
        ("DELETE", format!("/api/v1/lists/{id}/feeds/{f1}"), None),
        ("GET", format!("/api/v1/entries?list_id={id}"), None),
    ] {
        let r = c.send(method, &path, Some(&b), body).await;
        assert_eq!(r.status, StatusCode::NOT_FOUND, "{method} {path}");
    }
    let r = c.get("/api/v1/lists", Some(&b)).await;
    assert_eq!(r.body, json!([]));

    // The list's timeline: only its feeds, paginated.
    let page = c
        .get(&format!("/api/v1/entries?list_id={id}&limit=3"), Some(&a))
        .await;
    assert_eq!(page.status, StatusCode::OK);
    assert_eq!(page.body["entries"].as_array().unwrap().len(), 3);
    let cursor = page.body["next_cursor"].as_str().unwrap();
    let rest = c
        .get(
            &format!("/api/v1/entries?list_id={id}&limit=3&cursor={cursor}"),
            Some(&a),
        )
        .await;
    assert_eq!(rest.body["entries"].as_array().unwrap().len(), 1);
    assert!(rest.body["next_cursor"].is_null());

    // The library has the list with its unread count.
    let lib = c.get("/api/v1/library", Some(&a)).await;
    assert_eq!(lib.body["lists"][0]["id"], id);
    assert_eq!(lib.body["lists"][0]["title"], "Morning");
    assert_eq!(lib.body["lists"][0]["unread_count"], 4);
    c.send(
        "POST",
        "/api/v1/entries/mark-read",
        Some(&a),
        Some(json!({"scope": "feed", "id": f1})),
    )
    .await;
    let lib = c.get("/api/v1/library", Some(&a)).await;
    assert_eq!(lib.body["lists"][0]["unread_count"], 1);

    // Rename, describe, remove a feed, delete.
    let r = c
        .send(
            "PATCH",
            &format!("/api/v1/lists/{id}"),
            Some(&a),
            Some(json!({"title": "Evening", "description": "Later", "view_type": 2})),
        )
        .await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(r.body["title"], "Evening");
    assert_eq!(r.body["view_type"], 2);
    let r = c
        .send(
            "DELETE",
            &format!("/api/v1/lists/{id}/feeds/{f1}"),
            Some(&a),
            None,
        )
        .await;
    assert_eq!(r.status, StatusCode::NO_CONTENT);
    assert_eq!(
        c.get(&format!("/api/v1/lists/{id}"), Some(&a)).await.body["feed_ids"],
        json!([f2])
    );
    let r = c
        .send("DELETE", &format!("/api/v1/lists/{id}"), Some(&a), None)
        .await;
    assert_eq!(r.status, StatusCode::NO_CONTENT);
    assert_eq!(
        c.get(&format!("/api/v1/lists/{id}"), Some(&a)).await.status,
        StatusCode::NOT_FOUND
    );
}

#[sqlx::test(migrator = "lumen_store::MIGRATOR")]
async fn public_pages_follow_visibility_and_the_slug(pool: sqlx::PgPool) {
    let c = Client::with_config(
        pool,
        ApiConfig {
            public_url: Some("https://reader.example/".parse().unwrap()),
            rsshub: Some(RsshubSettings {
                url: "https://rsshub.internal".into(),
                key: Some("sekrit-key".into()),
                ..Default::default()
            }),
            ..Default::default()
        },
    );
    let (a, _) = c.two_users(100).await;
    let f1 = c
        .follow(&a, "https://one.example/feed", Some("My private name"))
        .await;
    let hub = c.follow(&a, "rsshub://github/issue/a/b", None).await;
    c.entries(
        f1,
        &[
            ("<script>alert(1)</script> Tom & Jerry", "a < b && c"),
            ("Second", "plain"),
        ],
    )
    .await;
    let list = c
        .create_list(&a, json!({"title": "Shared <stuff> & more"}))
        .await;
    let id = list["id"].as_i64().unwrap();
    let slug = list["share_slug"].as_str().unwrap().to_owned();
    c.add_feeds(&a, id, &[f1, hub]).await;

    // Private, unknown and malformed slugs all answer the same 404.
    let private = c.get(&public(&slug), None).await;
    let unknown = c.get(&public("AAAAAAAAAAAAAAAAAAAAAA"), None).await;
    let malformed = c.get(&public("nope"), None).await;
    for r in [&private, &unknown, &malformed] {
        assert_eq!(r.status, StatusCode::NOT_FOUND);
        assert_eq!(r.text, private.text);
    }
    for suffix in ["feed.xml", "opml"] {
        let r = c.get(&format!("{}/{suffix}", public(&slug)), None).await;
        assert_eq!(r.status, StatusCode::NOT_FOUND, "{suffix}");
        assert_eq!(r.text, private.text);
    }

    // Public: readable without signing in.
    let r = c
        .send(
            "PATCH",
            &format!("/api/v1/lists/{id}"),
            Some(&a),
            Some(json!({"is_public": true})),
        )
        .await;
    assert_eq!(r.body["is_public"], true);
    let page = c.get(&public(&slug), None).await;
    assert_eq!(page.status, StatusCode::OK, "{:?}", page.body);
    assert_eq!(page.headers[header::CACHE_CONTROL], "public, max-age=300");
    assert_eq!(page.body["title"], "Shared <stuff> & more");
    let feeds = page.body["feeds"].as_array().unwrap();
    assert_eq!(feeds.len(), 2);
    // The feed's own title (none yet: its address), never the owner's.
    assert_eq!(feeds[0]["feed_url"], "https://one.example/feed");
    assert_eq!(feeds[0]["title"], "https://one.example/feed");
    // rsshub:// becomes the instance URL, without the access key.
    assert_eq!(
        feeds[1]["feed_url"],
        "https://rsshub.internal/github/issue/a/b"
    );
    let entries = page.body["entries"].as_array().unwrap();
    assert_eq!(entries.len(), 2);
    assert_eq!(entries[0]["title"], "<script>alert(1)</script> Tom & Jerry");
    assert_eq!(entries[0]["feed_title"], "https://one.example/feed");
    assert!(page.body["next_cursor"].is_null());
    // Nothing about the owner or internal ids.
    for secret in [
        "owner@example.com",
        "My private name",
        "sekrit",
        "rsshub://",
        "read_at",
        "starred",
        "share_slug",
        "\"id\"",
        "feed_id",
        "subscription",
        "user",
    ] {
        assert!(
            !page.text.contains(secret),
            "{secret} leaked: {}",
            page.text
        );
    }

    // RSS: well formed, escaped, and the same entries.
    let rss = c.get(&format!("{}/feed.xml", public(&slug)), None).await;
    assert_eq!(rss.status, StatusCode::OK);
    assert_eq!(
        rss.headers[header::CONTENT_TYPE],
        "application/rss+xml; charset=utf-8"
    );
    assert_eq!(rss.headers[header::CACHE_CONTROL], "public, max-age=300");
    assert!(!rss.text.contains("<script>"), "{}", rss.text);
    assert!(
        rss.text
            .contains("&lt;script&gt;alert(1)&lt;/script&gt; Tom &amp; Jerry")
    );
    assert!(rss.text.contains("a=1&amp;b=2"));
    assert!(
        rss.text
            .contains(&format!("<link>https://reader.example/l/{slug}</link>"))
    );
    assert!(!rss.text.contains("sekrit"));
    let mut reader = quick_xml_reader(&rss.text);
    reader.check();
    let parsed = lumen_core::parse_feed(rss.text.as_bytes(), "https://reader.example/x").unwrap();
    assert_eq!(parsed.title.as_deref(), Some("Shared <stuff> & more"));
    assert_eq!(parsed.entries.len(), 2);
    assert_eq!(
        parsed.entries[0].title.as_deref(),
        Some("<script>alert(1)</script> Tom & Jerry")
    );

    // OPML: the list's feeds, importable anywhere.
    let r = c.get(&format!("{}/opml", public(&slug)), None).await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(
        r.headers[header::CONTENT_TYPE],
        "text/x-opml; charset=utf-8"
    );
    let doc = opml::parse(&r.text).unwrap();
    assert_eq!(doc.title.as_deref(), Some("Shared <stuff> & more"));
    let urls: Vec<&str> = doc.feeds().iter().map(|f| f.xml_url.as_str()).collect();
    assert_eq!(
        urls,
        [
            "https://one.example/feed",
            "https://rsshub.internal/github/issue/a/b"
        ]
    );
    assert!(!r.text.contains("sekrit"));

    // A new slug retires the old link at once.
    let r = c
        .send("POST", &format!("/api/v1/lists/{id}/slug"), Some(&a), None)
        .await;
    let fresh = r.body["share_slug"].as_str().unwrap().to_owned();
    assert_ne!(fresh, slug);
    assert_eq!(
        c.get(&public(&slug), None).await.status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(c.get(&public(&fresh), None).await.status, StatusCode::OK);

    // Private again: gone.
    c.send(
        "PATCH",
        &format!("/api/v1/lists/{id}"),
        Some(&a),
        Some(json!({"is_public": false})),
    )
    .await;
    let r = c.get(&public(&fresh), None).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    assert_eq!(r.text, private.text);
}

/// Reads a whole document with a strict XML reader.
struct XmlCheck<'a>(quick_xml::Reader<&'a [u8]>);

fn quick_xml_reader(text: &str) -> XmlCheck<'_> {
    XmlCheck(quick_xml::Reader::from_str(text))
}

impl XmlCheck<'_> {
    fn check(&mut self) {
        let mut depth = 0i32;
        loop {
            match self.0.read_event().expect("well-formed XML") {
                quick_xml::events::Event::Start(_) => depth += 1,
                quick_xml::events::Event::End(_) => depth -= 1,
                quick_xml::events::Event::Eof => break,
                _ => {}
            }
        }
        assert_eq!(depth, 0, "unbalanced elements");
    }
}

#[sqlx::test(migrator = "lumen_store::MIGRATOR")]
async fn public_pages_paginate(pool: sqlx::PgPool) {
    let c = Client::new(pool);
    let (a, _) = c.two_users(100).await;
    let f = c.follow(&a, "https://one.example/feed", None).await;
    let items: Vec<(String, &str)> = (0..55).map(|n| (format!("Item {n}"), "")).collect();
    let items: Vec<(&str, &str)> = items.iter().map(|(t, s)| (t.as_str(), *s)).collect();
    c.entries(f, &items).await;
    let list = c
        .create_list(&a, json!({"title": "Big", "is_public": true}))
        .await;
    let slug = list["share_slug"].as_str().unwrap();
    c.add_feeds(&a, list["id"].as_i64().unwrap(), &[f]).await;

    let first = c.get(&public(slug), None).await;
    assert_eq!(first.body["entries"].as_array().unwrap().len(), 50);
    assert_eq!(first.body["entries"][0]["title"], "Item 0");
    let cursor = first.body["next_cursor"].as_str().unwrap();
    let second = c
        .get(&format!("{}?cursor={cursor}", public(slug)), None)
        .await;
    assert_eq!(second.body["entries"].as_array().unwrap().len(), 5);
    assert_eq!(second.body["entries"][4]["title"], "Item 54");
    assert!(second.body["next_cursor"].is_null());
    let bad = c.get(&format!("{}?cursor=x", public(slug)), None).await;
    assert_eq!(bad.status, StatusCode::UNPROCESSABLE_ENTITY);

    // The RSS feed carries the newest 50.
    let rss = c.get(&format!("{}/feed.xml", public(slug)), None).await;
    assert_eq!(rss.text.matches("<item>").count(), 50);
}

#[sqlx::test(migrator = "lumen_store::MIGRATOR")]
async fn only_get_on_public_paths_skips_sign_in(pool: sqlx::PgPool) {
    let c = Client::new(pool);
    let (a, _) = c.two_users(100).await;
    let list = c
        .create_list(&a, json!({"title": "Open", "is_public": true}))
        .await;
    let slug = list["share_slug"].as_str().unwrap();
    assert_eq!(c.get(&public(slug), None).await.status, StatusCode::OK);

    for (method, path) in [
        ("POST", format!("{}/subscribe", public(slug))),
        ("GET", "/api/v1/lists".to_owned()),
        ("GET", format!("/api/v1/lists/{}", list["id"])),
        ("GET", "/api/v1/publicity".to_owned()),
        ("GET", "/api/v1/public".to_owned()),
        ("GET", "/api/v1/public/../library".to_owned()),
        ("GET", "/api/v1/public/lists/..%2F..%2Flibrary".to_owned()),
        ("GET", "/api/v1/public//library".to_owned()),
        ("DELETE", public(slug)),
        ("PUT", public(slug)),
        ("HEAD", public(slug)),
    ] {
        let r = c.send(method, &path, None, None).await;
        assert_eq!(r.status, StatusCode::UNAUTHORIZED, "{method} {path}");
    }
}

#[sqlx::test(migrator = "lumen_store::MIGRATOR")]
async fn subscribe_to_a_whole_list_respects_the_cap(pool: sqlx::PgPool) {
    let c = Client::new(pool);
    let (a, b) = c.two_users(2).await;
    let f1 = c.follow(&a, "https://one.example/feed", None).await;
    let f2 = c.follow(&a, "https://two.example/feed", None).await;
    // The owner hits the cap of 2; raise it for them to add a third feed.
    c.send(
        "PUT",
        "/api/v1/admin/settings",
        Some(&a),
        Some(json!({"registration": "open", "max_feeds_per_user": 100})),
    )
    .await;
    let f3 = c.follow(&a, "https://three.example/feed", None).await;
    c.send(
        "PUT",
        "/api/v1/admin/settings",
        Some(&a),
        Some(json!({"registration": "open", "max_feeds_per_user": 2})),
    )
    .await;
    c.follow(&b, "https://two.example/feed", None).await;

    let list = c
        .create_list(&a, json!({"title": "Three", "view_type": 1}))
        .await;
    let slug = list["share_slug"].as_str().unwrap().to_owned();
    let id = list["id"].as_i64().unwrap();
    c.add_feeds(&a, id, &[f1, f2, f3]).await;
    let subscribe = format!("{}/subscribe", public(&slug));

    // Private: 404, like the pages.
    let r = c.send("POST", &subscribe, Some(&b), None).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    c.send(
        "PATCH",
        &format!("/api/v1/lists/{id}"),
        Some(&a),
        Some(json!({"is_public": true})),
    )
    .await;

    // Needs an account, and a cookie POST must come from Lumen itself.
    let r = c.send("POST", &subscribe, None, None).await;
    assert_eq!(r.status, StatusCode::UNAUTHORIZED);
    let r = c
        .send_with("POST", &subscribe, Some(&b), None, "cross-site")
        .await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);

    // b follows two.example already and may follow one more feed.
    let r = c.send("POST", &subscribe, Some(&b), None).await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
    assert_eq!(r.body["added"], 1);
    assert_eq!(r.body["existing"], 1);
    let failed = r.body["failed"].as_array().unwrap();
    assert_eq!(failed.len(), 1);
    assert_eq!(failed[0]["url"], "https://three.example/feed");
    assert!(failed[0]["reason"].as_str().unwrap().contains("feed_limit"));
    let lib = c.get("/api/v1/library", Some(&b)).await;
    let subs = lib.body["subscriptions"].as_array().unwrap();
    assert_eq!(subs.len(), 2);
    // New subscriptions take the list's view.
    let new = subs
        .iter()
        .find(|s| s["url"] == "https://one.example/feed")
        .unwrap();
    assert_eq!(new["view_type"], 1);
    assert!(new["folder_id"].is_null());

    // Again: nothing new.
    let r = c.send("POST", &subscribe, Some(&b), None).await;
    assert_eq!(r.body["added"], 0);
    assert_eq!(r.body["existing"], 2);
}

#[sqlx::test(migrator = "lumen_store::MIGRATOR")]
async fn public_pages_are_rate_limited(pool: sqlx::PgPool) {
    let c = Client::new(pool);
    // Probing slugs counts too (and costs no database lookup).
    let mut limited = false;
    for _ in 0..200 {
        let r = c.get(&public("probe"), None).await;
        if r.status == StatusCode::TOO_MANY_REQUESTS {
            limited = true;
            break;
        }
        assert_eq!(r.status, StatusCode::NOT_FOUND);
    }
    assert!(limited);
}

#[sqlx::test(migrator = "lumen_store::MIGRATOR")]
async fn chosen_addresses_pictures_and_json_feed(pool: sqlx::PgPool) {
    let c = Client::with_config(
        pool,
        ApiConfig {
            public_url: Some("https://reader.example/".parse().unwrap()),
            ..Default::default()
        },
    );
    let (a, b) = c.two_users(100).await;
    let feed = c.follow(&a, "https://one.example/feed", Some("Mine")).await;
    c.entries(feed, &[("Newest", "n"), ("Older", "o")]).await;
    let list = c
        .create_list(
            &a,
            json!({"title": "Picks", "is_public": true,
                   "image_url": "https://img.example/cover.png"}),
        )
        .await;
    assert_eq!(list["image_url"], "https://img.example/cover.png");
    assert_eq!(list["custom_slug"], Value::Null);
    let id = list["id"].as_i64().unwrap();
    let random = list["share_slug"].as_str().unwrap().to_owned();
    assert_eq!(c.add_feeds(&a, id, &[feed]).await.status, StatusCode::OK);
    let address = |slug: Value| json!({ "slug": slug });
    let put = |who: &str, list: i64, body: Value| {
        let who = who.to_owned();
        let c = &c;
        async move {
            c.send(
                "PUT",
                &format!("/api/v1/lists/{list}/address"),
                Some(&who),
                Some(body),
            )
            .await
        }
    };

    // Shape and reserved words are refused with a reason.
    for bad in ["ab", "has space", "-x-", "a--b", "admin", "RSS", "café"] {
        let r = put(&a, id, address(json!(bad))).await;
        assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{bad}");
        assert!(r.body["message"].as_str().is_some_and(|m| !m.is_empty()));
    }
    // Chosen (any case, stored lower), and the list answers there signed
    // out, while the random link keeps working.
    let r = put(&a, id, address(json!(" Morning-Picks "))).await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
    assert_eq!(r.body["custom_slug"], "morning-picks");
    let page = c.get(&public("morning-picks"), None).await;
    assert_eq!(page.status, StatusCode::OK);
    assert_eq!(page.body["title"], "Picks");
    assert_eq!(page.body["address"], "morning-picks");
    assert_eq!(page.body["image_url"], "https://img.example/cover.png");
    assert_eq!(
        c.get(&public("Morning-Picks"), None).await.status,
        StatusCode::OK
    );
    assert_eq!(c.get(&public(&random), None).await.status, StatusCode::OK);
    // Someone else's list: not found; someone else's address: taken.
    let theirs = c
        .create_list(&b, json!({"title": "Theirs", "is_public": true}))
        .await["id"]
        .as_i64()
        .unwrap();
    assert_eq!(
        put(&b, id, address(json!("stolen"))).await.status,
        StatusCode::NOT_FOUND
    );
    let taken = put(&b, theirs, address(json!("morning-picks"))).await;
    assert_eq!(taken.status, StatusCode::CONFLICT);
    assert_eq!(taken.body["error"], "address_taken");

    // JSON Feed: valid, linked to the chosen address, with the picture.
    let feed_json = c.get(&format!("{}/feed.json", public(&random)), None).await;
    assert_eq!(feed_json.status, StatusCode::OK);
    assert!(
        feed_json.headers[header::CONTENT_TYPE]
            .to_str()
            .unwrap()
            .starts_with("application/feed+json")
    );
    assert_eq!(
        feed_json.headers[header::CACHE_CONTROL],
        "public, max-age=300"
    );
    let doc = &feed_json.body;
    assert_eq!(doc["version"], "https://jsonfeed.org/version/1.1");
    assert_eq!(doc["title"], "Picks");
    assert_eq!(
        doc["home_page_url"],
        "https://reader.example/l/morning-picks"
    );
    assert_eq!(
        doc["feed_url"],
        "https://reader.example/api/v1/public/lists/morning-picks/feed.json"
    );
    assert_eq!(doc["icon"], "https://img.example/cover.png");
    let items = doc["items"].as_array().unwrap();
    assert_eq!(items.len(), 2);
    assert_eq!(items[0]["title"], "Newest");
    assert_eq!(items[0]["_source"]["title"], "https://one.example/feed");
    for item in items {
        assert!(item["id"].as_str().is_some_and(|s| !s.is_empty()));
        assert!(item["content_text"].is_string());
    }
    // The subscriber's own title for the feed never leaks.
    assert!(!feed_json.text.contains("Mine"));
    let parsed = lumen_core::parse_feed(feed_json.text.as_bytes(), "https://x.example/").unwrap();
    assert_eq!(parsed.entries.len(), 2);
    // RSS carries the picture too.
    let rss = c
        .get(&format!("{}/feed.xml", public("morning-picks")), None)
        .await;
    assert!(
        rss.text
            .contains("<url>https://img.example/cover.png</url>")
    );

    // Short links next to the page redirect to the files.
    for file in ["feed.xml", "feed.json", "opml"] {
        let r = c.get(&format!("/l/morning-picks/{file}"), None).await;
        assert_eq!(r.status, StatusCode::PERMANENT_REDIRECT, "{file}");
        assert_eq!(
            r.headers[header::LOCATION],
            format!("/api/v1/public/lists/morning-picks/{file}")
        );
    }
    for bad in [
        "/l/morning-picks/other",
        "/l/a%2Fb/feed.xml",
        "/l/ab/feed.json",
    ] {
        assert_eq!(
            c.get(bad, None).await.status,
            StatusCode::NOT_FOUND,
            "{bad}"
        );
    }

    // Changing the address retires the old one; clearing leaves the
    // random link.
    let moved = put(&a, id, address(json!("evening-picks"))).await;
    assert_eq!(moved.status, StatusCode::OK);
    assert_eq!(
        c.get(&public("morning-picks"), None).await.status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        c.get(&public("evening-picks"), None).await.status,
        StatusCode::OK
    );
    // Now free for others.
    assert_eq!(
        put(&b, theirs, address(json!("morning-picks")))
            .await
            .status,
        StatusCode::OK
    );
    let cleared = put(&a, id, address(Value::Null)).await;
    assert_eq!(cleared.body["custom_slug"], Value::Null);
    assert_eq!(
        c.get(&public("evening-picks"), None).await.status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(c.get(&public(&random), None).await.status, StatusCode::OK);

    // Pictures: https only; "" or null removes.
    let patch = |body: Value| {
        let c = &c;
        let a = a.clone();
        async move {
            c.send(
                "PATCH",
                &format!("/api/v1/lists/{id}"),
                Some(&a),
                Some(body),
            )
            .await
        }
    };
    let r = patch(json!({"image_url": "http://img.example/x.png"})).await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    let r = patch(json!({"image_url": "javascript:alert(1)"})).await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    let r = patch(json!({"title": "Still picks"})).await;
    assert_eq!(
        r.body["image_url"], "https://img.example/cover.png",
        "left alone"
    );
    let r = patch(json!({"image_url": ""})).await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(r.body["image_url"], Value::Null);
    let r = c
        .send(
            "POST",
            "/api/v1/lists",
            Some(&a),
            Some(json!({"title": "Bad", "image_url": "ftp://x.example/a.png"})),
        )
        .await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
}
