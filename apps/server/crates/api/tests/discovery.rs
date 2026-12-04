//! Discovery tools against a real database and mock sites: feed previews,
//! OPML previews with an include list and downloads, export options, the
//! RSSHub route catalogue and page to feed.

use std::sync::Arc;

use axum::{
    Router,
    body::Body,
    http::{Request, StatusCode, header},
};
use http_body_util::BodyExt;
use lumen_api::{ApiConfig, AppState, events::Events, router};
use lumen_core::{FetchSettings, Fetcher, Guard, PrivateNetworks, RsshubSettings, opml};
use lumen_store::Store;
use serde_json::{Value, json};
use tokio::sync::Notify;
use tower::ServiceExt;
use wiremock::{
    Mock, MockServer, ResponseTemplate,
    matchers::{method, path, query_param},
};

struct Client {
    app: Router,
    store: Store,
}

struct Reply {
    status: StatusCode,
    body: Value,
    text: String,
}

const RSS: &str = r#"<?xml version="1.0"?>
<rss version="2.0"><channel>
  <title>Mock News</title><link>https://news.example/</link>
  <description>All the news.</description>
  <item><guid>3</guid><title>Third</title><link>https://news.example/3</link><pubDate>Wed, 15 Jan 2025 10:00:00 GMT</pubDate></item>
  <item><guid>2</guid><title>Second</title><link>https://news.example/2</link><pubDate>Wed, 08 Jan 2025 10:00:00 GMT</pubDate></item>
  <item><guid>1</guid><title>First</title><link>https://news.example/1</link><pubDate>Wed, 01 Jan 2025 10:00:00 GMT</pubDate></item>
</channel></rss>"#;

const PAGE: &str = r#"<!doctype html><html><head><title>Town notices</title></head><body>
<div class="notice"><h2><a href="/n/1">Road works</a></h2><time datetime="2026-11-20T09:00:00Z">20 Nov</time><div class="text"><p>Main street <script>x()</script>closed.</p></div></div>
<div class="notice"><h2><a href="/n/2">Market day</a></h2><time datetime="2026-11-21T09:00:00Z">21 Nov</time></div>
</body></html>"#;

impl Client {
    /// The guard blocks private networks except the `127.0.0.1` literal, so
    /// tests reach wiremock and nothing else local.
    fn new(pool: sqlx::PgPool, rsshub: Option<String>) -> Self {
        let store = Store::from_pool(pool);
        let guard = Guard::new(PrivateNetworks::Block, ["127.0.0.1"]);
        let fetcher = Fetcher::new(&FetchSettings::default(), guard.clone()).unwrap();
        let config = ApiConfig {
            rsshub: rsshub.map(|url| RsshubSettings {
                url,
                key: Some("k".into()),
                fallbacks: vec![],
            }),
            ..Default::default()
        };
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
            text: String::from_utf8_lossy(&bytes).into_owned(),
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

    async fn subs(&self, who: &str) -> Vec<Value> {
        self.send("GET", "/api/v1/library", who, None).await.body["subscriptions"]
            .as_array()
            .unwrap()
            .clone()
    }
}

async fn feed_server() -> MockServer {
    let server = MockServer::start().await;
    Mock::given(path("/feed.xml"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "application/rss+xml")
                .set_body_string(RSS),
        )
        .mount(&server)
        .await;
    server
}

#[sqlx::test(migrator = "lumen_store::MIGRATOR")]
async fn preview_shows_the_feed_and_stores_nothing(pool: sqlx::PgPool) {
    let c = Client::new(pool, None);
    let me = c.signup("myself").await;
    let server = feed_server().await;
    let url = format!("{}/feed.xml", server.uri());

    let r = c
        .send(
            "POST",
            "/api/v1/discover/preview",
            &me,
            Some(json!({"url": url})),
        )
        .await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
    assert_eq!(r.body["url"], url);
    assert_eq!(r.body["title"], "Mock News");
    assert_eq!(r.body["description"], "All the news.");
    assert_eq!(r.body["entry_count"], 3);
    assert_eq!(r.body["updates_per_week"], 1.0);
    assert_eq!(r.body["suggested_view"], 0);
    assert_eq!(r.body["recent"][0]["title"], "Third");
    assert_eq!(r.body["subscribed_feed_id"], Value::Null);
    assert!(
        c.store.feed_by_url(&url).await.unwrap().is_none(),
        "a preview stores nothing"
    );

    // Following it, with a name and hidden.
    let r = c
        .send(
            "POST",
            "/api/v1/subscriptions",
            &me,
            Some(json!({"url": url, "title": "Mine", "hidden": true})),
        )
        .await;
    assert_eq!(r.status, StatusCode::CREATED, "{:?}", r.body);
    assert_eq!(r.body["title"], "Mine");
    assert_eq!(r.body["hidden"], true);
    let feed_id = r.body["feed_id"].clone();

    // A hidden feed doesn't show as followed while hidden feeds are locked.
    let r = c
        .send(
            "POST",
            "/api/v1/discover/preview",
            &me,
            Some(json!({"url": url})),
        )
        .await;
    assert_eq!(r.body["subscribed_feed_id"], Value::Null);
    let r = c
        .send(
            "POST",
            "/api/v1/account/hidden/unlock",
            &me,
            Some(json!({"password": "a long password"})),
        )
        .await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
    let r = c
        .send(
            "POST",
            "/api/v1/discover/preview",
            &me,
            Some(json!({"url": url})),
        )
        .await;
    assert_eq!(r.body["subscribed_feed_id"], feed_id);
}

#[sqlx::test(migrator = "lumen_store::MIGRATOR")]
async fn preview_goes_through_the_ssrf_guard_and_is_rate_limited(pool: sqlx::PgPool) {
    let c = Client::new(pool, None);
    let me = c.signup("myself").await;
    for target in [
        "http://localhost:9/feed",
        "http://10.0.0.1/feed",
        "http://169.254.169.254/latest/meta-data/",
        "http://[::1]/feed",
    ] {
        let r = c
            .send(
                "POST",
                "/api/v1/discover/preview",
                &me,
                Some(json!({"url": target})),
            )
            .await;
        assert_eq!(
            r.status,
            StatusCode::UNPROCESSABLE_ENTITY,
            "{target}: {:?}",
            r.body
        );
        assert_eq!(r.body["error"], "fetch_failed", "{target}");
    }
    // rsshub:// without an instance.
    let r = c
        .send(
            "POST",
            "/api/v1/discover/preview",
            &me,
            Some(json!({"url": "rsshub://github/issue/a/b"})),
        )
        .await;
    assert_eq!(r.body["error"], "rsshub_disabled");

    // 30 fetches a minute per account (4 used above).
    let mut limited = false;
    for _ in 0..30 {
        let r = c
            .send(
                "POST",
                "/api/v1/discover/preview",
                &me,
                Some(json!({"url": "http://10.0.0.1/feed"})),
            )
            .await;
        if r.status == StatusCode::TOO_MANY_REQUESTS {
            limited = true;
            break;
        }
    }
    assert!(limited, "previews are rate limited");
}

const OPML: &str = r#"<?xml version="1.0"?>
<opml version="2.0"><head><title>Mine</title></head><body>
  <outline text="Tech">
    <outline text="A" xmlUrl="https://a.example/feed"/>
    <outline text="Deep"><outline text="B" xmlUrl="https://b.example/feed"/></outline>
  </outline>
  <outline text="News">
    <outline text="C" xmlUrl="https://c.example/feed"/>
    <outline text="A again" xmlUrl="https://a.example/feed"/>
  </outline>
  <outline text="Hub" xmlUrl="rsshub://github/issue/a/b"/>
  <outline text="Old" xmlUrl="https://old.example/feed"/>
</body></opml>"#;

#[sqlx::test(migrator = "lumen_store::MIGRATOR")]
async fn opml_preview_marks_feeds_and_imports_only_the_chosen(pool: sqlx::PgPool) {
    let c = Client::new(pool, None);
    let me = c.signup("myself").await;
    let r = c
        .send(
            "POST",
            "/api/v1/subscriptions",
            &me,
            Some(json!({"url": "https://old.example/feed"})),
        )
        .await;
    assert_eq!(r.status, StatusCode::CREATED);

    let r = c
        .send(
            "POST",
            "/api/v1/opml/preview",
            &me,
            Some(json!({"opml": OPML})),
        )
        .await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
    assert_eq!(r.body["title"], "Mine");
    assert_eq!(r.body["opml"], OPML);
    let folders: Vec<(String, Value)> = r.body["folders"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| (f["name"].as_str().unwrap().to_owned(), f["parent"].clone()))
        .collect();
    assert_eq!(
        folders,
        vec![
            ("Tech".to_owned(), Value::Null),
            ("Deep".to_owned(), json!(0)),
            ("News".to_owned(), Value::Null),
        ]
    );
    let feeds: Vec<(String, String, Value)> = r.body["feeds"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| {
            (
                f["url"].as_str().unwrap().to_owned(),
                f["status"].as_str().unwrap().to_owned(),
                f["folder"].clone(),
            )
        })
        .collect();
    assert_eq!(
        feeds,
        vec![
            ("https://a.example/feed".into(), "new".into(), json!(0)),
            ("https://b.example/feed".into(), "new".into(), json!(1)),
            ("https://c.example/feed".into(), "new".into(), json!(2)),
            (
                "https://a.example/feed".into(),
                "duplicate".into(),
                json!(2)
            ),
            (
                "rsshub://github/issue/a/b".into(),
                "invalid".into(),
                Value::Null
            ),
            (
                "https://old.example/feed".into(),
                "subscribed".into(),
                Value::Null
            ),
        ]
    );
    assert_eq!(r.body["new_count"], 3);
    assert!(
        r.body["feeds"][4]["reason"]
            .as_str()
            .unwrap()
            .contains("RSSHub")
    );

    // Import only B (inside Tech › Deep).
    let r = c
        .send(
            "POST",
            "/api/v1/opml/import",
            &me,
            Some(json!({"opml": OPML, "include": ["https://b.example/feed"]})),
        )
        .await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
    assert_eq!(r.body["added"], 1);
    let library = c.send("GET", "/api/v1/library", &me, None).await.body;
    let names: Vec<&str> = library["folders"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["name"].as_str().unwrap())
        .collect();
    assert_eq!(names.len(), 2, "only Tech and Deep: {names:?}");
    assert!(names.contains(&"Tech") && names.contains(&"Deep"));
    let urls: Vec<String> = c
        .subs(&me)
        .await
        .iter()
        .map(|s| s["url"].as_str().unwrap().to_owned())
        .collect();
    assert!(urls.contains(&"https://b.example/feed".to_owned()));
    assert!(!urls.contains(&"https://a.example/feed".to_owned()));

    // A feed listed twice is imported from its first folder only.
    let r = c
        .send(
            "POST",
            "/api/v1/opml/import",
            &me,
            Some(json!({"opml": OPML, "include": ["https://a.example/feed"]})),
        )
        .await;
    assert_eq!(r.body["added"], 1, "{:?}", r.body);
    let library = c.send("GET", "/api/v1/library", &me, None).await.body;
    assert!(
        !library["folders"]
            .as_array()
            .unwrap()
            .iter()
            .any(|f| f["name"] == "News"),
        "News only held the duplicate"
    );

    // Neither or both, and broken files.
    let r = c
        .send("POST", "/api/v1/opml/preview", &me, Some(json!({})))
        .await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    let r = c
        .send(
            "POST",
            "/api/v1/opml/import",
            &me,
            Some(json!({"opml": "<html>"})),
        )
        .await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
}

/// A folder name the store wouldn't take as it is (too long) is shortened,
/// not a reason to stop the import halfway through.
#[sqlx::test(migrator = "lumen_store::MIGRATOR")]
async fn opml_import_takes_folder_names_the_store_would_refuse(pool: sqlx::PgPool) {
    let c = Client::new(pool, None);
    let me = c.signup("myself").await;
    let long = "N".repeat(300);
    let file = format!(
        r#"<opml version="2.0"><body>
          <outline text="First" xmlUrl="https://first.example/feed"/>
          <outline text="{long}"><outline text="A" xmlUrl="https://a.example/feed"/></outline>
          <outline text="Last" xmlUrl="https://last.example/feed"/>
        </body></opml>"#
    );
    let r = c
        .send(
            "POST",
            "/api/v1/opml/import",
            &me,
            Some(json!({ "opml": file })),
        )
        .await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
    assert_eq!(r.body["added"], 3, "{:?}", r.body);
    let library = c.send("GET", "/api/v1/library", &me, None).await.body;
    let folders = library["folders"].as_array().unwrap();
    assert_eq!(folders.len(), 1);
    assert_eq!(folders[0]["name"], "N".repeat(200));
}

/// A plain import (`POST /opml`) makes the file's folders in its order and
/// puts a feed listed twice where it is first, as the preview says.
#[sqlx::test(migrator = "lumen_store::MIGRATOR")]
async fn opml_import_follows_the_files_order(pool: sqlx::PgPool) {
    let c = Client::new(pool, None);
    let me = c.signup("myself").await;
    let req = Request::builder()
        .method("POST")
        .uri("/api/v1/opml")
        .header("sec-fetch-site", "same-origin")
        .header(header::COOKIE, &me)
        .header(header::CONTENT_TYPE, "text/x-opml")
        .body(Body::from(OPML))
        .unwrap();
    let resp = c.app.clone().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let library = c.send("GET", "/api/v1/library", &me, None).await.body;
    let mut folders: Vec<(f64, String, i64)> = library["folders"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| {
            (
                f["sort_order"].as_f64().unwrap(),
                f["name"].as_str().unwrap().to_owned(),
                f["id"].as_i64().unwrap(),
            )
        })
        .collect();
    folders.sort_by(|a, b| a.0.total_cmp(&b.0));
    let names: Vec<&str> = folders.iter().map(|(_, n, _)| n.as_str()).collect();
    assert_eq!(names, vec!["Tech", "Deep", "News"]);
    let a = c
        .subs(&me)
        .await
        .into_iter()
        .find(|s| s["url"] == "https://a.example/feed")
        .unwrap();
    assert_eq!(
        a["folder_id"], folders[0].2,
        "A is in Tech, where it is first"
    );
}

/// `feed:` addresses, typed or pasted, are followed as the web address
/// they wrap.
#[sqlx::test(migrator = "lumen_store::MIGRATOR")]
async fn feed_scheme_addresses_are_followed(pool: sqlx::PgPool) {
    let c = Client::new(pool, None);
    let me = c.signup("myself").await;
    for (typed, stored) in [
        ("feed://one.example/rss", "https://one.example/rss"),
        ("feed:https://two.example/rss", "https://two.example/rss"),
        (" feed:http://three.example/rss", "http://three.example/rss"),
    ] {
        let r = c
            .send(
                "POST",
                "/api/v1/subscriptions",
                &me,
                Some(json!({ "url": typed })),
            )
            .await;
        assert_eq!(r.status, StatusCode::CREATED, "{typed}: {:?}", r.body);
        assert_eq!(r.body["url"], stored, "{typed}");
    }
    // In an OPML file too (exports of some readers).
    let file = r#"<opml version="2.0"><body>
          <outline text="Four" xmlUrl="feed://four.example/rss"/>
        </body></opml>"#;
    let r = c
        .send(
            "POST",
            "/api/v1/opml/import",
            &me,
            Some(json!({ "opml": file })),
        )
        .await;
    assert_eq!(r.body["added"], 1, "{:?}", r.body);
    let urls: Vec<Value> = c.subs(&me).await.iter().map(|s| s["url"].clone()).collect();
    assert!(
        urls.contains(&json!("https://four.example/rss")),
        "{urls:?}"
    );
}

/// An imported feed is named after its outline until its first fetch
/// names it (lu-12n), not listed by its address; a feed that already has a
/// name keeps it.
#[sqlx::test(migrator = "lumen_store::MIGRATOR")]
async fn opml_import_names_feeds_after_their_outlines(pool: sqlx::PgPool) {
    let c = Client::new(pool, None);
    let me = c.signup("myself").await;
    let named = c
        .store
        .upsert_feed("https://named.example/feed")
        .await
        .unwrap();
    c.store
        .record_feed_title(named.id, Some("Its own name"), None)
        .await
        .unwrap();
    let file = r#"<opml version="2.0"><body>
          <outline text="Daily  " xmlUrl="https://daily.example/feed"/>
          <outline text="Renamed" xmlUrl="https://named.example/feed"/>
          <outline text="https://bare.example/feed" xmlUrl="https://bare.example/feed"/>
          <outline xmlUrl="https://untitled.example/feed"/>
        </body></opml>"#;
    let r = c
        .send(
            "POST",
            "/api/v1/opml/import",
            &me,
            Some(json!({ "opml": file })),
        )
        .await;
    assert_eq!(r.body["added"], 4, "{:?}", r.body);
    let titles: std::collections::HashMap<String, (String, Value)> = c
        .subs(&me)
        .await
        .iter()
        .map(|s| {
            (
                s["url"].as_str().unwrap().to_owned(),
                (
                    s["title"].as_str().unwrap().to_owned(),
                    s["custom_title"].clone(),
                ),
            )
        })
        .collect();
    let title = |u: &str| titles[u].0.as_str();
    assert_eq!(title("https://daily.example/feed"), "Daily");
    assert_eq!(title("https://named.example/feed"), "Its own name");
    assert_eq!(
        title("https://bare.example/feed"),
        "https://bare.example/feed"
    );
    assert_eq!(
        title("https://untitled.example/feed"),
        "https://untitled.example/feed"
    );
    // The subscriptions keep no name of their own: the feed's takes over.
    assert!(titles.values().all(|(_, custom)| custom.is_null()));
    let daily = c
        .store
        .feed_by_url("https://daily.example/feed")
        .await
        .unwrap()
        .unwrap();
    c.store
        .record_feed_title(daily.id, Some("The Daily"), None)
        .await
        .unwrap();
    let after: Vec<String> = c
        .subs(&me)
        .await
        .iter()
        .filter(|s| s["url"] == "https://daily.example/feed")
        .map(|s| s["title"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(after, vec!["The Daily"]);
}

#[sqlx::test(migrator = "lumen_store::MIGRATOR")]
async fn opml_from_an_address_is_capped(pool: sqlx::PgPool) {
    let c = Client::new(pool, None);
    let me = c.signup("myself").await;
    let server = MockServer::start().await;
    Mock::given(path("/subs.opml"))
        .respond_with(ResponseTemplate::new(200).set_body_string(OPML))
        .mount(&server)
        .await;
    Mock::given(path("/huge.opml"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_string(format!("<opml>{}</opml>", " ".repeat(6 * 1024 * 1024))),
        )
        .mount(&server)
        .await;
    Mock::given(path("/page"))
        .respond_with(ResponseTemplate::new(200).set_body_string("<html></html>"))
        .mount(&server)
        .await;

    let r = c
        .send(
            "POST",
            "/api/v1/opml/preview",
            &me,
            Some(json!({"url": format!("{}/subs.opml", server.uri())})),
        )
        .await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
    assert_eq!(r.body["feeds"].as_array().unwrap().len(), 6);
    assert_eq!(r.body["opml"], OPML);

    let r = c
        .send(
            "POST",
            "/api/v1/opml/preview",
            &me,
            Some(json!({"url": format!("{}/huge.opml", server.uri())})),
        )
        .await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(
        r.body["message"].as_str().unwrap().contains("5 MB"),
        "{:?}",
        r.body
    );
    let r = c
        .send(
            "POST",
            "/api/v1/opml/preview",
            &me,
            Some(json!({"url": format!("{}/page", server.uri())})),
        )
        .await;
    assert!(
        r.body["message"]
            .as_str()
            .unwrap()
            .contains("doesn't serve an OPML file")
    );
    let r = c
        .send(
            "POST",
            "/api/v1/opml/preview",
            &me,
            Some(json!({"url": "http://10.0.0.1/a.opml"})),
        )
        .await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
}

#[sqlx::test(migrator = "lumen_store::MIGRATOR")]
async fn export_options(pool: sqlx::PgPool) {
    let c = Client::new(pool, Some("https://hub.example".into()));
    let me = c.signup("myself").await;
    let folder = c
        .send(
            "POST",
            "/api/v1/folders",
            &me,
            Some(json!({"name": "Code"})),
        )
        .await
        .body["id"]
        .as_i64()
        .unwrap();
    for (url, folder_id) in [
        ("rsshub://github/issue/a/b", Some(folder)),
        ("https://top.example/feed", None),
    ] {
        let r = c
            .send(
                "POST",
                "/api/v1/subscriptions",
                &me,
                Some(json!({"url": url, "folder_id": folder_id})),
            )
            .await;
        assert_eq!(r.status, StatusCode::CREATED, "{:?}", r.body);
    }
    // A page-to-feed feed is left out of every export.
    c.store
        .upsert_scrape_feed(
            "scrape://x",
            "https://p.example/",
            &json!({"item": "li"}),
            "p",
        )
        .await
        .unwrap();

    let export = |q: &'static str| {
        let c = &c;
        let me = me.clone();
        async move {
            let r = c.send("GET", &format!("/api/v1/opml{q}"), &me, None).await;
            assert_eq!(r.status, StatusCode::OK, "{q}");
            opml::parse(&r.text).unwrap()
        }
    };
    let doc = export("").await;
    assert_eq!(doc.feed_count(), 2);
    assert!(matches!(&doc.root[0], opml::OpmlNode::Folder { name, .. } if name == "Code"));
    assert_eq!(
        doc.feeds()[0].xml_url,
        "https://hub.example/github/issue/a/b",
        "full URLs by default, without the key"
    );
    let doc = export("?rsshub=route").await;
    assert_eq!(doc.feeds()[0].xml_url, "rsshub://github/issue/a/b");
    let doc = export("?layout=flat").await;
    assert!(
        doc.root
            .iter()
            .all(|n| matches!(n, opml::OpmlNode::Feed(_)))
    );
    let doc = export("?layout=views").await;
    assert!(matches!(&doc.root[0], opml::OpmlNode::Folder { name, .. } if name == "Articles"));
    let r = c
        .send("GET", &format!("/api/v1/opml?folder={folder}"), &me, None)
        .await;
    let doc = opml::parse(&r.text).unwrap();
    assert_eq!(doc.feed_count(), 1);
    assert_eq!(doc.title.as_deref(), Some("Code"));
    let r = c.send("GET", "/api/v1/opml?folder=999999", &me, None).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
}

#[sqlx::test(migrator = "lumen_store::MIGRATOR")]
async fn rsshub_catalogue_is_searched_and_cached(pool: sqlx::PgPool) {
    let hub = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/namespace"))
        .and(query_param("key", "k"))
        .respond_with(ResponseTemplate::new(200).set_body_string(
            r#"{"github": {"name": "GitHub", "url": "github.com", "lang": "en", "categories": ["programming"], "routes": {
                "/issue/:user/:repo/:state?": {"path": "/issue/:user/:repo/:state?", "name": "Repo Issues",
                    "parameters": {"user": "GitHub username", "state": {"description": "the state", "default": "open",
                        "options": [{"value": "open", "label": "Open"}, {"value": "closed", "label": "Closed"}]}}},
                "/trending/:since": {"path": "/trending/:since", "name": "Trending"}}},
               "bilibili": {"name": "Bilibili", "lang": "zh-CN", "categories": ["social-media"], "routes": {
                "/user/video/:uid": {"path": "/user/video/:uid", "name": "Videos"}}}}"#,
        ))
        .expect(1)
        .mount(&hub)
        .await;
    let c = Client::new(pool, Some(hub.uri()));
    let me = c.signup("myself").await;

    let r = c.send("GET", "/api/v1/rsshub/routes", &me, None).await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
    assert_eq!(r.body["total"], 3);
    assert_eq!(r.body["categories"][0]["name"], "programming");
    assert_eq!(r.body["categories"][0]["count"], 2);

    // Served from the cache (the mock expects one download).
    let r = c
        .send("GET", "/api/v1/rsshub/routes?q=github%20issue", &me, None)
        .await;
    assert_eq!(r.body["total"], 1);
    let route = &r.body["routes"][0];
    assert_eq!(route["path"], "/github/issue/:user/:repo/:state?");
    assert_eq!(route["params"][2]["options"][1]["value"], "closed");
    assert_eq!(route["params"][2]["required"], false);
    let r = c
        .send("GET", "/api/v1/rsshub/routes?lang=zh&limit=1", &me, None)
        .await;
    assert_eq!(r.body["routes"][0]["namespace"], "bilibili");
    let r = c
        .send(
            "GET",
            "/api/v1/rsshub/routes?category=social-media",
            &me,
            None,
        )
        .await;
    assert_eq!(r.body["total"], 1);
}

#[sqlx::test(migrator = "lumen_store::MIGRATOR")]
async fn rsshub_catalogue_needs_an_instance(pool: sqlx::PgPool) {
    let c = Client::new(pool, None);
    let me = c.signup("myself").await;
    let r = c.send("GET", "/api/v1/rsshub/routes", &me, None).await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(r.body["error"], "rsshub_disabled");
}

#[sqlx::test(migrator = "lumen_store::MIGRATOR")]
async fn page_to_feed_preview_and_follow(pool: sqlx::PgPool) {
    let c = Client::new(pool, None);
    let (me, other) = c.two_users().await;
    let server = MockServer::start().await;
    Mock::given(path("/notices"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "text/html; charset=utf-8")
                .set_body_string(PAGE),
        )
        .mount(&server)
        .await;
    let page = format!("{}/notices", server.uri());
    let config = json!({"item": ".notice", "title": "h2", "link": "h2 a", "date": "time",
        "date_attr": "datetime", "content": ".text"});

    let r = c
        .send(
            "POST",
            "/api/v1/scrape/preview",
            &me,
            Some(json!({"url": page, "config": config})),
        )
        .await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
    assert_eq!(r.body["title"], "Town notices");
    assert_eq!(r.body["total"], 2);
    assert_eq!(r.body["items"][0]["title"], "Road works");
    assert_eq!(r.body["items"][0]["url"], format!("{}/n/1", server.uri()));
    assert_eq!(r.body["items"][1]["published_at"], "2026-11-21T09:00:00Z");

    // Bad selectors, no match, and addresses that aren't web pages.
    for (body, code) in [
        (json!({"url": page, "config": {"item": "div["}}), "invalid"),
        (
            json!({"url": page, "config": {"item": "article"}}),
            "no_items",
        ),
        (json!({"url": "rsshub://a/b", "config": config}), "invalid"),
        (
            json!({"url": "http://10.0.0.1/", "config": config}),
            "fetch_failed",
        ),
    ] {
        let r = c
            .send("POST", "/api/v1/scrape/preview", &me, Some(body.clone()))
            .await;
        assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
        assert_eq!(r.body["error"], code, "{body}: {:?}", r.body);
    }

    // Following it: a shared feed for the same page and selectors.
    let r = c
        .send(
            "POST",
            "/api/v1/scrape/subscribe",
            &me,
            Some(json!({"url": page, "config": config, "view_type": 1})),
        )
        .await;
    assert_eq!(r.status, StatusCode::CREATED, "{:?}", r.body);
    let mine = r.body.clone();
    assert!(mine["url"].as_str().unwrap().starts_with("scrape://"));
    assert_eq!(mine["view_type"], 1);
    let r = c
        .send(
            "POST",
            "/api/v1/scrape/subscribe",
            &me,
            Some(json!({"url": page, "config": config})),
        )
        .await;
    assert_eq!(r.status, StatusCode::CONFLICT);
    let mut spaced = config.clone();
    spaced["item"] = json!("  .notice ");
    let r = c
        .send(
            "POST",
            "/api/v1/scrape/subscribe",
            &other,
            Some(json!({"url": page, "config": spaced, "title": "Notices"})),
        )
        .await;
    assert_eq!(r.status, StatusCode::CREATED, "{:?}", r.body);
    assert_eq!(r.body["feed_id"], mine["feed_id"]);
    assert_eq!(r.body["title"], "Notices");
    let mut changed = config.clone();
    changed["title"] = json!("h2 a");
    let r = c
        .send(
            "POST",
            "/api/v1/scrape/subscribe",
            &other,
            Some(json!({"url": page, "config": changed})),
        )
        .await;
    assert_eq!(r.status, StatusCode::CREATED);
    assert_ne!(r.body["feed_id"], mine["feed_id"]);
    let feed = c
        .store
        .feed(mine["feed_id"].as_i64().unwrap())
        .await
        .unwrap();
    let (stored_page, _) = c.store.feed_scrape(feed.id).await.unwrap().unwrap();
    assert_eq!(stored_page, page);

    // scrape:// addresses can't be followed directly…
    let r = c
        .send(
            "POST",
            "/api/v1/subscriptions",
            &other,
            Some(json!({"url": mine["url"]})),
        )
        .await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    // …but unsubscribe can be undone.
    let id = mine["id"].as_i64().unwrap();
    let r = c
        .send("DELETE", &format!("/api/v1/subscriptions/{id}"), &me, None)
        .await;
    assert_eq!(r.status, StatusCode::NO_CONTENT);
    let r = c
        .send(
            "POST",
            "/api/v1/subscriptions/restore",
            &me,
            Some(json!({"subscriptions": [{"url": mine["url"], "view_type": 0}]})),
        )
        .await;
    assert_eq!(r.status, StatusCode::CREATED, "{:?}", r.body);
    assert_eq!(r.body[0]["feed_id"], mine["feed_id"]);
    let r = c
        .send(
            "POST",
            "/api/v1/subscriptions/restore",
            &me,
            Some(json!({"subscriptions": [{"url": "scrape://nope", "view_type": 0}]})),
        )
        .await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
}

#[sqlx::test(migrator = "lumen_store::MIGRATOR")]
async fn rsshub_settings_saved_by_an_admin_apply_to_discovery(pool: sqlx::PgPool) {
    let catalogue = |name: &'static str| {
        ResponseTemplate::new(200).set_body_string(format!(
            r#"{{"{name}": {{"name": "{name}", "routes": {{"/a": {{"path": "/a", "name": "A"}}}}}}}}"#
        ))
    };
    let first = MockServer::start().await;
    Mock::given(path("/api/namespace"))
        .respond_with(catalogue("first"))
        .mount(&first)
        .await;
    let second = MockServer::start().await;
    Mock::given(path("/api/namespace"))
        .respond_with(catalogue("second"))
        .mount(&second)
        .await;
    // The new primary fails; its fallback serves the route.
    Mock::given(path("/x/feed"))
        .respond_with(ResponseTemplate::new(503))
        .mount(&second)
        .await;
    let fallback = feed_server().await;
    Mock::given(path("/x/feed"))
        .respond_with(ResponseTemplate::new(200).set_body_string(RSS))
        .mount(&fallback)
        .await;

    // No instance in the environment: discovery says so.
    let c = Client::new(pool, None);
    let admin = c.signup("owner").await;
    let r = c.send("GET", "/api/v1/rsshub/routes", &admin, None).await;
    assert_eq!(r.body["error"], "rsshub_disabled");

    let save = |url: String, fallbacks: Value| {
        let c = &c;
        let admin = admin.clone();
        async move {
            let r = c
                .send(
                    "PUT",
                    "/api/v1/admin/settings/fetch",
                    &admin,
                    Some(json!({"rsshub": {"url": url, "fallbacks": fallbacks}})),
                )
                .await;
            assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
        }
    };
    save(first.uri(), json!([])).await;
    let r = c.send("GET", "/api/v1/rsshub/routes", &admin, None).await;
    assert_eq!(r.body["routes"][0]["namespace"], "first", "{:?}", r.body);

    // Another instance: the cache follows it.
    save(second.uri(), json!([{"url": fallback.uri()}])).await;
    let r = c.send("GET", "/api/v1/rsshub/routes", &admin, None).await;
    assert_eq!(r.body["routes"][0]["namespace"], "second", "{:?}", r.body);
    let r = c
        .send(
            "POST",
            "/api/v1/discover/preview",
            &admin,
            Some(json!({"url": "rsshub://x/feed"})),
        )
        .await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
    assert_eq!(r.body["url"], "rsshub://x/feed");
    assert_eq!(r.body["title"], "Mock News");
}

/// An address pasted from an RSSHub instance is followed as its route
/// (lu-1z4), so the configured instance (and its fallbacks) serve it; the
/// route's query stays, a key in the address doesn't.
#[sqlx::test(migrator = "lumen_store::MIGRATOR")]
async fn rsshub_instance_addresses_are_followed_as_routes(pool: sqlx::PgPool) {
    let hub = MockServer::start().await;
    Mock::given(path("/hub/picnob.info/user/someone"))
        .and(query_param("limit", "5"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "application/rss+xml")
                .set_body_string(RSS),
        )
        .mount(&hub)
        .await;
    let pasted = format!(
        "{}/hub/picnob.info/user/someone?limit=5&key=mine",
        hub.uri()
    );

    // No instance: the address is fetched as it is.
    let c = Client::new(pool, None);
    let me = c.signup("hub_user").await;
    let r = c
        .send(
            "POST",
            "/api/v1/discover/preview",
            &me,
            Some(json!({"url": pasted})),
        )
        .await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
    assert_eq!(r.body["url"], pasted);

    // The admin sets an instance up (mounted under a path).
    let instance = json!({"url": format!("{}/hub/", hub.uri()), "key": "k", "fallbacks": []});
    let r = c
        .send(
            "PUT",
            "/api/v1/admin/settings/fetch",
            &me,
            Some(json!({ "rsshub": instance })),
        )
        .await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
    let r = c
        .send(
            "POST",
            "/api/v1/discover",
            &me,
            Some(json!({"input": pasted})),
        )
        .await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
    assert_eq!(
        r.body[0]["url"],
        "rsshub://picnob.info/user/someone?limit=5"
    );
    let r = c
        .send(
            "POST",
            "/api/v1/discover/preview",
            &me,
            Some(json!({"url": pasted})),
        )
        .await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
    assert_eq!(r.body["url"], "rsshub://picnob.info/user/someone?limit=5");
    assert_eq!(r.body["title"], "Mock News");
    let r = c
        .send(
            "POST",
            "/api/v1/subscriptions",
            &me,
            Some(json!({"url": pasted})),
        )
        .await;
    assert_eq!(r.status, StatusCode::CREATED, "{:?}", r.body);
    assert_eq!(
        c.subs(&me).await[0]["url"],
        "rsshub://picnob.info/user/someone?limit=5"
    );
    // The instance was asked with its own key, not the pasted one.
    let keys: Vec<String> = hub
        .received_requests()
        .await
        .unwrap()
        .iter()
        .filter_map(|r| r.url.query_pairs().find(|(k, _)| k == "key"))
        .map(|(_, v)| v.into_owned())
        .collect();
    assert!(keys.iter().any(|k| k == "k"), "{keys:?}");
}
