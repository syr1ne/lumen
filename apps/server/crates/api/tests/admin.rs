//! Accounts (username, deletion, API tokens, export) and administration (users,
//! fetch settings, image cache) against a real Postgres database
//! (`DATABASE_URL`; each test gets its own database).

use std::sync::Arc;

use axum::{
    Router,
    body::Body,
    http::{Request, StatusCode, header},
};
use http_body_util::BodyExt;
use lumen_api::{ApiConfig, AppState, events::Events, router};
use lumen_core::{FetchSettings, Fetcher, Guard, PrivateNetworks, RsshubSettings};
use lumen_store::{EntryStatePatch, NewEntry, NewSubscription, Store};
use serde_json::{Value, json};
use tokio::sync::Notify;
use tower::ServiceExt;

const PASSWORD: &str = "a long password";

struct Client {
    app: Router,
    state: AppState,
    store: Store,
}

struct Reply {
    status: StatusCode,
    body: Value,
    cookie: Option<String>,
    headers: axum::http::HeaderMap,
}

impl Client {
    fn new(pool: sqlx::PgPool) -> Self {
        Self::with_config(pool, ApiConfig::default())
    }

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
            app: router(state.clone()),
            state,
            store,
        }
    }

    /// `auth` is a cookie (`lumen_session=…`) or a bearer token (`lmn_…`).
    async fn send(
        &self,
        method: &str,
        path: &str,
        auth: Option<&str>,
        body: Option<Value>,
    ) -> Reply {
        let mut req = Request::builder()
            .method(method)
            .uri(path)
            .header("sec-fetch-site", "same-origin");
        match auth {
            Some(t) if t.starts_with("lmn_") => {
                req = req.header(header::AUTHORIZATION, format!("Bearer {t}"));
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
        let headers = resp.headers().clone();
        let cookie = headers
            .get(header::SET_COOKIE)
            .map(|v| v.to_str().unwrap().split(';').next().unwrap().to_owned());
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        Reply {
            status,
            body: serde_json::from_slice(&bytes).unwrap_or(Value::Null),
            cookie,
            headers,
        }
    }

    async fn login(&self, username: &str, password: &str) -> Reply {
        self.send(
            "POST",
            "/api/v1/auth/login",
            None,
            Some(json!({ "username": username, "password": password })),
        )
        .await
    }

    /// The first account (the admin); registration is then opened so
    /// [`Client::user`] can sign more up.
    async fn admin(&self) -> (String, i64) {
        let r = self
            .send(
                "POST",
                "/api/v1/auth/signup",
                None,
                Some(json!({ "username": "admin", "password": PASSWORD })),
            )
            .await;
        assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
        let cookie = r.cookie.unwrap();
        let open = self
            .send(
                "PUT",
                "/api/v1/admin/settings",
                Some(&cookie),
                Some(json!({ "registration": "open", "max_feeds_per_user": 100 })),
            )
            .await;
        assert_eq!(open.status, StatusCode::OK);
        (cookie, r.body["user"]["id"].as_i64().unwrap())
    }

    async fn user(&self, username: &str) -> (String, i64) {
        let r = self
            .send(
                "POST",
                "/api/v1/auth/signup",
                None,
                Some(json!({ "username": username, "password": PASSWORD })),
            )
            .await;
        assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
        (r.cookie.unwrap(), r.body["user"]["id"].as_i64().unwrap())
    }
}

#[sqlx::test(migrator = "lumen_store::MIGRATOR")]
async fn admin_routes_need_an_admin(pool: sqlx::PgPool) {
    let c = Client::new(pool);
    let (admin, _) = c.admin().await;
    let (alice, alice_id) = c.user("alice").await;
    for (method, path, body) in [
        ("GET", "/api/v1/admin/users".to_owned(), None),
        ("GET", "/api/v1/admin/settings/fetch".to_owned(), None),
        (
            "PUT",
            "/api/v1/admin/settings/fetch".to_owned(),
            Some(json!({})),
        ),
        ("POST", "/api/v1/admin/image-cache/clear".to_owned(), None),
        (
            "PATCH",
            format!("/api/v1/admin/users/{alice_id}"),
            Some(json!({ "is_admin": true })),
        ),
        (
            "POST",
            format!("/api/v1/admin/users/{alice_id}/reset-password"),
            None,
        ),
        ("DELETE", format!("/api/v1/admin/users/{alice_id}"), None),
    ] {
        let r = c.send(method, &path, Some(&alice), body.clone()).await;
        assert_eq!(r.status, StatusCode::FORBIDDEN, "{method} {path}");
        let r = c.send(method, &path, None, body).await;
        assert_eq!(r.status, StatusCode::UNAUTHORIZED, "{method} {path}");
    }
    // Still not an admin, and the admin's view works.
    let r = c
        .send("GET", "/api/v1/admin/users", Some(&admin), None)
        .await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(r.body["users"][1]["is_admin"], false);
}

#[sqlx::test(migrator = "lumen_store::MIGRATOR")]
async fn admin_manages_users(pool: sqlx::PgPool) {
    let c = Client::new(pool);
    let (admin, admin_id) = c.admin().await;
    let (alice, alice_id) = c.user("alice").await;
    let (_bob, bob_id) = c.user("bob").await;

    // List, search and counts.
    let r = c
        .send("GET", "/api/v1/admin/users", Some(&admin), None)
        .await;
    assert_eq!(r.body["users"].as_array().unwrap().len(), 3);
    assert_eq!(r.body["counts"]["total"], 3);
    assert_eq!(r.body["counts"]["admins"], 1);
    assert_eq!(r.body["users"][1]["sessions"], 1);
    assert_eq!(r.body["users"][1]["subscriptions"], 0);
    let r = c
        .send("GET", "/api/v1/admin/users?q=ALICE", Some(&admin), None)
        .await;
    let users = r.body["users"].as_array().unwrap();
    assert_eq!(users.len(), 1);
    assert_eq!(users[0]["id"], alice_id);
    assert_eq!(r.body["counts"]["total"], 3, "counts cover everyone");

    // The last admin can't be demoted or disabled, or disable themselves.
    let me = format!("/api/v1/admin/users/{admin_id}");
    let r = c
        .send(
            "PATCH",
            &me,
            Some(&admin),
            Some(json!({ "is_admin": false })),
        )
        .await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    let r = c
        .send(
            "PATCH",
            &me,
            Some(&admin),
            Some(json!({ "disabled": true })),
        )
        .await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    let r = c.send("DELETE", &me, Some(&admin), None).await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);

    // Make alice admin; she can then use the admin pages.
    let path = format!("/api/v1/admin/users/{alice_id}");
    let r = c
        .send(
            "PATCH",
            &path,
            Some(&admin),
            Some(json!({ "is_admin": true })),
        )
        .await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(r.body["is_admin"], true);
    let r = c
        .send("GET", "/api/v1/admin/users", Some(&alice), None)
        .await;
    assert_eq!(r.status, StatusCode::OK);
    let r = c
        .send(
            "PATCH",
            &path,
            Some(&admin),
            Some(json!({ "is_admin": false })),
        )
        .await;
    assert_eq!(r.body["is_admin"], false);

    // Disabling signs alice out and stops sign-in; enabling lets her back.
    let r = c
        .send(
            "PATCH",
            &path,
            Some(&admin),
            Some(json!({ "disabled": true })),
        )
        .await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(r.body["disabled"], true);
    let r = c
        .send("GET", "/api/v1/auth/session", Some(&alice), None)
        .await;
    assert_eq!(r.status, StatusCode::UNAUTHORIZED);
    assert_eq!(
        c.login("alice", PASSWORD).await.status,
        StatusCode::UNAUTHORIZED
    );
    c.send(
        "PATCH",
        &path,
        Some(&admin),
        Some(json!({ "disabled": false })),
    )
    .await;
    let back = c.login("alice", PASSWORD).await;
    assert_eq!(back.status, StatusCode::OK);
    let alice = back.cookie.unwrap();

    // Reset: a new random password, shown once; old sessions end.
    let r = c
        .send(
            "POST",
            &format!("{path}/reset-password"),
            Some(&admin),
            None,
        )
        .await;
    assert_eq!(r.status, StatusCode::OK);
    let new = r.body["password"].as_str().unwrap().to_owned();
    assert!(new.len() >= 16);
    assert_eq!(
        c.send("GET", "/api/v1/auth/session", Some(&alice), None)
            .await
            .status,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        c.login("alice", PASSWORD).await.status,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(c.login("alice", &new).await.status, StatusCode::OK);
    // Admin's own session survives the admin's own changes.
    assert_eq!(
        c.send("GET", "/api/v1/auth/session", Some(&admin), None)
            .await
            .status,
        StatusCode::OK
    );

    // Deleting bob removes his data with him.
    let feed = c
        .store
        .upsert_feed("https://example.com/feed")
        .await
        .unwrap();
    c.store
        .subscribe(bob_id, feed.id, &NewSubscription::default())
        .await
        .unwrap();
    let r = c
        .send(
            "DELETE",
            &format!("/api/v1/admin/users/{bob_id}"),
            Some(&admin),
            None,
        )
        .await;
    assert_eq!(r.status, StatusCode::NO_CONTENT);
    assert!(c.store.subscriptions(bob_id).await.unwrap().is_empty());
    let r = c
        .send(
            "DELETE",
            &format!("/api/v1/admin/users/{bob_id}"),
            Some(&admin),
            None,
        )
        .await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
}

/// One `PATCH /admin/users/{id}` is one change: when a part of it is
/// refused, nothing of it stays. Before, disabling (which also signs the
/// account out) was saved on its own, and a demotion refused after it left
/// the account disabled but still an admin.
#[sqlx::test(migrator = "lumen_store::MIGRATOR")]
async fn a_user_patch_is_all_or_nothing(pool: sqlx::PgPool) {
    let c = Client::new(pool);
    let (admin, _) = c.admin().await;
    let (deputy, deputy_id) = c.user("deputy").await;
    let path = format!("/api/v1/admin/users/{deputy_id}");
    let r = c
        .send(
            "PATCH",
            &path,
            Some(&admin),
            Some(json!({"is_admin": true})),
        )
        .await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);

    // Make the demotion fail in the database (as a concurrent change or a
    // lost connection would), whatever else the request changes.
    sqlx::raw_sql(
        "CREATE FUNCTION refuse_demotion() RETURNS trigger LANGUAGE plpgsql AS $$
         BEGIN
             IF OLD.is_admin AND NOT NEW.is_admin THEN
                 RAISE EXCEPTION 'demotion refused';
             END IF;
             RETURN NEW;
         END $$;
         CREATE TRIGGER refuse_demotion BEFORE UPDATE ON users
             FOR EACH ROW EXECUTE FUNCTION refuse_demotion();",
    )
    .execute(c.store.pool())
    .await
    .unwrap();
    let r = c
        .send(
            "PATCH",
            &path,
            Some(&admin),
            Some(json!({"disabled": true, "is_admin": false})),
        )
        .await;
    assert!(r.status.is_server_error(), "{:?}", r.body);
    // Exactly as before: enabled, an admin, still signed in.
    let user = c.store.user(deputy_id).await.unwrap();
    assert!(!user.disabled && user.is_admin, "{user:?}");
    let r = c
        .send("GET", "/api/v1/auth/session", Some(&deputy), None)
        .await;
    assert_eq!(r.status, StatusCode::OK);

    // Without the failure, both changes are made together.
    sqlx::raw_sql("DROP TRIGGER refuse_demotion ON users")
        .execute(c.store.pool())
        .await
        .unwrap();
    let r = c
        .send(
            "PATCH",
            &path,
            Some(&admin),
            Some(json!({"disabled": true, "is_admin": false})),
        )
        .await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
    assert_eq!(
        (r.body["disabled"].clone(), r.body["is_admin"].clone()),
        (json!(true), json!(false))
    );
    let r = c
        .send("GET", "/api/v1/auth/session", Some(&deputy), None)
        .await;
    assert_eq!(r.status, StatusCode::UNAUTHORIZED);
}

#[sqlx::test(migrator = "lumen_store::MIGRATOR")]
async fn change_username(pool: sqlx::PgPool) {
    let c = Client::new(pool);
    let (_admin, _) = c.admin().await;
    let (alice, _) = c.user("alice").await;
    let change =
        |username: &str, password: &str| json!({ "username": username, "password": password });
    let r = c
        .send(
            "POST",
            "/api/v1/account/username",
            Some(&alice),
            Some(change("newname", "wrong password")),
        )
        .await;
    assert_eq!(r.status, StatusCode::UNAUTHORIZED);
    let r = c
        .send(
            "POST",
            "/api/v1/account/username",
            Some(&alice),
            Some(change("ADMIN", PASSWORD)),
        )
        .await;
    assert_eq!(r.status, StatusCode::CONFLICT);
    assert_eq!(r.body["error"], "username_taken");
    let r = c
        .send(
            "POST",
            "/api/v1/account/username",
            Some(&alice),
            Some(change("not a username", PASSWORD)),
        )
        .await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    let r = c
        .send(
            "POST",
            "/api/v1/account/username",
            Some(&alice),
            Some(change(" newname ", PASSWORD)),
        )
        .await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
    assert_eq!(r.body["username"], "newname");
    assert_eq!(c.login("NewName", PASSWORD).await.status, StatusCode::OK);
    assert_eq!(
        c.login("alice", PASSWORD).await.status,
        StatusCode::UNAUTHORIZED
    );
    // The session that made the change still works.
    assert_eq!(
        c.send("GET", "/api/v1/auth/session", Some(&alice), None)
            .await
            .status,
        StatusCode::OK
    );
}

#[sqlx::test(migrator = "lumen_store::MIGRATOR")]
async fn delete_own_account(pool: sqlx::PgPool) {
    let c = Client::new(pool);
    let (admin, admin_id) = c.admin().await;
    let (alice, alice_id) = c.user("alice").await;
    let delete = |password: &str| json!({ "password": password });

    // The only admin can't leave.
    let r = c
        .send(
            "POST",
            "/api/v1/account/delete",
            Some(&admin),
            Some(delete(PASSWORD)),
        )
        .await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);

    let r = c
        .send(
            "POST",
            "/api/v1/account/delete",
            Some(&alice),
            Some(delete("nope nope nope")),
        )
        .await;
    assert_eq!(r.status, StatusCode::UNAUTHORIZED);
    let feed = c
        .store
        .upsert_feed("https://example.com/feed")
        .await
        .unwrap();
    c.store
        .subscribe(alice_id, feed.id, &NewSubscription::default())
        .await
        .unwrap();
    let r = c
        .send(
            "POST",
            "/api/v1/account/delete",
            Some(&alice),
            Some(delete(PASSWORD)),
        )
        .await;
    assert_eq!(r.status, StatusCode::NO_CONTENT);
    assert!(
        r.headers
            .get(header::SET_COOKIE)
            .unwrap()
            .to_str()
            .unwrap()
            .contains("Max-Age=0")
    );
    assert_eq!(
        c.send("GET", "/api/v1/auth/session", Some(&alice), None)
            .await
            .status,
        StatusCode::UNAUTHORIZED
    );
    assert!(c.store.subscriptions(alice_id).await.unwrap().is_empty());
    assert_eq!(
        c.login("alice", PASSWORD).await.status,
        StatusCode::UNAUTHORIZED
    );

    // With a second admin, the first may go.
    let (_, bob_id) = c.user("bob").await;
    c.send(
        "PATCH",
        &format!("/api/v1/admin/users/{bob_id}"),
        Some(&admin),
        Some(json!({ "is_admin": true })),
    )
    .await;
    let r = c
        .send(
            "POST",
            "/api/v1/account/delete",
            Some(&admin),
            Some(delete(PASSWORD)),
        )
        .await;
    assert_eq!(r.status, StatusCode::NO_CONTENT);
    assert!(c.store.user(admin_id).await.is_err());
}

#[sqlx::test(migrator = "lumen_store::MIGRATOR")]
async fn api_tokens(pool: sqlx::PgPool) {
    let c = Client::new(pool);
    let (admin, _) = c.admin().await;
    let (alice, _) = c.user("alice").await;
    let new = |name: &str, password: &str| json!({ "name": name, "password": password });
    let r = c
        .send(
            "POST",
            "/api/v1/account/tokens",
            Some(&alice),
            Some(new("cli", "wrong one!")),
        )
        .await;
    assert_eq!(r.status, StatusCode::UNAUTHORIZED);
    let r = c
        .send(
            "POST",
            "/api/v1/account/tokens",
            Some(&alice),
            Some(new("  ", PASSWORD)),
        )
        .await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    let r = c
        .send(
            "POST",
            "/api/v1/account/tokens",
            Some(&alice),
            Some(new("Backup script", PASSWORD)),
        )
        .await;
    assert_eq!(r.status, StatusCode::CREATED, "{:?}", r.body);
    let token = r.body["token"].as_str().unwrap().to_owned();
    let id = r.body["session"]["id"].as_i64().unwrap();
    assert!(token.starts_with("lmn_"));
    assert_eq!(r.body["session"]["kind"], "token");
    assert_eq!(r.body["session"]["name"], "Backup script");

    // The token works as a bearer token, is listed, and is the user's own.
    let me = c
        .send("GET", "/api/v1/auth/session", Some(&token), None)
        .await;
    assert_eq!(me.status, StatusCode::OK);
    assert_eq!(me.body["user"]["username"], "alice");
    let list = c
        .send("GET", "/api/v1/account/sessions", Some(&alice), None)
        .await;
    let tokens: Vec<&Value> = list
        .body
        .as_array()
        .unwrap()
        .iter()
        .filter(|s| s["kind"] == "token")
        .collect();
    assert_eq!(tokens.len(), 1);
    assert_eq!(tokens[0]["current"], false);
    assert!(
        !list.body.to_string().contains(&token),
        "never listed again"
    );
    // Nobody else can revoke it.
    let r = c
        .send(
            "DELETE",
            &format!("/api/v1/account/sessions/{id}"),
            Some(&admin),
            None,
        )
        .await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    let r = c
        .send(
            "DELETE",
            &format!("/api/v1/account/sessions/{id}"),
            Some(&alice),
            None,
        )
        .await;
    assert_eq!(r.status, StatusCode::NO_CONTENT);
    assert_eq!(
        c.send("GET", "/api/v1/auth/session", Some(&token), None)
            .await
            .status,
        StatusCode::UNAUTHORIZED
    );
}

#[sqlx::test(migrator = "lumen_store::MIGRATOR")]
async fn export_is_scoped_and_limited(pool: sqlx::PgPool) {
    let c = Client::new(pool);
    let (admin, admin_id) = c.admin().await;
    let (alice, alice_id) = c.user("alice").await;
    let feed = c
        .store
        .upsert_feed("https://example.com/feed")
        .await
        .unwrap();
    let other = c
        .store
        .upsert_feed("https://example.com/admin-only")
        .await
        .unwrap();
    c.store
        .subscribe(alice_id, feed.id, &NewSubscription::default())
        .await
        .unwrap();
    c.store
        .subscribe(admin_id, other.id, &NewSubscription::default())
        .await
        .unwrap();
    let ids = c
        .store
        .insert_entries(
            feed.id,
            &[NewEntry {
                guid: "a".into(),
                dedupe_hash: "a".into(),
                title: Some("Kept for later".into()),
                ..Default::default()
            }],
        )
        .await
        .unwrap();
    c.store
        .set_entry_state(
            alice_id,
            &ids,
            EntryStatePatch {
                starred: Some(true),
                ..Default::default()
            },
            true,
        )
        .await
        .unwrap();
    c.send(
        "PUT",
        "/api/v1/account/preferences",
        Some(&alice),
        Some(json!({ "prefs": { "lumen.theme": "dark" } })),
    )
    .await;

    let r = c
        .send("GET", "/api/v1/account/export", Some(&alice), None)
        .await;
    assert_eq!(r.status, StatusCode::OK);
    let disposition = r
        .headers
        .get(header::CONTENT_DISPOSITION)
        .unwrap()
        .to_str()
        .unwrap();
    assert!(disposition.starts_with("attachment; filename=\"lumen-export-"));
    // Streamed as it is written.
    assert_eq!(
        r.headers.get(header::CONTENT_TYPE).unwrap(),
        "application/json"
    );
    let b = &r.body;
    assert_eq!(b["format"], "lumen-export");
    assert_eq!(b["version"], 3);
    assert_eq!(b["account"]["username"], "alice");
    assert_eq!(b["subscriptions"].as_array().unwrap().len(), 1);
    assert!(
        b["subscriptions_opml"]
            .as_str()
            .unwrap()
            .contains("https://example.com/feed")
    );
    assert!(!b.to_string().contains("admin-only"), "only alice's data");
    assert_eq!(b["saved_entries"][0]["title"], "Kept for later");
    assert!(b["rules"].is_array());
    let mut fields: Vec<&str> = b.as_object().unwrap().keys().map(String::as_str).collect();
    fields.sort_unstable();
    assert_eq!(
        fields,
        [
            "account",
            "exported_at",
            "folders",
            "format",
            "highlights",
            "preferences",
            "rules",
            "saved_entries",
            "subscriptions",
            "subscriptions_opml",
            "version"
        ]
    );
    assert!(b["preferences"]["prefs"].is_object());
    assert!(b["highlights"].is_array());
    assert!(b.get("password_hash").is_none());

    for _ in 1..5 {
        assert_eq!(
            c.send("GET", "/api/v1/account/export", Some(&alice), None)
                .await
                .status,
            StatusCode::OK
        );
    }
    let r = c
        .send("GET", "/api/v1/account/export", Some(&alice), None)
        .await;
    assert_eq!(r.status, StatusCode::TOO_MANY_REQUESTS);
    // Per account: the admin still can.
    assert_eq!(
        c.send("GET", "/api/v1/account/export", Some(&admin), None)
            .await
            .status,
        StatusCode::OK
    );
}

#[sqlx::test(migrator = "lumen_store::MIGRATOR")]
async fn fetch_settings_validate_and_apply_live(pool: sqlx::PgPool) {
    let env_hub = RsshubSettings {
        url: "https://env-hub.test".into(),
        key: Some("env-secret".into()),
        fallbacks: vec![],
    };
    let c = Client::with_config(
        pool,
        ApiConfig {
            rsshub: Some(env_hub),
            ..ApiConfig::default()
        },
    );
    let (admin, _) = c.admin().await;
    let get = || c.send("GET", "/api/v1/admin/settings/fetch", Some(&admin), None);
    let put = |body: Value| {
        c.send(
            "PUT",
            "/api/v1/admin/settings/fetch",
            Some(&admin),
            Some(body),
        )
    };

    let r = get().await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(r.body["rsshub"]["url"], "https://env-hub.test");
    assert_eq!(r.body["rsshub"]["has_key"], true);
    assert!(
        !r.body.to_string().contains("env-secret"),
        "keys never go out"
    );
    assert_eq!(r.body["refresh"]["min_secs"], 600);
    assert_eq!(r.body["customized"], json!([]));

    // Invalid input is refused and changes nothing.
    for bad in [
        json!({ "refresh": { "min_secs": 30, "default_secs": 600, "max_secs": 900 } }),
        json!({ "refresh": { "min_secs": 900, "default_secs": 600, "max_secs": 1200 } }),
        json!({ "outbound": { "user_agent": "a\nb", "timeout_secs": 30 } }),
        json!({ "outbound": { "user_agent": null, "timeout_secs": 1 } }),
        json!({ "rsshub": { "url": "https://u:p@hub.test" } }),
        json!({ "rsshub": { "url": "https://hub.test/?key=x" } }),
        json!({ "rsshub": { "url": "", "fallbacks": [{ "url": "https://b.test" }] } }),
        json!({ "retention": { "days": 100000 } }),
        json!({ "image_cache": { "max_mb": 2000000 } }),
    ] {
        let r = put(bad.clone()).await;
        assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{bad}");
    }
    assert_eq!(get().await.body["customized"], json!([]));

    // Save: applies at once.
    let r = put(json!({
        "refresh": { "min_secs": 300, "default_secs": 900, "max_secs": 7200 },
        "outbound": { "user_agent": "Test Reader/1", "timeout_secs": 20 },
        "rsshub": {
            "url": "http://hub.internal:1200/",
            "key": "new-secret",
            "fallbacks": [{ "url": "https://backup.test" }]
        },
        "retention": { "days": 60 }
    }))
    .await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
    assert_eq!(r.body["rsshub"]["url"], "http://hub.internal:1200");
    assert_eq!(
        r.body["rsshub"]["fallbacks"][0]["url"],
        "https://backup.test"
    );
    assert_eq!(r.body["defaults"]["rsshub"]["url"], "https://env-hub.test");
    assert!(!r.body.to_string().contains("new-secret"));
    let live = c.state.live.get();
    assert_eq!(live.refresh.min_secs, 300);
    assert_eq!(live.retention.days, 60);
    assert_eq!(live.outbound.user_agent.as_deref(), Some("Test Reader/1"));
    let hub = live.rsshub.clone().unwrap();
    assert_eq!(hub.key.as_deref(), Some("new-secret"));
    // The SSRF guard now lets the new instances' hosts reach the private
    // network, and no longer the old one.
    let private = "10.1.2.3".parse().unwrap();
    assert!(c.state.guard.allows("hub.internal", private));
    assert!(c.state.guard.allows("backup.test", private));
    assert!(!c.state.guard.allows("env-hub.test", private));
    assert!(!c.state.guard.allows("elsewhere.test", private));

    // Saving again without a key keeps it for the same address.
    let r = put(json!({ "rsshub": { "url": "http://hub.internal:1200", "fallbacks": [] } })).await;
    assert_eq!(r.body["rsshub"]["has_key"], true);
    assert_eq!(
        c.state.live.get().rsshub.as_ref().unwrap().key.as_deref(),
        Some("new-secret")
    );

    // Turning RSSHub off stops rsshub:// feeds at once.
    put(json!({ "rsshub": { "url": null } })).await;
    let meta = c.send("GET", "/api/v1/meta", None, None).await;
    assert!(
        !meta.body["features"]
            .as_array()
            .unwrap()
            .contains(&json!("rsshub"))
    );
    let r = c
        .send(
            "POST",
            "/api/v1/subscriptions",
            Some(&admin),
            Some(json!({ "url": "rsshub://github/issue/a/b" })),
        )
        .await;
    assert_eq!(r.body["error"], "rsshub_disabled", "{:?}", r.body);
    assert!(!c.state.guard.allows("hub.internal", private));

    // Reset goes back to the environment.
    let r = put(json!({ "reset": ["rsshub", "refresh"] })).await;
    assert_eq!(r.body["rsshub"]["url"], "https://env-hub.test");
    assert_eq!(r.body["refresh"]["min_secs"], 600);
    assert_eq!(r.body["customized"], json!(["outbound", "retention"]));
    let meta = c.send("GET", "/api/v1/meta", None, None).await;
    assert!(
        meta.body["features"]
            .as_array()
            .unwrap()
            .contains(&json!("rsshub"))
    );
    assert_eq!(
        c.state.live.get().rsshub.as_ref().unwrap().key.as_deref(),
        Some("env-secret")
    );

    // Another process's view: load_settings picks up what was saved.
    let other = Client::with_config(
        c.store.pool().clone(),
        ApiConfig {
            rsshub: None,
            ..ApiConfig::default()
        },
    );
    assert_eq!(other.state.live.get().retention.days, 0);
    other.state.load_settings().await.unwrap();
    assert_eq!(other.state.live.get().retention.days, 60);
}

#[sqlx::test(migrator = "lumen_store::MIGRATOR")]
async fn image_cache_serves_repeat_requests(pool: sqlx::PgPool) {
    use wiremock::{Mock, MockServer, ResponseTemplate, matchers::method};
    let dir = std::env::temp_dir().join(format!("lumen-api-image-cache-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let c = Client::with_config(
        pool,
        ApiConfig {
            image_cache_dir: Some(dir.clone()),
            ..ApiConfig::default()
        },
    );
    let (admin, _) = c.admin().await;
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(200).set_body_raw(b"\x89PNGfake".to_vec(), "image/png"))
        .expect(2)
        .mount(&server)
        .await;
    let url = format!("/api/v1/proxy/image?url={}/a.png", server.uri());
    // Off: every request fetches.
    assert_eq!(
        c.send("GET", &url, Some(&admin), None).await.status,
        StatusCode::OK
    );
    let r = c
        .send(
            "PUT",
            "/api/v1/admin/settings/fetch",
            Some(&admin),
            Some(json!({ "image_cache": { "max_mb": 10 } })),
        )
        .await;
    assert_eq!(r.status, StatusCode::OK);
    // On: the second request is served from disk (the mock expects 2 hits).
    for _ in 0..3 {
        let r = c.send("GET", &url, Some(&admin), None).await;
        assert_eq!(r.status, StatusCode::OK);
        assert_eq!(r.headers.get(header::CONTENT_TYPE).unwrap(), "image/png");
    }
    let r = c
        .send(
            "POST",
            "/api/v1/admin/image-cache/clear",
            Some(&admin),
            None,
        )
        .await;
    assert_eq!(r.status, StatusCode::OK);
    assert!(r.body["freed_bytes"].as_u64().unwrap() > 0);
    let _ = std::fs::remove_dir_all(&dir);
}
