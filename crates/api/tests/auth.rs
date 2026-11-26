//! Accounts (ADR 0009): setup, sign-in, sessions and tokens, cross-site
//! protection, per-user isolation and administration.

use axum::{
    Router,
    body::Body,
    http::{Request, StatusCode, header},
};
use http_body_util::BodyExt;
use lumen_core::Engine;
use lumen_db::Db;
use serde_json::{Value, json};
use tower::ServiceExt;

async fn app() -> (Router, Engine) {
    // Mock upstreams run on 127.0.0.1.
    lumen_core::net::set_block_private(Some(false));
    let engine = Engine::new(Db::open_in_memory().await.unwrap())
        .await
        .unwrap();
    (lumen_api::router(engine.clone()), engine)
}

/// How a request authenticates.
#[derive(Clone, Copy)]
enum As<'a> {
    Nobody,
    Cookie(&'a str),
    /// The cookie, from another site.
    CrossSite(&'a str),
    Bearer(&'a str),
}

struct Resp {
    status: StatusCode,
    body: Value,
    set_cookie: Option<String>,
}

async fn call(app: &Router, who: As<'_>, method: &str, uri: &str, body: Option<Value>) -> Resp {
    let mut req = Request::builder()
        .method(method)
        .uri(uri)
        .header(header::HOST, "lumen.test");
    req = match who {
        As::Nobody => req,
        As::Cookie(c) => req
            .header(header::COOKIE, c)
            .header("sec-fetch-site", "same-origin"),
        As::CrossSite(c) => req
            .header(header::COOKIE, c)
            .header("sec-fetch-site", "cross-site")
            .header(header::ORIGIN, "https://evil.example"),
        As::Bearer(t) => req.header(header::AUTHORIZATION, format!("Bearer {t}")),
    };
    let body = match body {
        Some(v) => {
            req = req.header(header::CONTENT_TYPE, "application/json");
            Body::from(v.to_string())
        }
        None => Body::empty(),
    };
    let resp = app.clone().oneshot(req.body(body).unwrap()).await.unwrap();
    let status = resp.status();
    let set_cookie = resp
        .headers()
        .get(header::SET_COOKIE)
        .map(|v| v.to_str().unwrap().to_string());
    let bytes = resp.into_body().collect().await.unwrap().to_bytes();
    let body = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    Resp {
        status,
        body,
        set_cookie,
    }
}

/// `lumen_session=…` from a Set-Cookie header.
fn session(r: &Resp) -> String {
    let c = r.set_cookie.as_deref().expect("a session cookie");
    assert!(c.contains("HttpOnly") && c.contains("SameSite=Lax"), "{c}");
    c.split(';').next().unwrap().to_string()
}

async fn setup(app: &Router) -> String {
    let r = call(
        app,
        As::Nobody,
        "POST",
        "/api/auth/setup",
        Some(json!({"email": "Admin@Example.com", "name": "Ada", "password": "correct horse"})),
    )
    .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    assert_eq!(r.body["email"], "admin@example.com");
    assert_eq!(r.body["admin"], true);
    session(&r)
}

#[tokio::test]
async fn setup_then_sign_in_and_out() {
    let (app, _) = app().await;
    // Everything but the public routes needs a session.
    assert_eq!(
        call(&app, As::Nobody, "GET", "/api/tree", None)
            .await
            .status,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        call(&app, As::Nobody, "GET", "/api/health", None)
            .await
            .status,
        StatusCode::OK
    );
    let st = call(&app, As::Nobody, "GET", "/api/auth/status", None).await;
    assert_eq!(st.body["setup_needed"], true);
    assert_eq!(st.body["user"], Value::Null);

    // Too-short passwords are refused.
    let r = call(
        &app,
        As::Nobody,
        "POST",
        "/api/auth/setup",
        Some(json!({"email": "a@example.com", "password": "short"})),
    )
    .await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);

    let cookie = setup(&app).await;
    assert_eq!(
        call(&app, As::Cookie(&cookie), "GET", "/api/tree", None)
            .await
            .status,
        StatusCode::OK
    );
    let st = call(&app, As::Cookie(&cookie), "GET", "/api/auth/status", None).await;
    assert_eq!(st.body["setup_needed"], false);
    assert_eq!(st.body["signup_open"], false);
    assert_eq!(st.body["user"]["name"], "Ada");

    // Setup only works once.
    let r = call(
        &app,
        As::Nobody,
        "POST",
        "/api/auth/setup",
        Some(json!({"email": "b@example.com", "password": "another password"})),
    )
    .await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);

    // Wrong password, then right one (email is case-insensitive).
    let r = call(
        &app,
        As::Nobody,
        "POST",
        "/api/auth/login",
        Some(json!({"email": "admin@example.com", "password": "wrong password"})),
    )
    .await;
    assert_eq!(r.status, StatusCode::UNAUTHORIZED);
    let r = call(
        &app,
        As::Nobody,
        "POST",
        "/api/auth/login",
        Some(json!({"email": "ADMIN@example.com", "password": "correct horse"})),
    )
    .await;
    assert_eq!(r.status, StatusCode::OK);
    let second = session(&r);

    let s = call(
        &app,
        As::Cookie(&second),
        "GET",
        "/api/account/sessions",
        None,
    )
    .await;
    let list = s.body.as_array().unwrap();
    assert_eq!(list.len(), 2);
    assert_eq!(list.iter().filter(|s| s["current"] == true).count(), 1);

    // Signing out ends that session only.
    let r = call(&app, As::Cookie(&second), "POST", "/api/auth/logout", None).await;
    assert_eq!(r.status, StatusCode::NO_CONTENT);
    assert!(r.set_cookie.unwrap().contains("Max-Age=0"));
    assert_eq!(
        call(&app, As::Cookie(&second), "GET", "/api/tree", None)
            .await
            .status,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        call(&app, As::Cookie(&cookie), "GET", "/api/tree", None)
            .await
            .status,
        StatusCode::OK
    );
}

#[tokio::test]
async fn cross_site_requests_are_refused() {
    let (app, _) = app().await;
    let cookie = setup(&app).await;
    let folder = json!({"name": "News"});
    let r = call(
        &app,
        As::CrossSite(&cookie),
        "POST",
        "/api/folders",
        Some(folder.clone()),
    )
    .await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    assert_eq!(r.body["error"], "cross_site");
    // Reading is fine (SameSite=Lax decides what the browser sends).
    assert_eq!(
        call(&app, As::CrossSite(&cookie), "GET", "/api/tree", None)
            .await
            .status,
        StatusCode::OK
    );
    // Same origin, by Origin header instead of Sec-Fetch-Site.
    let req = Request::post("/api/folders")
        .header(header::HOST, "lumen.test")
        .header(header::ORIGIN, "http://lumen.test")
        .header(header::COOKIE, &cookie)
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(folder.to_string()))
        .unwrap();
    let resp = app.clone().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::CREATED);
    // Sign-in forms can't be posted from elsewhere either.
    let r = call(
        &app,
        As::CrossSite(""),
        "POST",
        "/api/auth/login",
        Some(json!({"email": "admin@example.com", "password": "correct horse"})),
    )
    .await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn api_tokens() {
    let (app, _) = app().await;
    let cookie = setup(&app).await;
    let r = call(
        &app,
        As::Nobody,
        "POST",
        "/api/auth/token",
        Some(json!({"email": "admin@example.com", "password": "correct horse", "name": "Desktop"})),
    )
    .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    let token = r.body["token"].as_str().unwrap().to_string();
    assert!(token.starts_with("lmn_"));
    assert!(r.set_cookie.is_none());
    // Bearer requests aren't subject to the cross-site check.
    let r = call(
        &app,
        As::Bearer(&token),
        "POST",
        "/api/folders",
        Some(json!({"name": "Via token"})),
    )
    .await;
    assert_eq!(r.status, StatusCode::CREATED);

    let s = call(
        &app,
        As::Cookie(&cookie),
        "GET",
        "/api/account/sessions",
        None,
    )
    .await;
    let tok = s
        .body
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["kind"] == "token")
        .unwrap()
        .clone();
    assert_eq!(tok["name"], "Desktop");
    assert_eq!(tok["expires_at"], Value::Null);
    let r = call(
        &app,
        As::Cookie(&cookie),
        "DELETE",
        &format!("/api/account/sessions/{}", tok["id"]),
        None,
    )
    .await;
    assert_eq!(r.status, StatusCode::NO_CONTENT);
    assert_eq!(
        call(&app, As::Bearer(&token), "GET", "/api/tree", None)
            .await
            .status,
        StatusCode::UNAUTHORIZED
    );
}

/// Ada (admin) adds Bob; neither sees the other's library.
#[tokio::test]
async fn libraries_are_private_and_admin_is_required() {
    let (app, _) = app().await;
    let ada = setup(&app).await;
    let r = call(
        &app,
        As::Cookie(&ada),
        "POST",
        "/api/admin/users",
        Some(json!({"email": "bob@example.com", "name": "Bob", "password": "bob's password"})),
    )
    .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    let bob_id = r.body["id"].as_i64().unwrap();
    let r = call(
        &app,
        As::Nobody,
        "POST",
        "/api/auth/login",
        Some(json!({"email": "bob@example.com", "password": "bob's password"})),
    )
    .await;
    let bob = session(&r);

    let folder = call(
        &app,
        As::Cookie(&ada),
        "POST",
        "/api/folders",
        Some(json!({"name": "Ada's"})),
    )
    .await
    .body;
    let fid = folder["id"].as_i64().unwrap();
    let inbox = call(
        &app,
        As::Cookie(&ada),
        "POST",
        "/api/inboxes",
        Some(json!({"handle": "ada-inbox", "title": "Ada's inbox"})),
    )
    .await;
    assert_eq!(inbox.status, StatusCode::CREATED, "{}", inbox.body);

    // Bob sees nothing of Ada's, and her rows answer 404 to him.
    let tree = call(&app, As::Cookie(&bob), "GET", "/api/tree", None).await;
    assert_eq!(tree.body["folders"], json!([]));
    assert_eq!(
        call(&app, As::Cookie(&bob), "GET", "/api/inboxes", None)
            .await
            .body,
        json!([])
    );
    for (m, uri) in [
        ("GET", format!("/api/folders/{fid}")),
        ("DELETE", format!("/api/folders/{fid}")),
        ("PATCH", format!("/api/folders/{fid}")),
    ] {
        let body = (m == "PATCH").then(|| json!({"name": "mine now"}));
        let r = call(&app, As::Cookie(&bob), m, &uri, body).await;
        assert_eq!(r.status, StatusCode::NOT_FOUND, "{m} {uri}");
    }
    // Bob can't put a folder under Ada's.
    let r = call(
        &app,
        As::Cookie(&bob),
        "POST",
        "/api/folders",
        Some(json!({"name": "sneaky", "parent_id": fid})),
    )
    .await;
    assert!(r.status.is_client_error(), "{}", r.status);
    // Ada's folder is untouched.
    let tree = call(&app, As::Cookie(&ada), "GET", "/api/tree", None).await;
    assert_eq!(tree.body["folders"][0]["folder"]["name"], "Ada's");

    // Settings are per user.
    let mut ui = call(&app, As::Cookie(&bob), "GET", "/api/settings/ui", None)
        .await
        .body;
    ui["hover_delay_ms"] = json!(1234);
    let r = call(&app, As::Cookie(&bob), "PUT", "/api/settings/ui", Some(ui)).await;
    assert_eq!(r.status, StatusCode::OK);
    let ada_ui = call(&app, As::Cookie(&ada), "GET", "/api/settings/ui", None)
        .await
        .body;
    assert_ne!(ada_ui["hover_delay_ms"], 1234);

    // Admin-only routes.
    for (m, uri) in [
        ("GET", "/api/admin/users"),
        ("GET", "/api/settings/server"),
        ("GET", "/api/settings/fetch"),
        ("POST", "/api/maintenance/vacuum"),
    ] {
        let r = call(&app, As::Cookie(&bob), m, uri, None).await;
        assert_eq!(r.status, StatusCode::FORBIDDEN, "{m} {uri}");
    }

    // The last admin can't be demoted; Bob can be made admin, then disabled
    // (which signs him out).
    let me = call(&app, As::Cookie(&ada), "GET", "/api/account", None)
        .await
        .body;
    let r = call(
        &app,
        As::Cookie(&ada),
        "PATCH",
        &format!("/api/admin/users/{}", me["id"]),
        Some(json!({"admin": false})),
    )
    .await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    let r = call(
        &app,
        As::Cookie(&ada),
        "PATCH",
        &format!("/api/admin/users/{bob_id}"),
        Some(json!({"disabled": true})),
    )
    .await;
    assert_eq!(r.body["disabled"], true);
    assert_eq!(
        call(&app, As::Cookie(&bob), "GET", "/api/tree", None)
            .await
            .status,
        StatusCode::UNAUTHORIZED
    );
    let r = call(
        &app,
        As::Nobody,
        "POST",
        "/api/auth/login",
        Some(json!({"email": "bob@example.com", "password": "bob's password"})),
    )
    .await;
    assert_eq!(r.status, StatusCode::UNAUTHORIZED);

    // Deleting Bob removes his account.
    let r = call(
        &app,
        As::Cookie(&ada),
        "DELETE",
        &format!("/api/admin/users/{bob_id}"),
        None,
    )
    .await;
    assert_eq!(r.status, StatusCode::NO_CONTENT);
    let users = call(&app, As::Cookie(&ada), "GET", "/api/admin/users", None)
        .await
        .body;
    assert_eq!(users.as_array().unwrap().len(), 1);
}

#[tokio::test]
async fn open_signup_and_password_change() {
    let (app, _) = app().await;
    let ada = setup(&app).await;
    let new = Some(json!({"email": "c@example.com", "password": "carol's password"}));
    let r = call(&app, As::Nobody, "POST", "/api/auth/signup", new.clone()).await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    let r = call(
        &app,
        As::Cookie(&ada),
        "PUT",
        "/api/settings/server",
        Some(json!({"allow_signup": true})),
    )
    .await;
    assert_eq!(r.status, StatusCode::OK);
    let r = call(&app, As::Nobody, "POST", "/api/auth/signup", new.clone()).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    assert_eq!(r.body["admin"], false);
    let carol = session(&r);
    // The same email again conflicts.
    let r = call(&app, As::Nobody, "POST", "/api/auth/signup", new).await;
    assert_eq!(r.status, StatusCode::CONFLICT);

    // Another session of Carol's, which a password change ends.
    let r = call(
        &app,
        As::Nobody,
        "POST",
        "/api/auth/login",
        Some(json!({"email": "c@example.com", "password": "carol's password"})),
    )
    .await;
    let other = session(&r);
    let r = call(
        &app,
        As::Cookie(&carol),
        "POST",
        "/api/account/password",
        Some(json!({"current": "wrong", "new": "a new password"})),
    )
    .await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    let r = call(
        &app,
        As::Cookie(&carol),
        "POST",
        "/api/account/password",
        Some(json!({"current": "carol's password", "new": "a new password"})),
    )
    .await;
    assert_eq!(r.status, StatusCode::NO_CONTENT);
    assert_eq!(
        call(&app, As::Cookie(&carol), "GET", "/api/tree", None)
            .await
            .status,
        StatusCode::OK
    );
    assert_eq!(
        call(&app, As::Cookie(&other), "GET", "/api/tree", None)
            .await
            .status,
        StatusCode::UNAUTHORIZED
    );
}

#[tokio::test]
async fn repeated_failures_are_throttled() {
    let (app, _) = app().await;
    setup(&app).await;
    let bad = Some(json!({"email": "throttle@example.com", "password": "nope nope"}));
    for _ in 0..5 {
        let r = call(&app, As::Nobody, "POST", "/api/auth/login", bad.clone()).await;
        assert_eq!(r.status, StatusCode::UNAUTHORIZED);
    }
    let r = call(&app, As::Nobody, "POST", "/api/auth/login", bad).await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn events_only_reach_their_owner() {
    let (app, engine) = app().await;
    let ada = setup(&app).await;
    let req = Request::get("/api/events")
        .header(header::COOKIE, &ada)
        .body(Body::empty())
        .unwrap();
    let resp = app.clone().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let mut body = resp.into_body();
    // Someone else's event first, then Ada's: only hers arrives.
    engine.emit_to(Some(999), lumen_core::Event::TreeChanged);
    engine.emit_to(Some(1), lumen_core::Event::UnreadChanged);
    let frame = tokio::time::timeout(std::time::Duration::from_secs(2), body.frame())
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    let text = String::from_utf8_lossy(frame.data_ref().unwrap()).to_string();
    assert!(text.contains("unread_changed"), "{text}");
}
