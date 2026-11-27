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
        let store = Store::from_pool(pool);
        let state = AppState::new(
            store.clone(),
            ApiConfig::default(),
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

    async fn signup(&self, email: &str, extra: Value) -> Reply {
        let mut body = json!({ "email": email, "password": "a long password" });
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
    let admin = c.signup("admin@example.com", json!({})).await;
    assert_eq!(admin.status, StatusCode::OK, "{:?}", admin.body);
    assert_eq!(admin.body["user"]["is_admin"], true);
    let set_cookie = admin.set_cookie.unwrap();
    assert!(set_cookie.contains("HttpOnly"));
    assert!(set_cookie.contains("SameSite=Strict"));
    let admin_cookie = admin.cookie.unwrap();

    // Default registration is invite-only.
    let meta = c.send("GET", "/api/v1/meta", None, None).await;
    assert_eq!(meta.body["registration"], "invite_only");
    let denied = c.signup("b@example.com", json!({})).await;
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

    let bad = c
        .signup("b@example.com", json!({"invite_code": "nope"}))
        .await;
    assert_eq!(bad.status, StatusCode::FORBIDDEN);
    assert_eq!(bad.body["error"], "invalid_invite");
    let b = c
        .signup("b@example.com", json!({"invite_code": code}))
        .await;
    assert_eq!(b.status, StatusCode::OK);
    assert_eq!(b.body["user"]["is_admin"], false);
    let reused = c
        .signup("c@example.com", json!({"invite_code": code}))
        .await;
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
    let denied = c.signup("d@example.com", json!({})).await;
    assert_eq!(denied.status, StatusCode::FORBIDDEN);
}

#[sqlx::test(migrator = "lumen_store::MIGRATOR")]
async fn sign_in_devices_and_sessions(pool: sqlx::PgPool) {
    let c = Client::new(pool);
    c.signup("me@example.com", json!({})).await;

    let wrong = c
        .send(
            "POST",
            "/api/v1/auth/login",
            None,
            Some(json!({"email": "me@example.com", "password": "wrong password"})),
        )
        .await;
    assert_eq!(wrong.status, StatusCode::UNAUTHORIZED);
    let unknown = c
        .send(
            "POST",
            "/api/v1/auth/login",
            None,
            Some(json!({"email": "nobody@example.com", "password": "a long password"})),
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
            Some(json!({"email": "ME@example.com", "password": "a long password", "device_name": "Laptop"})),
        )
        .await;
    assert_eq!(device.status, StatusCode::OK);
    assert!(device.set_cookie.is_none());
    let token = device.body["token"].as_str().unwrap().to_owned();
    let me = c
        .send("GET", "/api/v1/auth/session", Some(&token), None)
        .await;
    assert_eq!(me.status, StatusCode::OK);
    assert_eq!(me.body["user"]["email"], "me@example.com");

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
    let cookie = c.signup("me@example.com", json!({})).await.cookie.unwrap();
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
            Some(json!({"email": "me@example.com", "password": "a long password"})),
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

#[sqlx::test(migrator = "lumen_store::MIGRATOR")]
async fn library_and_entries(pool: sqlx::PgPool) {
    let c = Client::new(pool);
    let me = c.signup("me@example.com", json!({})).await.cookie.unwrap();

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
    let other = c
        .signup("other@example.com", json!({}))
        .await
        .cookie
        .unwrap();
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

#[sqlx::test(migrator = "lumen_store::MIGRATOR")]
async fn feed_cap_applies(pool: sqlx::PgPool) {
    let c = Client::new(pool);
    let me = c.signup("me@example.com", json!({})).await.cookie.unwrap();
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
