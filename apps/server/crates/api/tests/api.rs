//! End-to-end tests of the `/api/v1` router against a real Postgres database
//! (`DATABASE_URL`; each test gets its own database from `#[sqlx::test]`).

use std::sync::Arc;

use axum::{
    Router,
    body::Body,
    http::{Request, StatusCode, header},
};
use http_body_util::BodyExt;
use lumen_api::{ApiConfig, AppState, events::Events, router};
use lumen_core::{FetchSettings, Fetcher, Guard, PrivateNetworks, RsshubSettings};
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
    cookie: Option<String>,
    set_cookie: Option<String>,
    body: Value,
}

impl Client {
    fn new(pool: sqlx::PgPool) -> Self {
        Self::with_config(pool, ApiConfig::default())
    }

    /// The guard blocks private networks except the `127.0.0.1` literal, so
    /// tests can reach wiremock and nothing else local.
    fn with_config(pool: sqlx::PgPool, config: ApiConfig) -> Self {
        let store = Store::from_pool(pool);
        let guard = Guard::new(PrivateNetworks::Block, ["127.0.0.1"]);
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

    /// Sends a request. `auth` is a cookie value (`lumen_session=…`) or a
    /// bearer token (`lmn_…`). Browser-like requests carry a same-origin
    /// `Sec-Fetch-Site`.
    async fn send(
        &self,
        method: &str,
        path: &str,
        auth: Option<&str>,
        body: Option<Value>,
    ) -> Reply {
        self.send_with(method, path, auth, body, Some("same-origin"))
            .await
    }

    async fn send_with(
        &self,
        method: &str,
        path: &str,
        auth: Option<&str>,
        body: Option<Value>,
        fetch_site: Option<&str>,
    ) -> Reply {
        let mut req = Request::builder().method(method).uri(path);
        if let Some(site) = fetch_site {
            req = req.header("sec-fetch-site", site);
        }
        match auth {
            Some(token) if token.starts_with("lmn_") => {
                req = req.header(header::AUTHORIZATION, format!("Bearer {token}"));
            }
            Some(cookie) => req = req.header(header::COOKIE, cookie),
            None => {}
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
        let set_cookie = resp
            .headers()
            .get(header::SET_COOKIE)
            .map(|v| v.to_str().unwrap().to_owned());
        let cookie = set_cookie
            .as_deref()
            .map(|c| c.split(';').next().unwrap().to_owned());
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        let body = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
        Reply {
            status,
            cookie,
            set_cookie,
            body,
        }
    }

    async fn signup(&self, username: &str, extra: Value) -> Reply {
        let mut body = json!({ "username": username, "password": "a long password" });
        body.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        self.send("POST", "/api/v1/auth/signup", None, Some(body))
            .await
    }
}

#[sqlx::test(migrator = "lumen_store::MIGRATOR")]
async fn setup_registration_and_invites(pool: sqlx::PgPool) {
    let c = Client::new(pool);
    let meta = c.send("GET", "/api/v1/meta", None, None).await;
    assert_eq!(meta.status, StatusCode::OK);
    assert_eq!(meta.body["setup_required"], true);

    // The first account is the admin and gets a strict session cookie.
    let admin = c.signup("admin", json!({})).await;
    assert_eq!(admin.status, StatusCode::OK, "{:?}", admin.body);
    assert_eq!(admin.body["user"]["is_admin"], true);
    let set_cookie = admin.set_cookie.unwrap();
    assert!(set_cookie.contains("HttpOnly"));
    assert!(set_cookie.contains("SameSite=Strict"));
    let admin_cookie = admin.cookie.unwrap();

    // Default registration is invite-only.
    let meta = c.send("GET", "/api/v1/meta", None, None).await;
    assert_eq!(meta.body["registration"], "invite_only");
    let denied = c.signup("bravo", json!({})).await;
    assert_eq!(denied.status, StatusCode::FORBIDDEN);

    let invite = c
        .send(
            "POST",
            "/api/v1/admin/invites",
            Some(&admin_cookie),
            Some(json!({"note": "for b"})),
        )
        .await;
    assert_eq!(invite.status, StatusCode::CREATED);
    let code = invite.body["code"].as_str().unwrap().to_owned();

    let bad = c.signup("bravo", json!({"invite_code": "nope"})).await;
    assert_eq!(bad.status, StatusCode::FORBIDDEN);
    assert_eq!(bad.body["error"], "invalid_invite");
    let b = c.signup("bravo", json!({"invite_code": code})).await;
    assert_eq!(b.status, StatusCode::OK);
    assert_eq!(b.body["user"]["is_admin"], false);
    let reused = c.signup("charlie", json!({"invite_code": code})).await;
    assert_eq!(reused.status, StatusCode::FORBIDDEN);

    // A non-admin can't reach admin routes.
    let b_cookie = b.cookie.unwrap();
    let forbidden = c
        .send("GET", "/api/v1/admin/users", Some(&b_cookie), None)
        .await;
    assert_eq!(forbidden.status, StatusCode::FORBIDDEN);

    // Closing registration blocks even with an invite.
    let closed = c
        .send(
            "PUT",
            "/api/v1/admin/settings",
            Some(&admin_cookie),
            Some(json!({"registration": "closed", "max_feeds_per_user": 10})),
        )
        .await;
    assert_eq!(closed.status, StatusCode::OK);
    let denied = c.signup("delta", json!({})).await;
    assert_eq!(denied.status, StatusCode::FORBIDDEN);
}

/// Without a working invite, sign-up says the same whether or not the
/// username exists: before, a taken one answered 409 `username_taken`
/// (checked before the invite), which told anyone which accounts exist.
#[sqlx::test(migrator = "lumen_store::MIGRATOR")]
async fn invite_only_sign_up_doesnt_say_which_usernames_exist(pool: sqlx::PgPool) {
    let c = Client::new(pool);
    let admin = c.signup("admin", json!({})).await.cookie.unwrap();
    let invite = |note: &'static str| {
        let (c, admin) = (&c, &admin);
        async move {
            let r = c
                .send(
                    "POST",
                    "/api/v1/admin/invites",
                    Some(admin),
                    Some(json!({ "note": note })),
                )
                .await;
            assert_eq!(r.status, StatusCode::CREATED);
            r.body["code"].as_str().unwrap().to_owned()
        }
    };
    let first = invite("first").await;
    assert_eq!(
        c.signup("bravo", json!({ "invite_code": first }))
            .await
            .status,
        StatusCode::OK
    );

    let taken = c.signup("Bravo", json!({ "invite_code": "guess" })).await;
    let free = c.signup("nobody", json!({ "invite_code": "guess" })).await;
    assert_eq!(taken.status, StatusCode::FORBIDDEN);
    assert_eq!((taken.status, &taken.body), (free.status, &free.body));
    assert_eq!(taken.body["error"], "invalid_invite");

    // With a working invite the name is checked, and the invite isn't
    // spent on a name that is taken.
    let second = invite("second").await;
    let r = c.signup("bravo", json!({ "invite_code": second })).await;
    assert_eq!(r.status, StatusCode::CONFLICT);
    assert_eq!(r.body["error"], "username_taken");
    let invites = c
        .send("GET", "/api/v1/admin/invites", Some(&admin), None)
        .await
        .body;
    let second = invites
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["note"] == "second")
        .unwrap();
    assert!(second["used_at"].is_null(), "{second:?}");
}

#[sqlx::test(migrator = "lumen_store::MIGRATOR")]
async fn sign_in_devices_and_sessions(pool: sqlx::PgPool) {
    let c = Client::new(pool);
    c.signup("myself", json!({})).await;

    let wrong = c
        .send(
            "POST",
            "/api/v1/auth/login",
            None,
            Some(json!({"username": "myself", "password": "wrong password"})),
        )
        .await;
    assert_eq!(wrong.status, StatusCode::UNAUTHORIZED);
    let unknown = c
        .send(
            "POST",
            "/api/v1/auth/login",
            None,
            Some(json!({"username": "nobody", "password": "a long password"})),
        )
        .await;
    assert_eq!(unknown.status, StatusCode::UNAUTHORIZED);
    assert_eq!(unknown.body["error"], wrong.body["error"]);

    // A device sign-in answers with a token and sets no cookie.
    let device = c
        .send(
            "POST",
            "/api/v1/auth/login",
            None,
            Some(json!({"username": "MYSELF", "password": "a long password", "device_name": "Laptop"})),
        )
        .await;
    assert_eq!(device.status, StatusCode::OK);
    assert!(device.set_cookie.is_none());
    let token = device.body["token"].as_str().unwrap().to_owned();
    let me = c
        .send("GET", "/api/v1/auth/session", Some(&token), None)
        .await;
    assert_eq!(me.status, StatusCode::OK);
    assert_eq!(me.body["user"]["username"], "myself");

    let sessions = c
        .send("GET", "/api/v1/account/sessions", Some(&token), None)
        .await;
    let list = sessions.body.as_array().unwrap();
    assert_eq!(list.len(), 2);
    let current = list.iter().find(|s| s["current"] == true).unwrap();
    assert_eq!(current["kind"], "device");
    assert_eq!(current["name"], "Laptop");

    // Changing the password signs out everything else.
    let changed = c
        .send(
            "POST",
            "/api/v1/account/password",
            Some(&token),
            Some(json!({"current": "a long password", "new": "another long one"})),
        )
        .await;
    assert_eq!(changed.status, StatusCode::NO_CONTENT);
    let sessions = c
        .send("GET", "/api/v1/account/sessions", Some(&token), None)
        .await;
    assert_eq!(sessions.body.as_array().unwrap().len(), 1);

    // Logging out revokes the token.
    let out = c
        .send("POST", "/api/v1/auth/logout", Some(&token), None)
        .await;
    assert_eq!(out.status, StatusCode::NO_CONTENT);
    let me = c
        .send("GET", "/api/v1/auth/session", Some(&token), None)
        .await;
    assert_eq!(me.status, StatusCode::UNAUTHORIZED);
}

#[sqlx::test(migrator = "lumen_store::MIGRATOR")]
async fn csrf_blocks_cross_site_cookie_writes(pool: sqlx::PgPool) {
    let c = Client::new(pool);
    let cookie = c.signup("myself", json!({})).await.cookie.unwrap();
    let body = json!({"name": "News"});

    let cross = c
        .send_with(
            "POST",
            "/api/v1/folders",
            Some(&cookie),
            Some(body.clone()),
            Some("cross-site"),
        )
        .await;
    assert_eq!(cross.status, StatusCode::FORBIDDEN);
    // Reads are fine cross-site (SameSite=Strict keeps the cookie off them anyway).
    let read = c
        .send_with(
            "GET",
            "/api/v1/library",
            Some(&cookie),
            None,
            Some("cross-site"),
        )
        .await;
    assert_eq!(read.status, StatusCode::OK);
    // Sign-in forms can't be posted from other sites either.
    let login = c
        .send_with(
            "POST",
            "/api/v1/auth/login",
            None,
            Some(json!({"username": "myself", "password": "a long password"})),
            Some("cross-site"),
        )
        .await;
    assert_eq!(login.status, StatusCode::FORBIDDEN);
    let ok = c
        .send("POST", "/api/v1/folders", Some(&cookie), Some(body))
        .await;
    assert_eq!(ok.status, StatusCode::CREATED);
}

#[sqlx::test(migrator = "lumen_store::MIGRATOR")]
async fn unauthenticated_requests_are_rejected(pool: sqlx::PgPool) {
    let c = Client::new(pool);
    for (method, path) in [
        ("GET", "/api/v1/library"),
        ("GET", "/api/v1/entries"),
        ("GET", "/api/v1/events"),
        ("GET", "/api/v1/auth/session"),
        ("GET", "/api/v1/admin/users"),
    ] {
        let r = c.send(method, path, None, None).await;
        assert_eq!(r.status, StatusCode::UNAUTHORIZED, "{path}");
    }
    let r = c
        .send("GET", "/api/v1/library", Some("lmn_forged"), None)
        .await;
    assert_eq!(r.status, StatusCode::UNAUTHORIZED);
}

/// An account has at most `EVENT_STREAMS` live update streams open: one
/// more is refused (429, `Retry-After`) rather than an open one closed
/// (clients reconnect a closed stream at once), until one closes. Other
/// accounts aren't affected.
#[sqlx::test(migrator = "lumen_store::MIGRATOR")]
async fn event_streams_are_capped_per_account(pool: sqlx::PgPool) {
    use lumen_api::limits::EVENT_STREAMS;

    let c = Client::new(pool);
    let cookie = c.signup("stream.reader", json!({})).await.cookie.unwrap();
    let open = |auth: String| {
        let app = c.app.clone();
        async move {
            let req = Request::builder()
                .uri("/api/v1/events")
                .header(header::COOKIE, auth)
                .body(Body::empty())
                .unwrap();
            app.oneshot(req).await.unwrap()
        }
    };
    let mut streams = Vec::new();
    for i in 0..EVENT_STREAMS {
        let resp = open(cookie.clone()).await;
        assert_eq!(resp.status(), StatusCode::OK, "stream {i}");
        streams.push(resp);
    }
    let refused = open(cookie.clone()).await;
    assert_eq!(refused.status(), StatusCode::TOO_MANY_REQUESTS);
    assert!(refused.headers().contains_key(header::RETRY_AFTER));
    let bytes = refused.into_body().collect().await.unwrap().to_bytes();
    let body: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(body["error"], "rate_limited");

    // Another account opens its own.
    let other = c
        .store
        .create_user(lumen_store::NewUser {
            username: "second_reader".into(),
            name: String::new(),
            password_hash: "x".into(),
            invite_code_hash: None,
            first_only: false,
        })
        .await
        .unwrap();
    let (token, hash) = lumen_api::auth::new_token();
    c.store
        .create_session(
            other.id,
            &hash,
            lumen_store::SessionKind::Device,
            "t",
            None,
            None,
        )
        .await
        .unwrap();
    let req = Request::builder()
        .uri("/api/v1/events")
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .body(Body::empty())
        .unwrap();
    let theirs = c.app.clone().oneshot(req).await.unwrap();
    assert_eq!(theirs.status(), StatusCode::OK);

    // A closed stream (a tab closed) frees its place.
    drop(streams.pop());
    let again = open(cookie.clone()).await;
    assert_eq!(again.status(), StatusCode::OK);
}

/// Titles of every page of `path` (which ends in a query string), two at a time.
async fn walk_titles(c: &Client, me: &str, path: &str) -> Vec<String> {
    let mut titles = Vec::new();
    let mut cursor: Option<String> = None;
    loop {
        let url = match &cursor {
            Some(cur) => format!("{path}&limit=2&cursor={cur}"),
            None => format!("{path}&limit=2"),
        };
        let page = c.send("GET", &url, Some(me), None).await;
        assert_eq!(page.status, StatusCode::OK, "{:?}", page.body);
        for e in page.body["entries"].as_array().unwrap() {
            titles.push(e["title"].as_str().unwrap().to_owned());
        }
        match page.body["next_cursor"].as_str() {
            Some(next) => cursor = Some(next.to_owned()),
            None => return titles,
        }
    }
}

#[sqlx::test(migrator = "lumen_store::MIGRATOR")]
async fn order_history_and_mark_read_bounds(pool: sqlx::PgPool) {
    let c = Client::new(pool);
    let me = c.signup("myself", json!({})).await.cookie.unwrap();
    let sub = c
        .send(
            "POST",
            "/api/v1/subscriptions",
            Some(&me),
            Some(json!({"url": "https://example.com/feed.xml"})),
        )
        .await;
    let feed_id = sub.body["feed_id"].as_i64().unwrap();
    // Item 0 is the newest.
    let items: Vec<NewEntry> = (0..5)
        .map(|n| NewEntry {
            guid: format!("g{n}"),
            dedupe_hash: format!("h{n}"),
            title: Some(format!("Item {n}")),
            published_at: Some(chrono::Utc::now() - chrono::Duration::minutes(n)),
            ..Default::default()
        })
        .collect();
    let ids = c.store.insert_entries(feed_id, &items).await.unwrap();

    // Both orders page through everything once, in opposite orders.
    let newest = walk_titles(&c, &me, "/api/v1/entries?order=newest").await;
    assert_eq!(newest, ["Item 0", "Item 1", "Item 2", "Item 3", "Item 4"]);
    let oldest = walk_titles(&c, &me, "/api/v1/entries?order=oldest").await;
    assert_eq!(oldest, ["Item 4", "Item 3", "Item 2", "Item 1", "Item 0"]);
    let bad = c
        .send("GET", "/api/v1/entries?order=sideways", Some(&me), None)
        .await;
    assert!(bad.status.is_client_error());

    // Mark above Item 2 (newest first): exactly the newer ones, returned.
    let above = c
        .send(
            "POST",
            "/api/v1/entries/mark-read",
            Some(&me),
            Some(json!({"scope": "feed", "id": feed_id, "newer_than": ids[2]})),
        )
        .await;
    assert_eq!(above.status, StatusCode::OK, "{:?}", above.body);
    let mut expected = vec![ids[0], ids[1]];
    expected.sort_unstable();
    assert_eq!(above.body["ids"], json!(expected));
    assert_eq!(above.body["count"], 2);
    // Below Item 3: only Item 4.
    let below = c
        .send(
            "POST",
            "/api/v1/entries/mark-read",
            Some(&me),
            Some(json!({"scope": "all", "older_than": ids[3]})),
        )
        .await;
    assert_eq!(below.body["ids"], json!([ids[4]]));
    let unread = walk_titles(&c, &me, "/api/v1/entries?unread=true").await;
    assert_eq!(unread, ["Item 2", "Item 3"]);
    // An unknown anchor is "not found"; a scope without its id is invalid.
    let unknown = c
        .send(
            "POST",
            "/api/v1/entries/mark-read",
            Some(&me),
            Some(json!({"scope": "all", "older_than": 999_999})),
        )
        .await;
    assert_eq!(unknown.status, StatusCode::NOT_FOUND);
    let no_id = c
        .send(
            "POST",
            "/api/v1/entries/mark-read",
            Some(&me),
            Some(json!({"scope": "feed"})),
        )
        .await;
    assert_eq!(no_id.status, StatusCode::UNPROCESSABLE_ENTITY);

    // Undo: mark exactly the returned ids unread again.
    let undo = c
        .send(
            "POST",
            "/api/v1/entries/state",
            Some(&me),
            Some(json!({"ids": above.body["ids"], "read": false})),
        )
        .await;
    assert_eq!(undo.body["ids"], json!(expected));

    // History: the read entry (Item 4), with its own cursor.
    let history = walk_titles(&c, &me, "/api/v1/entries?history=true&unread=true").await;
    assert_eq!(history, ["Item 4"]);
}

#[sqlx::test(migrator = "lumen_store::MIGRATOR")]
async fn library_and_entries(pool: sqlx::PgPool) {
    let c = Client::new(pool);
    let me = c.signup("myself", json!({})).await.cookie.unwrap();

    let folder = c
        .send(
            "POST",
            "/api/v1/folders",
            Some(&me),
            Some(json!({"name": "Tech"})),
        )
        .await;
    let folder_id = folder.body["id"].as_i64().unwrap();
    let sub = c
        .send(
            "POST",
            "/api/v1/subscriptions",
            Some(&me),
            Some(json!({"url": "example.com/feed.xml", "folder_id": folder_id})),
        )
        .await;
    assert_eq!(sub.status, StatusCode::CREATED, "{:?}", sub.body);
    assert_eq!(sub.body["url"], "https://example.com/feed.xml");
    let sub_id = sub.body["id"].as_i64().unwrap();
    let feed_id = sub.body["feed_id"].as_i64().unwrap();
    // A new feed gets a refresh job right away.
    assert_eq!(c.store.job_count().await.unwrap(), 1);

    let dup = c
        .send(
            "POST",
            "/api/v1/subscriptions",
            Some(&me),
            Some(json!({"url": "https://example.com/feed.xml"})),
        )
        .await;
    assert_eq!(dup.status, StatusCode::CONFLICT);
    let bad = c
        .send(
            "POST",
            "/api/v1/subscriptions",
            Some(&me),
            Some(json!({"url": "file:///etc/passwd"})),
        )
        .await;
    assert_eq!(bad.status, StatusCode::UNPROCESSABLE_ENTITY);

    // Entries arrive (as the refresh job would store them).
    let items: Vec<NewEntry> = (0..3)
        .map(|n| NewEntry {
            guid: format!("g{n}"),
            dedupe_hash: format!("h{n}"),
            title: Some(format!("Item {n}")),
            published_at: Some(chrono::Utc::now() - chrono::Duration::minutes(n)),
            ..Default::default()
        })
        .collect();
    let ids = c.store.insert_entries(feed_id, &items).await.unwrap();

    let page = c
        .send("GET", "/api/v1/entries?limit=2", Some(&me), None)
        .await;
    assert_eq!(page.status, StatusCode::OK);
    assert_eq!(page.body["entries"].as_array().unwrap().len(), 2);
    let cursor = page.body["next_cursor"].as_str().unwrap().to_owned();
    let page2 = c
        .send(
            "GET",
            &format!("/api/v1/entries?limit=2&cursor={cursor}"),
            Some(&me),
            None,
        )
        .await;
    assert_eq!(page2.body["entries"].as_array().unwrap().len(), 1);
    assert!(page2.body["next_cursor"].is_null());

    let changed = c
        .send(
            "POST",
            "/api/v1/entries/state",
            Some(&me),
            Some(json!({"ids": [ids[0]], "read": true, "starred": true})),
        )
        .await;
    assert_eq!(changed.body["ids"], json!([ids[0]]));
    let entry = c
        .send(
            "GET",
            &format!("/api/v1/entries/{}", ids[0]),
            Some(&me),
            None,
        )
        .await;
    assert!(entry.body["starred_at"].is_string());
    assert!(entry.body["read_at"].is_string());

    let library = c.send("GET", "/api/v1/library", Some(&me), None).await;
    assert_eq!(library.body["subscriptions"][0]["unread_count"], 2);

    let marked = c
        .send(
            "POST",
            "/api/v1/entries/mark-read",
            Some(&me),
            Some(json!({"scope": "folder", "id": folder_id})),
        )
        .await;
    assert_eq!(marked.body["count"], 2);
    let unread = c
        .send("GET", "/api/v1/entries?unread=true", Some(&me), None)
        .await;
    assert!(unread.body["entries"].as_array().unwrap().is_empty());

    // Another account sees none of it.
    let invite_less = c
        .send(
            "PUT",
            "/api/v1/admin/settings",
            Some(&me),
            Some(json!({"registration": "open"})),
        )
        .await;
    assert_eq!(invite_less.status, StatusCode::OK);
    let other = c.signup("other", json!({})).await.cookie.unwrap();
    let hidden = c
        .send(
            "GET",
            &format!("/api/v1/entries/{}", ids[0]),
            Some(&other),
            None,
        )
        .await;
    assert_eq!(hidden.status, StatusCode::NOT_FOUND);
    let steal = c
        .send(
            "DELETE",
            &format!("/api/v1/subscriptions/{sub_id}"),
            Some(&other),
            None,
        )
        .await;
    assert_eq!(steal.status, StatusCode::NOT_FOUND);

    let gone = c
        .send(
            "DELETE",
            &format!("/api/v1/subscriptions/{sub_id}"),
            Some(&me),
            None,
        )
        .await;
    assert_eq!(gone.status, StatusCode::NO_CONTENT);
}

/// Percent-encodes a query parameter value.
fn enc(value: &str) -> String {
    value
        .bytes()
        .map(|b| {
            if b.is_ascii_alphanumeric() {
                (b as char).to_string()
            } else {
                format!("%{b:02X}")
            }
        })
        .collect()
}

/// lu-82n: "Mark all as read" with the mark of the list's first page
/// leaves entries stored after it loaded, even ones stored with an older
/// time; later pages carry no mark; the old `until` still works.
#[sqlx::test(migrator = "lumen_store::MIGRATOR")]
async fn mark_read_up_to_the_lists_mark(pool: sqlx::PgPool) {
    let c = Client::new(pool);
    let me = c.signup("myself", json!({})).await.cookie.unwrap();
    let sub = c
        .send(
            "POST",
            "/api/v1/subscriptions",
            Some(&me),
            Some(json!({"url": "https://example.com/feed.xml"})),
        )
        .await;
    let feed_id = sub.body["feed_id"].as_i64().unwrap();
    let item = |n: i64| NewEntry {
        guid: format!("g{n}"),
        dedupe_hash: format!("h{n}"),
        title: Some(format!("Item {n}")),
        published_at: Some(chrono::Utc::now() - chrono::Duration::minutes(n)),
        ..Default::default()
    };
    let shown = c
        .store
        .insert_entries(feed_id, &[item(0), item(1)])
        .await
        .unwrap();

    let page = c
        .send("GET", "/api/v1/entries?limit=1", Some(&me), None)
        .await;
    assert_eq!(page.status, StatusCode::OK, "{:?}", page.body);
    let mark = page.body["stored_up_to"].as_i64().unwrap();
    let cursor = page.body["next_cursor"].as_str().unwrap();
    let next = c
        .send(
            "GET",
            &format!("/api/v1/entries?limit=1&cursor={cursor}"),
            Some(&me),
            None,
        )
        .await;
    assert!(next.body["stored_up_to"].is_null(), "{:?}", next.body);

    // Stored after the list loaded, with a stored time from before.
    let late = c.store.insert_entries(feed_id, &[item(2)]).await.unwrap();
    sqlx::query("UPDATE entries SET inserted_at = inserted_at - interval '1 hour'")
        .execute(c.store.pool())
        .await
        .unwrap();
    let marked = c
        .send(
            "POST",
            "/api/v1/entries/mark-read",
            Some(&me),
            Some(json!({"scope": "all", "stored_up_to": mark})),
        )
        .await;
    assert_eq!(marked.status, StatusCode::OK, "{:?}", marked.body);
    assert_eq!(marked.body["ids"], json!(shown));
    let unread = walk_titles(&c, &me, "/api/v1/entries?unread=true").await;
    assert_eq!(unread, ["Item 2"]);

    // Older clients' bound, the time the list loaded, still applies.
    let past = (chrono::Utc::now() - chrono::Duration::days(1)).to_rfc3339();
    let none = c
        .send(
            "POST",
            "/api/v1/entries/mark-read",
            Some(&me),
            Some(json!({"scope": "all", "until": past})),
        )
        .await;
    assert_eq!(none.body["count"], 0, "{:?}", none.body);
    let reloaded = c.send("GET", "/api/v1/entries", Some(&me), None).await;
    let mark = reloaded.body["stored_up_to"].as_i64().unwrap();
    let rest = c
        .send(
            "POST",
            "/api/v1/entries/mark-read",
            Some(&me),
            Some(json!({"scope": "feed", "id": feed_id, "stored_up_to": mark})),
        )
        .await;
    assert_eq!(rest.body["ids"], json!(late));
}

/// lu-21i: the Videos grid's list holds only entries with a video or a GIF
/// (Shorts left out when asked), so its pages aren't articles it can't show;
/// the category's unread count still counts every entry.
#[sqlx::test(migrator = "lumen_store::MIGRATOR")]
async fn videos_grid_lists_only_entries_with_a_video(pool: sqlx::PgPool) {
    let c = Client::new(pool);
    let me = c.signup("myself", json!({})).await.cookie.unwrap();
    let sub = c
        .send(
            "POST",
            "/api/v1/subscriptions",
            Some(&me),
            Some(json!({"url": "https://example.com/videos.xml", "view_type": 3})),
        )
        .await;
    assert_eq!(sub.status, StatusCode::CREATED, "{:?}", sub.body);
    let feed_id = sub.body["feed_id"].as_i64().unwrap();
    let item = |n: i64, url: &str| NewEntry {
        guid: format!("g{n}"),
        dedupe_hash: format!("h{n}"),
        title: Some(format!("Item {n}")),
        url: Some(url.into()),
        published_at: Some(chrono::Utc::now() - chrono::Duration::minutes(n)),
        ..Default::default()
    };
    // Mostly articles, as a channel that also posts text would be.
    let mut items: Vec<NewEntry> = (0..8)
        .map(|n| item(n, &format!("https://example.com/post/{n}")))
        .collect();
    items.push(item(8, "https://www.youtube.com/watch?v=abcdefghijk"));
    items.push(item(9, "https://www.youtube.com/shorts/abcdefghijk"));
    c.store.insert_entries(feed_id, &items).await.unwrap();

    let grid = walk_titles(&c, &me, "/api/v1/entries?view=3&with_videos=true").await;
    assert_eq!(grid, ["Item 8", "Item 9"]);
    let no_shorts = walk_titles(
        &c,
        &me,
        "/api/v1/entries?view=3&with_videos=true&no_shorts=true",
    )
    .await;
    assert_eq!(no_shorts, ["Item 8"]);
    // The list layout still shows (and counts) everything.
    assert_eq!(
        walk_titles(&c, &me, "/api/v1/entries?view=3").await.len(),
        10
    );
    let library = c.send("GET", "/api/v1/library", Some(&me), None).await;
    assert_eq!(library.body["subscriptions"][0]["unread_count"], 10);
}

/// Social posts' content comes with a list only when it asks
/// (`inline_html`, the Social layout); other lists stay light.
#[sqlx::test(migrator = "lumen_store::MIGRATOR")]
async fn lists_carry_post_content_only_when_asked(pool: sqlx::PgPool) {
    let c = Client::new(pool);
    let me = c.signup("myself", json!({})).await.cookie.unwrap();
    let sub = c
        .send(
            "POST",
            "/api/v1/subscriptions",
            Some(&me),
            Some(json!({"url": "https://example.com/posts.xml", "view_type": 1})),
        )
        .await;
    assert_eq!(sub.status, StatusCode::CREATED, "{:?}", sub.body);
    let feed_id = sub.body["feed_id"].as_i64().unwrap();
    let post = NewEntry {
        guid: "p".into(),
        dedupe_hash: "p".into(),
        content_html: Some("<p>Hello</p>".into()),
        ..Default::default()
    };
    c.store.insert_entries(feed_id, &[post]).await.unwrap();
    let first = |r: &Reply| r.body["entries"][0]["inline_html"].clone();

    let plain = c.send("GET", "/api/v1/entries", Some(&me), None).await;
    assert_eq!(plain.status, StatusCode::OK);
    assert!(first(&plain).is_null(), "{:?}", plain.body);
    let social = c
        .send(
            "GET",
            "/api/v1/entries?view=1&inline_html=true",
            Some(&me),
            None,
        )
        .await;
    assert_eq!(first(&social), "<p>Hello</p>");
}

#[sqlx::test(migrator = "lumen_store::MIGRATOR")]
async fn entry_search(pool: sqlx::PgPool) {
    let c = Client::new(pool);
    let me = c.signup("myself", json!({})).await.cookie.unwrap();
    let mut feeds = Vec::new();
    for url in ["https://a.example/feed", "https://b.example/feed"] {
        let sub = c
            .send(
                "POST",
                "/api/v1/subscriptions",
                Some(&me),
                Some(json!({ "url": url })),
            )
            .await;
        assert_eq!(sub.status, StatusCode::CREATED, "{:?}", sub.body);
        feeds.push(sub.body["feed_id"].as_i64().unwrap());
    }
    let entry = |n: i64, title: &str, summary: Option<&str>| NewEntry {
        guid: format!("g{n}"),
        dedupe_hash: format!("h{n}"),
        title: Some(title.to_owned()),
        summary: summary.map(str::to_owned),
        published_at: Some(chrono::Utc::now() - chrono::Duration::minutes(n)),
        ..Default::default()
    };
    let a_ids = c
        .store
        .insert_entries(
            feeds[0],
            &[
                entry(1, "Rust 2026 edition", None),
                entry(2, "Gardening", Some("Rust on old tools")),
                entry(3, "今天的天气很好", None),
            ],
        )
        .await
        .unwrap();
    c.store
        .insert_entries(feeds[1], &[entry(4, "Rust in the kernel", None)])
        .await
        .unwrap();
    let read = c
        .send(
            "POST",
            "/api/v1/entries/state",
            Some(&me),
            Some(json!({"ids": [a_ids[0]], "read": true})),
        )
        .await;
    assert_eq!(read.status, StatusCode::OK);

    let titles = |reply: &Reply| -> Vec<String> {
        reply.body["entries"]
            .as_array()
            .unwrap()
            .iter()
            .map(|e| e["title"].as_str().unwrap().to_owned())
            .collect()
    };

    // A search ignores `unread`: the read entry is still a result.
    let found = c
        .send("GET", "/api/v1/entries?q=rust&unread=true", Some(&me), None)
        .await;
    assert_eq!(found.status, StatusCode::OK, "{:?}", found.body);
    assert_eq!(
        titles(&found),
        ["Rust 2026 edition", "Gardening", "Rust in the kernel"]
    );
    // Blank search is no search, so `unread` applies again.
    let blank = c
        .send("GET", "/api/v1/entries?q=%20&unread=true", Some(&me), None)
        .await;
    assert_eq!(blank.body["entries"].as_array().unwrap().len(), 3);

    // It narrows the list it's given and pages with the cursor.
    let in_feed = c
        .send(
            "GET",
            &format!("/api/v1/entries?q=rust&feed_id={}&limit=1", feeds[0]),
            Some(&me),
            None,
        )
        .await;
    assert_eq!(titles(&in_feed), ["Rust 2026 edition"]);
    let cursor = in_feed.body["next_cursor"].as_str().unwrap();
    let next = c
        .send(
            "GET",
            &format!(
                "/api/v1/entries?q=rust&feed_id={}&limit=1&cursor={cursor}",
                feeds[0]
            ),
            Some(&me),
            None,
        )
        .await;
    assert_eq!(titles(&next), ["Gardening"]);
    assert!(next.body["next_cursor"].is_null());

    // Chinese inside a title, by substring.
    let cjk = c
        .send(
            "GET",
            &format!("/api/v1/entries?q={}", enc("天气")),
            Some(&me),
            None,
        )
        .await;
    assert_eq!(titles(&cjk), ["今天的天气很好"]);
    // Search syntax is never an error.
    let odd = c
        .send(
            "GET",
            &format!("/api/v1/entries?q={}", enc("\"rust -(:* & '")),
            Some(&me),
            None,
        )
        .await;
    assert_eq!(odd.status, StatusCode::OK);

    // Another account finds nothing of it.
    let open = c
        .send(
            "PUT",
            "/api/v1/admin/settings",
            Some(&me),
            Some(json!({"registration": "open"})),
        )
        .await;
    assert_eq!(open.status, StatusCode::OK);
    let other = c.signup("other", json!({})).await.cookie.unwrap();
    let theirs = c
        .send("GET", "/api/v1/entries?q=rust", Some(&other), None)
        .await;
    assert_eq!(theirs.status, StatusCode::OK);
    assert!(theirs.body["entries"].as_array().unwrap().is_empty());
}

#[sqlx::test(migrator = "lumen_store::MIGRATOR")]
async fn feed_cap_applies(pool: sqlx::PgPool) {
    let c = Client::new(pool);
    let me = c.signup("myself", json!({})).await.cookie.unwrap();
    c.send(
        "PUT",
        "/api/v1/admin/settings",
        Some(&me),
        Some(json!({"max_feeds_per_user": 1})),
    )
    .await;
    let first = c
        .send(
            "POST",
            "/api/v1/subscriptions",
            Some(&me),
            Some(json!({"url": "https://a.example/feed"})),
        )
        .await;
    assert_eq!(first.status, StatusCode::CREATED);
    let second = c
        .send(
            "POST",
            "/api/v1/subscriptions",
            Some(&me),
            Some(json!({"url": "https://b.example/feed"})),
        )
        .await;
    assert_eq!(second.status, StatusCode::FORBIDDEN);
}

#[sqlx::test(migrator = "lumen_store::MIGRATOR")]
async fn opml_round_trip(pool: sqlx::PgPool) {
    let c = Client::new(pool);
    let me = c.signup("myself", json!({})).await.cookie.unwrap();
    let opml = r#"<?xml version="1.0"?>
<opml version="2.0" xmlns:lumen="https://lumen.app/opml"><head><title>x</title></head><body>
  <outline text="Tech">
    <outline text="Inner"><outline type="rss" text="A" xmlUrl="https://a.example/feed"/></outline>
    <outline type="rss" text="B" xmlUrl="https://b.example/feed"/>
    <outline type="rss" text="V" xmlUrl="https://v.example/feed" lumen:view="3"/>
  </outline>
  <outline type="rss" text="C" xmlUrl="https://c.example/feed"/>
  <outline type="rss" text="Bad" xmlUrl="ftp://bad.example/feed"/>
  <outline type="rss" text="Hub" xmlUrl="rsshub://github/issue/a/b"/>
</body></opml>"#;
    let req = Request::builder()
        .method("POST")
        .uri("/api/v1/opml")
        .header("sec-fetch-site", "same-origin")
        .header(header::COOKIE, &me)
        .header(header::CONTENT_TYPE, "text/x-opml")
        .body(Body::from(opml))
        .unwrap();
    let resp = c.app.clone().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let report: Value =
        serde_json::from_slice(&resp.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(report["added"], 4, "{report}");
    // ftp is refused; rsshub:// needs an RSSHub instance on the server.
    assert_eq!(report["failed"].as_array().unwrap().len(), 2, "{report}");
    assert_eq!(c.store.job_count().await.unwrap(), 4);

    // A folder holds one category: the video gets a Videos "Tech" of its own.
    let library = c.send("GET", "/api/v1/library", Some(&me), None).await;
    let folders = library.body["folders"].as_array().unwrap();
    assert_eq!(folders.len(), 3, "{folders:?}");
    let video_tech = folders
        .iter()
        .find(|f| f["name"] == "Tech" && f["category"] == 3)
        .unwrap();
    let video = library.body["subscriptions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["url"] == "https://v.example/feed")
        .unwrap();
    assert_eq!(video["folder_id"], video_tech["id"]);
    assert_eq!(video["view_type"], 3);

    // Importing again adds nothing.
    let req = Request::builder()
        .method("POST")
        .uri("/api/v1/opml")
        .header("sec-fetch-site", "same-origin")
        .header(header::COOKIE, &me)
        .body(Body::from(opml))
        .unwrap();
    let resp = c.app.clone().oneshot(req).await.unwrap();
    let report: Value =
        serde_json::from_slice(&resp.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(report["added"], 0);
    assert_eq!(report["existing"], 4);
    let library = c.send("GET", "/api/v1/library", Some(&me), None).await;
    assert_eq!(library.body["folders"].as_array().unwrap().len(), 3);

    // Export keeps the nesting.
    let req = Request::builder()
        .uri("/api/v1/opml")
        .header(header::COOKIE, &me)
        .body(Body::empty())
        .unwrap();
    let resp = c.app.clone().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    assert!(
        resp.headers()[header::CONTENT_TYPE]
            .to_str()
            .unwrap()
            .starts_with("text/x-opml")
    );
    let text = String::from_utf8(
        resp.into_body()
            .collect()
            .await
            .unwrap()
            .to_bytes()
            .to_vec(),
    )
    .unwrap();
    let doc = lumen_core::opml::parse(&text).unwrap();
    assert_eq!(doc.feed_count(), 4);
    assert!(text.find("Tech").unwrap() < text.find("Inner").unwrap());
    assert!(text.find("Inner").unwrap() < text.find("a.example").unwrap());
}

#[sqlx::test(migrator = "lumen_store::MIGRATOR")]
async fn rsshub_routes_need_an_instance(pool: sqlx::PgPool) {
    let off = Client::new(pool.clone());
    let me = off.signup("myself", json!({})).await.cookie.unwrap();
    let r = off
        .send(
            "POST",
            "/api/v1/subscriptions",
            Some(&me),
            Some(json!({"url": "rsshub://github/issue/a/b"})),
        )
        .await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(r.body["error"], "rsshub_disabled");

    let on = Client::with_config(
        pool,
        ApiConfig {
            rsshub: Some(RsshubSettings {
                url: "https://rsshub.internal".into(),
                ..Default::default()
            }),
            ..Default::default()
        },
    );
    let meta = on.send("GET", "/api/v1/meta", None, None).await;
    assert_eq!(meta.body["features"], json!(["rsshub"]));
    let r = on
        .send(
            "POST",
            "/api/v1/subscriptions",
            Some(&me),
            Some(json!({"url": "rsshub://github/issue/a/b"})),
        )
        .await;
    assert_eq!(r.status, StatusCode::CREATED, "{:?}", r.body);
    assert_eq!(r.body["url"], "rsshub://github/issue/a/b");
}

#[sqlx::test(migrator = "lumen_store::MIGRATOR")]
async fn discovery_goes_through_the_ssrf_guard(pool: sqlx::PgPool) {
    use wiremock::{Mock, MockServer, ResponseTemplate, matchers::path};

    let c = Client::new(pool);
    let me = c.signup("myself", json!({})).await.cookie.unwrap();
    let server = MockServer::start().await;
    Mock::given(path("/"))
        .respond_with(ResponseTemplate::new(200).insert_header("content-type", "text/html").set_body_string(
            r#"<html><head><link rel="alternate" type="application/rss+xml" title="Posts" href="/feed.xml"></head></html>"#,
        ))
        .mount(&server)
        .await;
    let found = c
        .send(
            "POST",
            "/api/v1/discover",
            Some(&me),
            Some(json!({"input": server.uri()})),
        )
        .await;
    assert_eq!(found.status, StatusCode::OK, "{:?}", found.body);
    assert_eq!(found.body[0]["url"], format!("{}/feed.xml", server.uri()));
    assert_eq!(found.body[0]["title"], "Posts");

    // Loopback by name, private and metadata addresses are refused.
    for target in [
        "http://localhost:9/",
        "http://10.0.0.1/",
        "http://169.254.169.254/latest/meta-data/",
        "http://[::1]/",
    ] {
        let r = c
            .send(
                "POST",
                "/api/v1/discover",
                Some(&me),
                Some(json!({"input": target})),
            )
            .await;
        assert_eq!(
            r.status,
            StatusCode::UNPROCESSABLE_ENTITY,
            "{target}: {:?}",
            r.body
        );
    }
}

/// Every `/api/` answer is safe to open directly (no scripts, no framing, no
/// sniffing), and every error is the JSON error body, also the ones Axum
/// writes before a handler runs.
#[sqlx::test(migrator = "lumen_store::MIGRATOR")]
async fn errors_are_json_and_answers_carry_safe_headers(pool: sqlx::PgPool) {
    let c = Client::new(pool);
    let me = c.signup("myself", json!({})).await.cookie.unwrap();

    let raw = |method: &str, path: &str, auth: bool, ctype: Option<&str>, body: Vec<u8>| {
        let mut req = Request::builder()
            .method(method)
            .uri(path)
            .header("sec-fetch-site", "same-origin");
        if auth {
            req = req.header(header::COOKIE, &me);
        }
        if let Some(t) = ctype {
            req = req.header(header::CONTENT_TYPE, t);
        }
        let req = req.body(Body::from(body)).unwrap();
        let app = c.app.clone();
        async move {
            let resp = app.oneshot(req).await.unwrap();
            let (parts, body) = resp.into_parts();
            let bytes = body.collect().await.unwrap().to_bytes();
            (
                parts,
                serde_json::from_slice::<Value>(&bytes).unwrap_or(Value::Null),
            )
        }
    };

    for (method, path, auth, ctype, body, status, code) in [
        // Not JSON at all, and JSON of the wrong shape.
        (
            "POST",
            "/api/v1/auth/login",
            false,
            Some("application/json"),
            b"{".to_vec(),
            StatusCode::BAD_REQUEST,
            "bad_request",
        ),
        (
            "POST",
            "/api/v1/auth/login",
            false,
            Some("application/json"),
            b"{}".to_vec(),
            StatusCode::UNPROCESSABLE_ENTITY,
            "invalid",
        ),
        (
            "POST",
            "/api/v1/auth/login",
            false,
            Some("text/plain"),
            b"{}".to_vec(),
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            "unsupported_media_type",
        ),
        // A path id that isn't a number; a method the route doesn't take.
        (
            "GET",
            "/api/v1/entries/abc",
            true,
            None,
            vec![],
            StatusCode::BAD_REQUEST,
            "bad_request",
        ),
        (
            "DELETE",
            "/api/v1/library",
            true,
            None,
            vec![],
            StatusCode::METHOD_NOT_ALLOWED,
            "method_not_allowed",
        ),
        // Over the body limit.
        (
            "POST",
            "/api/v1/entries/state",
            true,
            Some("application/json"),
            vec![b' '; lumen_api::BODY_LIMIT + 1],
            StatusCode::PAYLOAD_TOO_LARGE,
            "too_large",
        ),
        // Ours already: unknown routes and signed-out requests.
        (
            "GET",
            "/api/v1/nowhere",
            true,
            None,
            vec![],
            StatusCode::NOT_FOUND,
            "not_found",
        ),
        (
            "GET",
            "/api/v1/library",
            false,
            None,
            vec![],
            StatusCode::UNAUTHORIZED,
            "unauthorized",
        ),
    ] {
        let (parts, json) = raw(method, path, auth, ctype, body).await;
        assert_eq!(parts.status, status, "{method} {path}: {json}");
        assert_eq!(json["error"], code, "{method} {path}: {json}");
        assert!(
            json["message"].as_str().is_some_and(|m| !m.is_empty()),
            "{json}"
        );
        assert_eq!(
            parts.headers[header::CONTENT_SECURITY_POLICY],
            lumen_api::API_CSP,
            "{method} {path}"
        );
        assert_eq!(parts.headers[header::X_CONTENT_TYPE_OPTIONS], "nosniff");
    }
    // 405 still says which methods work.
    let (parts, _) = raw("DELETE", "/api/v1/library", true, None, vec![]).await;
    assert!(parts.headers.contains_key(header::ALLOW));
    // Success answers carry the headers too.
    let (parts, _) = raw("GET", "/api/v1/library", true, None, vec![]).await;
    assert_eq!(parts.status, StatusCode::OK);
    assert_eq!(
        parts.headers[header::CONTENT_SECURITY_POLICY],
        lumen_api::API_CSP
    );
    // A doubled slash doesn't slip past the sign-in check to a route.
    let (parts, json) = raw("GET", "//api/v1/library", false, None, vec![]).await;
    assert_ne!(parts.status, StatusCode::OK, "{json}");
    assert!(json.get("folders").is_none());
}

/// Names people type (their own, a device's) are stored without control
/// characters, which would otherwise reach logs and other people's screens.
#[sqlx::test(migrator = "lumen_store::MIGRATOR")]
async fn typed_names_lose_control_characters(pool: sqlx::PgPool) {
    let c = Client::new(pool);
    let r = c
        .signup("myself", json!({"name": " Ann\u{7}\u{1b}[31m \n"}))
        .await;
    assert_eq!(r.body["user"]["name"], "Ann[31m");
    let me = r.cookie.unwrap();
    let r = c
        .send(
            "PATCH",
            "/api/v1/account",
            Some(&me),
            Some(json!({"name": "Bo\u{0}b\r\n"})),
        )
        .await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(r.body["name"], "Bob");
    let r = c
        .send(
            "POST",
            "/api/v1/auth/login",
            None,
            Some(json!({"username": "myself", "password": "a long password",
                        "device_name": "Lap\u{8}top\u{85}"})),
        )
        .await;
    assert_eq!(r.status, StatusCode::OK);
    let token = r.body["token"].as_str().unwrap().to_owned();
    let sessions = c
        .send("GET", "/api/v1/account/sessions", Some(&token), None)
        .await;
    let names: Vec<&str> = sessions
        .body
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|x| x["name"].as_str())
        .collect();
    assert!(names.contains(&"Laptop"), "{names:?}");
}

/// An OPML import stops adding at the feed cap (reading it once) and still
/// counts feeds already followed as existing, not as failures. The data
/// export's OPML, like `GET /opml`, leaves out page-to-feed feeds.
#[sqlx::test(migrator = "lumen_store::MIGRATOR")]
async fn opml_import_honours_the_cap_and_export_leaves_out_pages(pool: sqlx::PgPool) {
    let c = Client::new(pool);
    let me = c.signup("myself", json!({})).await.cookie.unwrap();
    c.send(
        "PUT",
        "/api/v1/admin/settings",
        Some(&me),
        Some(json!({"max_feeds_per_user": 2})),
    )
    .await;
    let r = c
        .send(
            "POST",
            "/api/v1/subscriptions",
            Some(&me),
            Some(json!({"url": "https://a.example/feed"})),
        )
        .await;
    assert_eq!(r.status, StatusCode::CREATED);
    let opml = r#"<?xml version="1.0"?><opml version="2.0"><head/><body>
  <outline type="rss" text="A" xmlUrl="https://a.example/feed"/>
  <outline type="rss" text="B" xmlUrl="https://b.example/feed"/>
  <outline type="rss" text="C" xmlUrl="https://c.example/feed"/>
</body></opml>"#;
    let r = c
        .send(
            "POST",
            "/api/v1/opml/import",
            Some(&me),
            Some(json!({ "opml": opml })),
        )
        .await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
    assert_eq!(r.body["added"], 1, "{:?}", r.body);
    assert_eq!(r.body["existing"], 1, "{:?}", r.body);
    assert_eq!(r.body["failed"][0]["url"], "https://c.example/feed");
    assert_eq!(r.body["failed"][0]["reason"], "feed_limit (403)");

    // A page-to-feed subscription: in the export's subscriptions, not its OPML.
    c.send(
        "PUT",
        "/api/v1/admin/settings",
        Some(&me),
        Some(json!({"max_feeds_per_user": 0})),
    )
    .await;
    let user = c.store.user_by_username("myself").await.unwrap().unwrap().0;
    let feed = c
        .store
        .upsert_scrape_feed(
            "scrape://page",
            "https://p.example/",
            &json!({"item": "li"}),
            "p.example",
        )
        .await
        .unwrap();
    c.store
        .subscribe(user.id, feed.id, &lumen_store::NewSubscription::default())
        .await
        .unwrap();
    let r = c
        .send("GET", "/api/v1/account/export", Some(&me), None)
        .await;
    assert_eq!(r.status, StatusCode::OK);
    let opml = r.body["subscriptions_opml"].as_str().unwrap();
    assert!(opml.contains("https://b.example/feed"), "{opml}");
    assert!(!opml.contains("scrape://"), "{opml}");
    assert!(
        r.body["subscriptions"]
            .as_array()
            .unwrap()
            .iter()
            .any(|x| x["url"] == "scrape://page")
    );
}

/// An OPML import makes a folder only for a feed it adds, and stores no feed
/// it then refuses: at the cap, a big file leaves no empty folders and no
/// unfollowed feeds behind.
#[sqlx::test(migrator = "lumen_store::MIGRATOR")]
async fn opml_import_makes_nothing_for_feeds_it_refuses(pool: sqlx::PgPool) {
    let c = Client::new(pool);
    let me = c.signup("myself", json!({})).await.cookie.unwrap();
    c.send(
        "PUT",
        "/api/v1/admin/settings",
        Some(&me),
        Some(json!({"max_feeds_per_user": 1})),
    )
    .await;
    let r = c
        .send(
            "POST",
            "/api/v1/subscriptions",
            Some(&me),
            Some(json!({"url": "https://a.example/feed"})),
        )
        .await;
    assert_eq!(r.status, StatusCode::CREATED);
    let opml = r#"<?xml version="1.0"?><opml version="2.0"><head/><body>
  <outline text="Followed"><outline type="rss" text="A" xmlUrl="https://a.example/feed"/></outline>
  <outline text="Over the cap">
    <outline text="Inner"><outline type="rss" text="B" xmlUrl="https://b.example/feed"/></outline>
    <outline type="rss" text="C" xmlUrl="https://c.example/feed"/>
  </outline>
  <outline text="Unusable"><outline type="rss" text="Bad" xmlUrl="ftp://bad.example/feed"/></outline>
</body></opml>"#;
    let import = || async {
        c.send(
            "POST",
            "/api/v1/opml/import",
            Some(&me),
            Some(json!({ "opml": opml })),
        )
        .await
    };
    let r = import().await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
    assert_eq!(r.body["added"], 0, "{:?}", r.body);
    assert_eq!(r.body["existing"], 1, "{:?}", r.body);
    assert_eq!(
        r.body["failed"].as_array().unwrap().len(),
        3,
        "{:?}",
        r.body
    );
    let library = c.send("GET", "/api/v1/library", Some(&me), None).await;
    assert!(
        library.body["folders"].as_array().unwrap().is_empty(),
        "{:?}",
        library.body["folders"]
    );
    for url in ["https://b.example/feed", "https://c.example/feed"] {
        assert!(c.store.feed_by_url(url).await.unwrap().is_none(), "{url}");
    }

    // Under the cap, the folders a feed is added to are made, no others:
    // B, first in the file, is added; C is over the cap.
    c.send(
        "PUT",
        "/api/v1/admin/settings",
        Some(&me),
        Some(json!({"max_feeds_per_user": 2})),
    )
    .await;
    let r = import().await;
    assert_eq!(r.body["added"], 1, "{:?}", r.body);
    let library = c.send("GET", "/api/v1/library", Some(&me), None).await;
    let mut names: Vec<&str> = library.body["folders"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["name"].as_str().unwrap())
        .collect();
    names.sort_unstable();
    assert_eq!(
        names,
        ["Inner", "Over the cap"],
        "{:?}",
        library.body["folders"]
    );
    assert!(
        c.store
            .feed_by_url("https://c.example/feed")
            .await
            .unwrap()
            .is_none()
    );
}
