//! API integration tests: in-memory SQLite, mock upstream feeds, no network.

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
use wiremock::{Mock, MockServer, ResponseTemplate, matchers::path};

async fn app() -> (Router, Engine) {
    // Mock upstreams run on 127.0.0.1.
    lumen_core::net::set_block_private(Some(false));
    let engine = Engine::new(Db::open_in_memory().await.unwrap())
        .await
        .unwrap();
    (signed_in(&engine).await, engine)
}

/// The API as the first (admin) user: every request without its own
/// `Authorization` header gets that user's token. The user has id 1.
async fn signed_in(engine: &Engine) -> Router {
    // Mock upstreams run on 127.0.0.1.
    lumen_core::net::set_block_private(Some(false));
    let user = engine
        .db()
        .create_user("test@example.com", "Test", "x", true)
        .await
        .unwrap();
    let (token, _) = engine
        .issue_token(user.id, lumen_types::TokenKind::Token, "tests", None)
        .await
        .unwrap();
    let auth = axum::http::HeaderValue::from_str(&format!("Bearer {token}")).unwrap();
    lumen_api::router(engine.clone()).layer(axum::middleware::map_request(
        move |mut req: Request<Body>| {
            let auth = auth.clone();
            async move {
                if !req.headers().contains_key(header::AUTHORIZATION) {
                    req.headers_mut().insert(header::AUTHORIZATION, auth);
                }
                req
            }
        },
    ))
}

async fn call(app: &Router, method: &str, uri: &str, body: Option<Value>) -> (StatusCode, Value) {
    let mut req = Request::builder().method(method).uri(uri);
    let body = match body {
        Some(v) => {
            req = req.header(header::CONTENT_TYPE, "application/json");
            Body::from(v.to_string())
        }
        None => Body::empty(),
    };
    let resp = app.clone().oneshot(req.body(body).unwrap()).await.unwrap();
    let status = resp.status();
    let bytes = resp.into_body().collect().await.unwrap().to_bytes();
    let v = if bytes.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&bytes)
            .unwrap_or_else(|_| Value::String(String::from_utf8_lossy(&bytes).into()))
    };
    (status, v)
}

fn rss(n: usize) -> String {
    let items: String = (0..n)
        .map(|i| format!("<item><guid>g{i}</guid><title>Post {i} about ferris</title><link>https://s.test/{i}</link><pubDate>Mon, 0{} Jan 2025 10:00:00 GMT</pubDate></item>", i % 9 + 1))
        .collect();
    format!(
        r#"<?xml version="1.0"?><rss version="2.0"><channel><title>Upstream</title><link>https://s.test/</link><description>d</description>{items}</channel></rss>"#
    )
}

#[tokio::test]
async fn health_and_openapi() {
    let (app, _) = app().await;
    let (s, v) = call(&app, "GET", "/api/health", None).await;
    assert_eq!((s, v["status"].as_str()), (StatusCode::OK, Some("ok")));
    let (s, spec) = call(&app, "GET", "/api/openapi.json", None).await;
    assert_eq!(s, StatusCode::OK);
    assert!(spec["paths"]["/api/entries"]["get"].is_object());
    assert!(spec["paths"]["/api/folders/{id}"]["patch"].is_object());
    assert!(spec["components"]["schemas"]["Tree"].is_object());
}

#[tokio::test]
async fn subscribe_read_star_search_flow() {
    let upstream = MockServer::start().await;
    Mock::given(path("/rss"))
        .respond_with(ResponseTemplate::new(200).set_body_string(rss(5)))
        .mount(&upstream)
        .await;
    let (app, _) = app().await;

    let (s, folder) = call(&app, "POST", "/api/folders", Some(json!({"name": "Rust"}))).await;
    assert_eq!(s, StatusCode::CREATED);
    let (s, sub) = call(
        &app,
        "POST",
        "/api/folders",
        Some(json!({"name": "Async", "parent_id": folder["id"]})),
    )
    .await;
    assert_eq!(s, StatusCode::CREATED);

    let url = format!("{}/rss", upstream.uri());
    let (s, feed) = call(
        &app,
        "POST",
        "/api/feeds",
        Some(json!({"url": url, "folder_id": sub["id"], "title": "My title"})),
    )
    .await;
    assert_eq!(s, StatusCode::CREATED, "{feed}");
    assert_eq!(feed["custom_title"], "My title");
    assert!(
        feed.get("etag").is_none(),
        "internal fields are not exposed"
    );

    // Duplicate subscribe → 409.
    let (s, err) = call(&app, "POST", "/api/feeds", Some(json!({"url": url}))).await;
    assert_eq!(
        (s, err["error"].as_str()),
        (StatusCode::CONFLICT, Some("conflict"))
    );

    // Tree rolls counts up to the parent folder.
    let (_, tree) = call(&app, "GET", "/api/tree", None).await;
    assert_eq!(tree["total_unread"], 5);
    assert_eq!(tree["folders"][0]["unread"], 5);
    assert_eq!(tree["folders"][0]["children"][0]["feeds"][0]["unread"], 5);

    // Folder scope includes sub-folders.
    let (_, page) = call(
        &app,
        "GET",
        &format!("/api/entries?folder_id={}&limit=2", folder["id"]),
        None,
    )
    .await;
    assert_eq!(page["entries"].as_array().unwrap().len(), 2);
    let cursor = page["next_cursor"]
        .as_str()
        .unwrap_or_else(|| panic!("{page}"))
        .to_string();
    let (_, page2) = call(
        &app,
        "GET",
        &format!(
            "/api/entries?folder_id={}&limit=10&cursor={cursor}",
            folder["id"]
        ),
        None,
    )
    .await;
    assert_eq!(page2["entries"].as_array().unwrap().len(), 3);

    let first = page["entries"][0]["id"].as_i64().unwrap();
    let (s, _) = call(
        &app,
        "POST",
        "/api/entries/state",
        Some(json!({"ids": [first], "read": true, "starred": true})),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    let (_, starred) = call(&app, "GET", "/api/entries?filter=starred", None).await;
    assert_eq!(starred["entries"][0]["id"], first);
    let (_, unread) = call(&app, "GET", "/api/entries?filter=unread&limit=100", None).await;
    assert_eq!(unread["entries"].as_array().unwrap().len(), 4);

    let (_, entry) = call(&app, "GET", &format!("/api/entries/{first}"), None).await;
    assert!(entry["read_at"].is_i64() && entry["starred_at"].is_i64());

    // Mark folder read, then undo with the returned ids.
    let (_, marked) = call(
        &app,
        "POST",
        "/api/entries/mark-read",
        Some(json!({"scope": {"kind": "folder", "id": folder["id"]}})),
    )
    .await;
    assert_eq!(marked["ids"].as_array().unwrap().len(), 4);
    let (_, tree) = call(&app, "GET", "/api/tree", None).await;
    assert_eq!(tree["total_unread"], 0);
    call(
        &app,
        "POST",
        "/api/entries/state",
        Some(json!({"ids": marked["ids"], "read": false})),
    )
    .await;
    let (_, tree) = call(&app, "GET", "/api/tree", None).await;
    assert_eq!(tree["total_unread"], 4);

    let (_, hits) = call(&app, "GET", "/api/search?q=ferr", None).await;
    assert_eq!(hits.as_array().unwrap().len(), 5);
    assert!(hits[0]["snippet"].as_str().unwrap().contains("<mark>"));
}

#[tokio::test]
async fn folder_reparent_cycle_is_rejected() {
    let (app, _) = app().await;
    let (_, a) = call(&app, "POST", "/api/folders", Some(json!({"name": "A"}))).await;
    let (_, b) = call(
        &app,
        "POST",
        "/api/folders",
        Some(json!({"name": "B", "parent_id": a["id"]})),
    )
    .await;
    let (s, err) = call(
        &app,
        "PATCH",
        &format!("/api/folders/{}", a["id"]),
        Some(json!({"parent_id": b["id"]})),
    )
    .await;
    assert_eq!(
        (s, err["error"].as_str()),
        (StatusCode::UNPROCESSABLE_ENTITY, Some("invalid"))
    );
    // Explicit null moves to root.
    let (s, moved) = call(
        &app,
        "PATCH",
        &format!("/api/folders/{}", b["id"]),
        Some(json!({"parent_id": null})),
    )
    .await;
    assert_eq!(
        (s, moved["parent_id"].clone()),
        (StatusCode::OK, Value::Null)
    );
    // Absent field leaves parent alone.
    let (_, renamed) = call(
        &app,
        "PATCH",
        &format!("/api/folders/{}", b["id"]),
        Some(json!({"name": "B2"})),
    )
    .await;
    assert_eq!(
        (renamed["name"].as_str(), renamed["parent_id"].clone()),
        (Some("B2"), Value::Null)
    );
    let (s, _) = call(
        &app,
        "DELETE",
        &format!("/api/folders/{}?mode=delete_feeds", a["id"]),
        None,
    )
    .await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    let (s, _) = call(&app, "GET", &format!("/api/folders/{}", a["id"]), None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn opml_import_export_over_http() {
    let (app, _) = app().await;
    let opml = r#"<opml version="2.0"><body><outline text="News"><outline text="World"><outline xmlUrl="https://w.test/rss" text="W"/></outline></outline></body></opml>"#;
    let req = Request::post("/api/opml")
        .header(header::CONTENT_TYPE, "text/x-opml")
        .body(Body::from(opml))
        .unwrap();
    let resp = app.clone().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let report: Value =
        serde_json::from_slice(&resp.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(
        (
            report["folders_created"].as_i64(),
            report["feeds_added"].as_i64()
        ),
        (Some(2), Some(1))
    );

    let resp = app
        .clone()
        .oneshot(Request::get("/api/opml").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert!(
        resp.headers()[header::CONTENT_TYPE]
            .to_str()
            .unwrap()
            .starts_with("text/x-opml")
    );
    let xml = String::from_utf8(
        resp.into_body()
            .collect()
            .await
            .unwrap()
            .to_bytes()
            .to_vec(),
    )
    .unwrap();
    let doc = lumen_core::opml::parse(&xml).unwrap();
    assert_eq!(doc.feed_count(), 1);
    assert!(xml.contains(r#"<outline text="World" title="World">"#));

    let (s, err) = call(&app, "POST", "/api/opml", Some(json!("not xml"))).await;
    assert_eq!(
        (s, err["error"].as_str()),
        (StatusCode::UNPROCESSABLE_ENTITY, Some("invalid_opml"))
    );
}

#[tokio::test]
async fn upstream_errors_map_to_clear_statuses() {
    let upstream = MockServer::start().await;
    Mock::given(path("/html"))
        .respond_with(ResponseTemplate::new(200).set_body_string("<html>nope</html>"))
        .mount(&upstream)
        .await;
    Mock::given(path("/gone"))
        .respond_with(ResponseTemplate::new(410))
        .mount(&upstream)
        .await;
    let (app, _) = app().await;
    let (s, e) = call(
        &app,
        "POST",
        "/api/feeds",
        Some(json!({"url": format!("{}/html", upstream.uri())})),
    )
    .await;
    assert_eq!(
        (s, e["error"].as_str()),
        (StatusCode::UNPROCESSABLE_ENTITY, Some("not_a_feed"))
    );
    let (s, e) = call(
        &app,
        "POST",
        "/api/feeds/preview",
        Some(json!({"url": format!("{}/gone", upstream.uri())})),
    )
    .await;
    assert_eq!(
        (s, e["error"].as_str()),
        (StatusCode::BAD_GATEWAY, Some("fetch_failed"))
    );
    assert_eq!(e["message"], "HTTP 410 Gone");
}

#[tokio::test]
async fn sse_stream_delivers_events() {
    let (app, engine) = app().await;
    let resp = app
        .clone()
        .oneshot(Request::get("/api/events").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(resp.headers()[header::CONTENT_TYPE], "text/event-stream");
    let mut body = resp.into_body();
    engine.emit_to(Some(1), lumen_core::Event::UnreadChanged);
    let frame = tokio::time::timeout(std::time::Duration::from_secs(2), body.frame())
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    let text = String::from_utf8(frame.into_data().unwrap().to_vec()).unwrap();
    assert!(text.contains("event: unread_changed"), "{text}");
    assert!(
        text.contains(r#"data: {"type":"unread_changed"}"#),
        "{text}"
    );
}

#[tokio::test]
async fn bulk_and_settings_validation() {
    let (app, _) = app().await;
    let (_, f) = call(
        &app,
        "POST",
        "/api/folders",
        Some(json!({"name": "Target"})),
    )
    .await;
    let opml = r#"<opml><body><outline xmlUrl="https://1.test/rss" text="1"/><outline xmlUrl="https://2.test/rss" text="2"/></body></opml>"#;
    let req = Request::post("/api/opml").body(Body::from(opml)).unwrap();
    app.clone().oneshot(req).await.unwrap();
    let (_, feeds) = call(&app, "GET", "/api/feeds", None).await;
    let ids: Vec<i64> = feeds
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["id"].as_i64().unwrap())
        .collect();
    let (s, _) = call(
        &app,
        "POST",
        "/api/feeds/bulk",
        Some(json!({"feed_ids": ids, "op": "move", "folder_id": f["id"]})),
    )
    .await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    let (_, tree) = call(&app, "GET", "/api/tree", None).await;
    assert_eq!(tree["folders"][0]["feeds"].as_array().unwrap().len(), 2);
    let (s, _) = call(
        &app,
        "POST",
        "/api/feeds/bulk",
        Some(json!({"feed_ids": ids, "op": "set_view", "view_type": "pictures"})),
    )
    .await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    let (_, feed) = call(&app, "GET", &format!("/api/feeds/{}", ids[0]), None).await;
    assert_eq!(feed["view_type"], "pictures");

    let (_, mut settings) = call(&app, "GET", "/api/settings/fetch", None).await;
    settings["concurrency"] = json!(0);
    let (s, _) = call(&app, "PUT", "/api/settings/fetch", Some(settings.clone())).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    settings["concurrency"] = json!(8);
    let (s, saved) = call(&app, "PUT", "/api/settings/fetch", Some(settings)).await;
    assert_eq!(
        (s, saved["concurrency"].as_i64()),
        (StatusCode::OK, Some(8))
    );
    let (s, _) = call(
        &app,
        "PUT",
        "/api/settings/fetch",
        Some(json!({"unknown_key": 1})),
    )
    .await;
    assert_eq!(
        s,
        StatusCode::UNPROCESSABLE_ENTITY,
        "unknown keys are rejected"
    );
}

const PNG_1X1: &[u8] = &[
    0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1F, 0x15, 0xC4,
    0x89, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9C, 0x63, 0x00, 0x01, 0x00, 0x00,
    0x05, 0x00, 0x01, 0x0D, 0x0A, 0x2D, 0xB4, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4E, 0x44, 0xAE,
    0x42, 0x60, 0x82,
];

#[tokio::test]
async fn image_proxy_caches_on_disk_and_rejects_non_images() {
    let upstream = MockServer::start().await;
    // Served without a content type: the proxy must sniff it. Only one upstream hit allowed.
    Mock::given(path("/pic"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(PNG_1X1.to_vec()))
        .expect(1)
        .mount(&upstream)
        .await;
    Mock::given(path("/page"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "text/html")
                .set_body_string("<html>"),
        )
        .mount(&upstream)
        .await;
    let cache = tempfile::tempdir().unwrap();
    let engine = Engine::with_cache_dir(
        Db::open_in_memory().await.unwrap(),
        Some(cache.path().to_path_buf()),
    )
    .await
    .unwrap();
    let app = signed_in(&engine).await;

    let uri = format!("/api/proxy/image?url={}/pic", upstream.uri());
    // Twice: the upstream mock expects one request, so the second answer
    // comes from the cache.
    for _ in 0..2 {
        let resp = app
            .clone()
            .oneshot(Request::get(&uri).body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        assert_eq!(resp.headers()[header::CONTENT_TYPE], "image/png");
        assert!(
            resp.headers()[header::CONTENT_SECURITY_POLICY]
                .to_str()
                .unwrap()
                .contains("sandbox")
        );
        let body = resp.into_body().collect().await.unwrap().to_bytes();
        assert_eq!(&body[..], PNG_1X1);
    }
    assert!(engine.image_cache_size().await > 0);

    let (s, e) = call(
        &app,
        "GET",
        &format!("/api/proxy/image?url={}/page", upstream.uri()),
        None,
    )
    .await;
    assert_eq!(
        (s, e["error"].as_str()),
        (StatusCode::UNSUPPORTED_MEDIA_TYPE, Some("proxy_failed"))
    );
    let (s, _) = call(&app, "GET", "/api/proxy/image?url=file:///etc/passwd", None).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let (s, _) = call(
        &app,
        "GET",
        &format!("/api/proxy/image?url={}/missing", upstream.uri()),
        None,
    )
    .await;
    assert_eq!(s, StatusCode::BAD_GATEWAY);

    let (s, m) = call(&app, "GET", "/api/settings/media", None).await;
    assert_eq!(
        (s, m["proxy_images"].as_bool()),
        (StatusCode::OK, Some(true))
    );
}

#[tokio::test]
async fn ui_settings_reset_full_text_and_opml_options() {
    let upstream = MockServer::start().await;
    let para = "Readable article body that is long enough to keep. ".repeat(10);
    Mock::given(path("/post"))
        .respond_with(ResponseTemplate::new(200).set_body_string(format!(
            "<html><body><nav>Menu Login</nav><article><h1>Post</h1><p>{para}</p><p>{para}</p></article></body></html>"
        )))
        .mount(&upstream)
        .await;
    let feed_xml = format!(
        r#"<?xml version="1.0"?><rss version="2.0"><channel><title>U</title><link>{0}/</link><description>d</description>
        <item><guid>1</guid><title>Post</title><link>{0}/post</link><description>short</description></item></channel></rss>"#,
        upstream.uri()
    );
    Mock::given(path("/rss"))
        .respond_with(ResponseTemplate::new(200).set_body_string(feed_xml))
        .mount(&upstream)
        .await;
    let (app, _) = app().await;

    // UI settings: defaults, save, reset.
    let (_, mut ui) = call(&app, "GET", "/api/settings/ui", None).await;
    assert_eq!(ui["dim_read"], true);
    ui["group_by_date"] = json!(true);
    let (s, saved) = call(&app, "PUT", "/api/settings/ui", Some(ui)).await;
    assert_eq!(
        (s, saved["group_by_date"].as_bool()),
        (StatusCode::OK, Some(true))
    );
    let (s, reset) = call(&app, "POST", "/api/settings/ui/reset", None).await;
    assert_eq!(
        (s, reset["group_by_date"].as_bool()),
        (StatusCode::OK, Some(false))
    );
    let (s, _) = call(&app, "POST", "/api/settings/nope/reset", None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);

    // Full text on demand, then re-fetch.
    let (_, feed) = call(
        &app,
        "POST",
        "/api/feeds",
        Some(json!({"url": format!("{}/rss", upstream.uri()), "hide_from_timeline": true})),
    )
    .await;
    assert_eq!(feed["settings"]["hide_from_timeline"], true);
    let (_, page) = call(
        &app,
        "GET",
        &format!("/api/entries?feed_id={}", feed["id"]),
        None,
    )
    .await;
    let id = page["entries"][0]["id"].as_i64().unwrap();
    let (s, entry) = call(&app, "POST", &format!("/api/entries/{id}/full-text"), None).await;
    assert_eq!(s, StatusCode::OK, "{entry}");
    let readable = entry["content_readable"].as_str().unwrap();
    assert!(readable.contains("Readable article body") && !readable.contains("Login"));
    // Hidden from the All timeline, visible in the feed itself.
    let (_, all) = call(&app, "GET", "/api/entries", None).await;
    assert!(all["entries"].as_array().unwrap().is_empty());
    let (s, rep) = call(
        &app,
        "POST",
        &format!("/api/feeds/{}/refetch", feed["id"]),
        None,
    )
    .await;
    assert_eq!((s, rep["error"].clone()), (StatusCode::OK, Value::Null));

    // OPML preview, selective import, export layouts.
    let opml = r#"<opml version="2.0"><body><outline text="A"><outline xmlUrl="https://a.test/1" text="One"/><outline xmlUrl="https://a.test/2" text="Two"/></outline><outline text="B"><outline xmlUrl="https://b.test/3" text="Three"/></outline></body></opml>"#;
    let req = Request::post("/api/opml/preview")
        .body(Body::from(opml))
        .unwrap();
    let resp = app.clone().oneshot(req).await.unwrap();
    let preview: Value =
        serde_json::from_slice(&resp.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(preview["feed_count"], 3);
    assert_eq!(preview["nodes"][0]["kind"], "folder");
    let (_, rep) = call(
        &app,
        "POST",
        "/api/opml/import",
        Some(json!({"xml": opml, "include": ["https://a.test/2"]})),
    )
    .await;
    assert_eq!(
        (rep["feeds_added"].as_i64(), rep["folders_created"].as_i64()),
        (Some(1), Some(1)),
        "folder B is skipped"
    );
    let resp = app
        .clone()
        .oneshot(
            Request::get("/api/opml?layout=views")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let xml = String::from_utf8(
        resp.into_body()
            .collect()
            .await
            .unwrap()
            .to_bytes()
            .to_vec(),
    )
    .unwrap();
    assert!(
        xml.contains(r#"<outline text="Articles" title="Articles">"#),
        "{xml}"
    );
    let resp = app
        .clone()
        .oneshot(
            Request::get("/api/opml?layout=flat")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let xml = String::from_utf8(
        resp.into_body()
            .collect()
            .await
            .unwrap()
            .to_bytes()
            .to_vec(),
    )
    .unwrap();
    assert!(!xml.contains(r#"text="A""#));
}

async fn webhook(app: &Router, handle: &str, secret: &str, body: Value) -> (StatusCode, Value) {
    let req = Request::builder()
        .method("POST")
        .uri(format!("/api/inboxes/{handle}/webhook"))
        .header(header::CONTENT_TYPE, "application/json")
        .header("x-lumen-secret", secret)
        .body(Body::from(body.to_string()))
        .unwrap();
    let resp = app.clone().oneshot(req).await.unwrap();
    let status = resp.status();
    let bytes = resp.into_body().collect().await.unwrap().to_bytes();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

#[tokio::test]
async fn inboxes_receive_webhooks_with_their_secret() {
    let (app, _) = app().await;
    let (st, inbox) = call(
        &app,
        "POST",
        "/api/inboxes",
        Some(json!({"handle": "news", "title": "Newsletters"})),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED);
    let secret = inbox["webhook_secret"].as_str().unwrap().to_string();
    assert_eq!(secret.len(), 48);
    // Bad handles and duplicates are refused.
    assert_eq!(
        call(
            &app,
            "POST",
            "/api/inboxes",
            Some(json!({"handle": "No Way", "title": "x"}))
        )
        .await
        .0,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    assert_eq!(
        call(
            &app,
            "POST",
            "/api/inboxes",
            Some(json!({"handle": "news", "title": "x"}))
        )
        .await
        .0,
        StatusCode::CONFLICT
    );

    // A rule that stars newsletters mentioning Rust also runs on inbox entries.
    call(&app, "POST", "/api/rules", Some(json!({"name": "rust", "conditions": {"any": [[{"field": "entry_title", "op": "contains", "value": "rust"}]]}, "operations": [{"type": "star"}]}))).await;

    let item = json!({"guid": "m1", "title": "Rust weekly", "content": "<p>Hi<script>alert(1)</script></p>", "publishedAt": "2026-01-02T03:04:05Z", "media": ["https://img.test/a.png"]});
    assert_eq!(
        webhook(&app, "news", "wrong", item.clone()).await.0,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        webhook(&app, "nobody", &secret, item.clone()).await.0,
        StatusCode::UNAUTHORIZED
    );
    let (st, r) = webhook(&app, "news", &secret, item.clone()).await;
    assert_eq!(st, StatusCode::OK, "{r}");
    assert_eq!(r["inserted"].as_array().unwrap().len(), 1);
    // The same guid again updates instead of duplicating; arrays work.
    let (_, r) = webhook(
        &app,
        "news",
        &secret,
        json!([item, {"title": "Plain", "content": "line one\n\nline two"}]),
    )
    .await;
    assert_eq!(r["inserted"].as_array().unwrap().len(), 1);

    let id = inbox["id"].as_i64().unwrap();
    let (_, page) = call(&app, "GET", &format!("/api/entries?inbox_id={id}"), None).await;
    let entries = page["entries"].as_array().unwrap();
    assert_eq!(entries.len(), 2);
    let rust = entries
        .iter()
        .find(|e| e["title"] == "Rust weekly")
        .unwrap();
    assert!(rust["starred_at"].is_number(), "rule applied");
    assert_eq!(rust["published_at"], json!(1767323045000i64));
    let (_, full) = call(&app, "GET", &format!("/api/entries/{}", rust["id"]), None).await;
    assert!(
        !full["content_html"].as_str().unwrap().contains("script"),
        "sanitised"
    );
    let (_, inboxes) = call(&app, "GET", "/api/inboxes", None).await;
    assert_eq!(inboxes[0]["unread"], 2);

    // Rotating the secret locks out the old one; inbox entries can be deleted.
    let (_, rotated) = call(&app, "POST", &format!("/api/inboxes/{id}/secret"), None).await;
    assert_ne!(rotated["webhook_secret"], json!(secret));
    assert_eq!(
        webhook(&app, "news", &secret, json!({"title": "x"}))
            .await
            .0,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        call(
            &app,
            "DELETE",
            &format!("/api/entries/{}", rust["id"]),
            None
        )
        .await
        .0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        call(&app, "DELETE", &format!("/api/inboxes/{id}"), None)
            .await
            .0,
        StatusCode::NO_CONTENT
    );
}

#[tokio::test]
async fn lists_smart_folders_and_public_pages() {
    let server = MockServer::start().await;
    Mock::given(path("/a.xml"))
        .respond_with(ResponseTemplate::new(200).set_body_string(rss(3)))
        .mount(&server)
        .await;
    Mock::given(path("/b.xml"))
        .respond_with(ResponseTemplate::new(200).set_body_string(rss(2).replace("ferris", "crabs")))
        .mount(&server)
        .await;
    let (app, _) = app().await;
    let (_, a) = call(
        &app,
        "POST",
        "/api/feeds",
        Some(json!({"url": format!("{}/a.xml", server.uri())})),
    )
    .await;
    let (_, b) = call(
        &app,
        "POST",
        "/api/feeds",
        Some(json!({"url": format!("{}/b.xml", server.uri())})),
    )
    .await;
    let (st, list) = call(
        &app,
        "POST",
        "/api/lists",
        Some(json!({"title": "My Crab List", "feed_ids": [a["id"]]})),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED);
    assert_eq!(list["slug"], "my-crab-list");
    let lid = list["id"].as_i64().unwrap();
    let (_, page) = call(&app, "GET", &format!("/api/entries?list_id={lid}"), None).await;
    assert_eq!(page["entries"].as_array().unwrap().len(), 3);
    let (_, list) = call(
        &app,
        "POST",
        &format!("/api/lists/{lid}/feeds"),
        Some(json!({"add": [b["id"]]})),
    )
    .await;
    assert_eq!(list["feed_ids"].as_array().unwrap().len(), 2);
    assert_eq!(list["unread"], 5);

    // Private lists aren't served publicly; public ones are, in four formats.
    assert_eq!(
        call(&app, "GET", "/public/lists/my-crab-list", None)
            .await
            .0,
        StatusCode::NOT_FOUND
    );
    call(
        &app,
        "PUT",
        &format!("/api/lists/{lid}"),
        Some(json!({"title": "My Crab List", "is_public": true, "feed_ids": list["feed_ids"]})),
    )
    .await;
    let (st, html) = call(&app, "GET", "/public/lists/my-crab-list", None).await;
    assert_eq!(st, StatusCode::OK);
    assert!(html.as_str().unwrap().contains("og:title"));
    let (_, rss_out) = call(&app, "GET", "/public/lists/my-crab-list.rss", None).await;
    assert!(rss_out.as_str().unwrap().contains("<item>"));
    let (_, json_out) = call(&app, "GET", "/public/lists/my-crab-list.json", None).await;
    assert_eq!(json_out["items"].as_array().unwrap().len(), 5);
    let (_, opml) = call(&app, "GET", "/public/lists/my-crab-list.opml", None).await;
    assert_eq!(opml.as_str().unwrap().matches("<outline").count(), 2);

    // Smart folder: unread entries whose title mentions crabs.
    let (st, smart) = call(&app, "POST", "/api/smart-folders", Some(json!({"name": "Crabs", "query": {"unread_only": true, "conditions": {"any": [[{"field": "entry_title", "op": "contains", "value": "crabs"}]]}}}))).await;
    assert_eq!(st, StatusCode::CREATED, "{smart}");
    let sid = smart["id"].as_i64().unwrap();
    let (_, page) = call(
        &app,
        "GET",
        &format!("/api/entries?smart_id={sid}&limit=1"),
        None,
    )
    .await;
    assert_eq!(
        page["entries"]
            .as_array()
            .unwrap_or_else(|| panic!("{page}"))
            .len(),
        1
    );
    let cursor = page["next_cursor"]
        .as_str()
        .unwrap_or_else(|| panic!("{page}"))
        .to_string();
    let (_, page2) = call(
        &app,
        "GET",
        &format!("/api/entries?smart_id={sid}&limit=1&cursor={cursor}"),
        None,
    )
    .await;
    assert_eq!(page2["entries"].as_array().unwrap().len(), 1);
    assert_ne!(page["entries"][0]["id"], page2["entries"][0]["id"]);
    // A full page may say "maybe more"; the next one is then empty and final.
    if let Some(c) = page2["next_cursor"].as_str() {
        let (_, page3) = call(
            &app,
            "GET",
            &format!("/api/entries?smart_id={sid}&limit=1&cursor={c}"),
            None,
        )
        .await;
        assert!(page3["entries"].as_array().unwrap().is_empty());
        assert!(page3["next_cursor"].is_null());
    }
    assert_eq!(call(&app, "POST", "/api/smart-folders", Some(json!({"name": "Bad", "query": {"conditions": {"any": [[{"field": "entry_title", "op": "regex", "value": "("}]]}}}))).await.0, StatusCode::UNPROCESSABLE_ENTITY);
}

#[tokio::test]
async fn integrations_save_entries_and_keep_secrets_private() {
    use wiremock::matchers::{body_partial_json, header as h, method};
    let server = MockServer::start().await;
    Mock::given(path("/f.xml"))
        .respond_with(ResponseTemplate::new(200).set_body_string(rss(1)))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/api/bookmarks/"))
        .and(h("authorization", "Token ld-secret"))
        .and(body_partial_json(
            json!({"url": "https://s.test/0", "tag_names": ["lumen", "rss"]}),
        ))
        .respond_with(ResponseTemplate::new(201).set_body_json(json!({"id": 1})))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("PUT"))
        .and(path("/custom"))
        .and(h("x-key", "k1"))
        .and(body_partial_json(json!({"t": "Post 0 about ferris"})))
        .respond_with(ResponseTemplate::new(200))
        .expect(1)
        .mount(&server)
        .await;
    let (app, _) = app().await;
    let (_, feed) = call(
        &app,
        "POST",
        "/api/feeds",
        Some(json!({"url": format!("{}/f.xml", server.uri())})),
    )
    .await;
    let (_, page) = call(
        &app,
        "GET",
        &format!("/api/entries?feed_id={}", feed["id"]),
        None,
    )
    .await;
    let eid = page["entries"][0]["id"].as_i64().unwrap();

    // Turning on without the required token is refused; with it, the token isn't echoed.
    let (st, _) = call(
        &app,
        "PUT",
        "/api/integrations/linkding",
        Some(json!({"enabled": true, "config": {"url": server.uri()}})),
    )
    .await;
    assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY);
    let (st, state) = call(&app, "PUT", "/api/integrations/linkding",
        Some(json!({"enabled": true, "config": {"url": server.uri(), "tags": "lumen rss"}, "secrets": {"token": "ld-secret"}}))).await;
    assert_eq!(st, StatusCode::OK, "{state}");
    assert_eq!(state["configured"], true);
    assert_eq!(state["secrets_set"], json!(["token"]));
    let (_, all) = call(&app, "GET", "/api/integrations", None).await;
    assert!(!all.to_string().contains("ld-secret"));
    // Saving keeps the token when it's omitted.
    call(
        &app,
        "PUT",
        "/api/integrations/linkding",
        Some(json!({"enabled": true, "config": {"url": server.uri(), "tags": "lumen rss"}})),
    )
    .await;

    let (st, r) = call(
        &app,
        "POST",
        &format!("/api/entries/{eid}/save/linkding"),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{r}");
    assert_eq!(r["message"], "Saved to linkding");
    let (st, _) = call(
        &app,
        "POST",
        &format!("/api/entries/{eid}/save/readwise"),
        None,
    )
    .await;
    assert_eq!(
        st,
        StatusCode::UNPROCESSABLE_ENTITY,
        "off integrations refuse"
    );

    // Custom HTTP integration, previewed then run.
    let custom = json!({"name": "My API", "kind": "http", "template": {"method": "PUT", "url": format!("{}/custom?u=[url]", server.uri()),
        "headers": [["X-Key", "k1"]], "body": "{\"t\": \"[title]\", \"md\": \"[content_markdown]\"}"}});
    let (_, preview) = call(
        &app,
        "POST",
        "/api/integrations/custom/preview",
        Some(json!({"integration": custom, "entry_id": eid})),
    )
    .await;
    assert!(
        preview["url"]
            .as_str()
            .unwrap()
            .ends_with("u=https%3A%2F%2Fs.test%2F0"),
        "{preview}"
    );
    let (st, c) = call(&app, "POST", "/api/integrations/custom", Some(custom)).await;
    assert_eq!(st, StatusCode::CREATED);
    let (st, r) = call(
        &app,
        "POST",
        &format!("/api/entries/{eid}/custom/{}", c["id"]),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{r}");
    // URL-scheme integrations hand the URL back to the browser.
    let (_, scheme) = call(&app, "POST", "/api/integrations/custom", Some(json!({"name": "Things", "kind": "url_scheme", "template": {"url": "things:///add?title=[title]"}}))).await;
    let (_, r) = call(
        &app,
        "POST",
        &format!("/api/entries/{eid}/custom/{}", scheme["id"]),
        None,
    )
    .await;
    assert_eq!(
        r["open_url"],
        "things:///add?title=Post%200%20about%20ferris"
    );
    assert_eq!(call(&app, "POST", "/api/integrations/custom", Some(json!({"name": "x", "kind": "url_scheme", "template": {"url": "javascript:alert(1)"}}))).await.0, StatusCode::UNPROCESSABLE_ENTITY);

    // Export without secrets, then with.
    let (_, x) = call(&app, "GET", "/api/integrations/export", None).await;
    assert!(!x.to_string().contains("ld-secret"));
    assert_eq!(x["custom"].as_array().unwrap().len(), 2);
    let (_, x2) = call(&app, "GET", "/api/integrations/export?secrets=true", None).await;
    assert_eq!(
        x2["integrations"]["linkding"]["secrets"]["token"],
        "ld-secret"
    );
    let (st, imported) = call(&app, "POST", "/api/integrations/import", Some(x)).await;
    assert_eq!(st, StatusCode::OK, "{imported}");
    assert_eq!(imported["custom"], 2);
}

#[tokio::test]
async fn rsshub_fallback_instances_and_route_catalogue() {
    use wiremock::matchers::{method, query_param};
    let primary = MockServer::start().await;
    let backup = MockServer::start().await;
    Mock::given(path("/github/issue/x/y"))
        .respond_with(ResponseTemplate::new(503))
        .mount(&primary)
        .await;
    Mock::given(path("/github/issue/x/y"))
        .and(query_param("key", "b-key"))
        .respond_with(ResponseTemplate::new(200).set_body_string(rss(2)))
        .mount(&backup)
        .await;
    Mock::given(method("GET")).and(path("/api/namespace")).respond_with(ResponseTemplate::new(200).set_body_json(json!({
        "github": {"name": "GitHub", "lang": "en", "routes": {"/issue/:user/:repo": {"path": "/issue/:user/:repo", "name": "Repo Issues", "categories": ["programming"]}}}
    }))).mount(&primary).await;
    Mock::given(path("/public/lists/x.opml")).respond_with(ResponseTemplate::new(200).set_body_string(
        r#"<opml version="2.0"><body><outline type="rss" text="a" xmlUrl="https://a.test/feed"/></body></opml>"#)).mount(&backup).await;
    let (app, _) = app().await;

    let (_, mut settings) = call(&app, "GET", "/api/settings/fetch", None).await;
    settings["rsshub_url"] = json!(primary.uri());
    settings["rsshub_fallbacks"] = json!([{"url": "https://u:p@bad.test"}]);
    assert_eq!(
        call(&app, "PUT", "/api/settings/fetch", Some(settings.clone()))
            .await
            .0,
        StatusCode::BAD_REQUEST
    );
    settings["rsshub_fallbacks"] = json!([{"url": backup.uri(), "key": "b-key"}]);
    let (st, saved) = call(&app, "PUT", "/api/settings/fetch", Some(settings)).await;
    assert_eq!(st, StatusCode::OK, "{saved}");

    // The primary fails; the backup (with its key) serves the route.
    let (st, feed) = call(
        &app,
        "POST",
        "/api/feeds",
        Some(json!({"url": "rsshub://github/issue/x/y"})),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED, "{feed}");
    assert_eq!(feed["is_rsshub"], true);
    let (_, page) = call(
        &app,
        "GET",
        &format!("/api/entries?feed_id={}", feed["id"]),
        None,
    )
    .await;
    assert_eq!(page["entries"].as_array().unwrap().len(), 2);
    let (_, report) = call(
        &app,
        "POST",
        &format!("/api/refresh?feed_id={}", feed["id"]),
        None,
    )
    .await;
    assert!(
        !report.to_string().contains("503"),
        "refresh used the fallback: {report}"
    );

    let (st, found) = call(&app, "GET", "/api/rsshub/routes?q=github&lang=en", None).await;
    assert_eq!(st, StatusCode::OK, "{found}");
    assert_eq!(found["total"], 1);
    assert_eq!(found["routes"][0]["params"][0]["name"], "user");

    let (st, opml) = call(
        &app,
        "POST",
        "/api/opml/fetch",
        Some(json!({"url": format!("{}/public/lists/x", backup.uri())})),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    assert!(opml.as_str().unwrap().contains("xmlUrl"));
}

#[tokio::test]
async fn inbox_mailbox_settings_hide_the_password() {
    let (app, _) = app().await;
    let (_, inbox) = call(
        &app,
        "POST",
        "/api/inboxes",
        Some(json!({"handle": "mail", "title": "Mail"})),
    )
    .await;
    let id = inbox["id"].as_i64().unwrap();
    let (st, _) = call(
        &app,
        "PUT",
        &format!("/api/inboxes/{id}/imap"),
        Some(json!({"imap": {"host": "imap.example.com", "username": "me", "tls": false}})),
    )
    .await;
    assert_eq!(
        st,
        StatusCode::UNPROCESSABLE_ENTITY,
        "plain IMAP to a remote host is refused"
    );
    let (st, saved) = call(&app, "PUT", &format!("/api/inboxes/{id}/imap"),
        Some(json!({"imap": {"host": "imap.example.com", "username": "me", "address": "news@example.com"}, "password": "pw123"}))).await;
    assert_eq!(st, StatusCode::OK, "{saved}");
    assert_eq!(saved["imap"]["folder"], "INBOX");
    assert_eq!(saved["imap_status"]["has_password"], true);
    assert!(!saved.to_string().contains("pw123"));
    let (st, _) = call(
        &app,
        "PUT",
        &format!("/api/inboxes/{id}/imap"),
        Some(json!({"imap": null})),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    let (_, list) = call(&app, "GET", "/api/inboxes", None).await;
    assert!(list[0]["imap"].is_null());
}

#[tokio::test]
async fn search_covers_only_the_list_it_is_in() {
    let server = MockServer::start().await;
    Mock::given(path("/a.xml"))
        .respond_with(ResponseTemplate::new(200).set_body_string(rss(3)))
        .mount(&server)
        .await;
    Mock::given(path("/b.xml"))
        .respond_with(ResponseTemplate::new(200).set_body_string(rss(2).replace("ferris", "crabs")))
        .mount(&server)
        .await;
    let (app, _) = app().await;
    let mut feeds = vec![];
    for name in ["a", "b"] {
        let url = format!("{}/{name}.xml", server.uri());
        let (_, feed) = call(&app, "POST", "/api/feeds", Some(json!({"url": url}))).await;
        feeds.push(feed["id"].as_i64().unwrap());
    }
    let (a, b) = (feeds[0], feeds[1]);
    let hits = |query: String| {
        let app = app.clone();
        async move {
            let (s, hits) = call(&app, "GET", &format!("/api/search?q=post{query}"), None).await;
            assert_eq!(s, StatusCode::OK, "{hits}");
            hits.as_array().unwrap().len()
        }
    };

    // No narrowing: the whole library, as before.
    assert_eq!(hits(String::new()).await, 5);
    assert_eq!(hits("&view=articles".into()).await, 5);
    assert_eq!(hits(format!("&feed_id={a}")).await, 3);
    assert_eq!(hits(format!("&feed_id={b}")).await, 2);
    assert_eq!(hits(format!("&feed_id={a}&limit=1")).await, 1);

    let (_, list) = call(
        &app,
        "POST",
        "/api/lists",
        Some(json!({"title": "A", "feed_ids": [a]})),
    )
    .await;
    assert_eq!(hits(format!("&list_id={}", list["id"])).await, 3);

    // Starred covers starred entries only.
    let (_, page) = call(&app, "GET", &format!("/api/entries?feed_id={b}"), None).await;
    let first = page["entries"][0]["id"].clone();
    call(
        &app,
        "POST",
        "/api/entries/state",
        Some(json!({"ids": [first], "starred": true})),
    )
    .await;
    assert_eq!(hits("&filter=starred".into()).await, 1);

    // Smart folders are evaluated by the rules engine.
    let (_, smart) = call(&app, "POST", "/api/smart-folders", Some(json!({"name": "Crabs", "query": {"conditions": {"any": [[{"field": "entry_title", "op": "contains", "value": "crabs"}]]}}}))).await;
    let sid = smart["id"].as_i64().unwrap();
    assert_eq!(hits(format!("&smart_id={sid}")).await, 2);
    let (_, none) = call(
        &app,
        "GET",
        &format!("/api/search?q=ferris&smart_id={sid}"),
        None,
    )
    .await;
    assert_eq!(none.as_array().unwrap().len(), 0);

    // Too long a search is refused.
    let long = "a".repeat(lumen_types::MAX_SEARCH_CHARS + 1);
    let (s, _) = call(&app, "GET", &format!("/api/search?q={long}"), None).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
}
