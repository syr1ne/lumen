//! Drives the CLI's command functions against the real API served over TCP
//! (in-memory SQLite, a mock upstream feed, no outside network).

use lumen_cli::{
    cli::MarkAction,
    client::{Client, NOT_SIGNED_IN},
    commands::{self, App},
    config,
};
use lumen_core::Engine;
use lumen_db::Db;
use serde_json::Value;
use wiremock::{Mock, MockServer, ResponseTemplate, matchers::path};

fn rss(n: usize) -> String {
    let items: String = (0..n)
        .map(|i| {
            format!(
                "<item><guid>g{i}</guid><title>Post {i} about ferris</title>\
                 <link>https://s.test/{i}</link><description>&lt;p&gt;Body {i}&lt;/p&gt;</description>\
                 <pubDate>Mon, 0{} Jan 2025 10:00:00 GMT</pubDate></item>",
                i % 9 + 1
            )
        })
        .collect();
    format!(
        r#"<?xml version="1.0"?><rss version="2.0"><channel><title>Upstream</title><link>https://s.test/</link><description>d</description>{items}</channel></rss>"#
    )
}

/// Serve the API on 127.0.0.1:<random>; returns the base URL and engine.
async fn serve() -> (String, Engine) {
    // Mock upstreams run on 127.0.0.1.
    lumen_core::net::set_block_private(Some(false));
    let engine = Engine::new(Db::open_in_memory().await.unwrap())
        .await
        .unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let app = lumen_api::router(engine.clone());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (format!("http://{addr}"), engine)
}

async fn token_for(engine: &Engine) -> String {
    let user = engine
        .db()
        .create_user("test@example.com", "Test", "x", true)
        .await
        .unwrap();
    let (token, _) = engine
        .issue_token(user.id, lumen_types::TokenKind::Token, "tests", None)
        .await
        .unwrap();
    token
}

fn text(buf: &[u8]) -> String {
    String::from_utf8(buf.to_vec()).unwrap()
}

#[tokio::test]
async fn status_subscribe_entries_mark() {
    let upstream = MockServer::start().await;
    Mock::given(path("/rss"))
        .respond_with(ResponseTemplate::new(200).set_body_string(rss(3)))
        .mount(&upstream)
        .await;
    let (server, engine) = serve().await;
    let token = token_for(&engine).await;
    let app = App {
        client: Client::new(&server, Some(token)).unwrap(),
        json: false,
    };
    let json_app = App {
        client: app.client.clone(),
        json: true,
    };

    // status
    let mut out = vec![];
    app.status(&mut out).await.unwrap();
    let s = text(&out);
    assert!(s.contains(&format!("Server:  {server}")), "{s}");
    assert!(s.contains("Version: 0.1.0"), "{s}");
    assert!(
        s.contains("User:    Test <test@example.com> (admin)"),
        "{s}"
    );
    assert!(s.contains("Unread:  0"), "{s}");

    // subscribe
    let mut out = vec![];
    let feed = app
        .subscribe(
            &format!("{}/rss", upstream.uri()),
            None,
            None,
            None,
            &mut out,
        )
        .await
        .unwrap();
    assert_eq!(
        text(&out),
        format!("Subscribed to Upstream (feed #{}).\n", feed.id)
    );

    // Subscribing twice shows the API's message.
    let err = app
        .subscribe(
            &format!("{}/rss", upstream.uri()),
            None,
            None,
            None,
            &mut vec![],
        )
        .await
        .unwrap_err();
    assert!(!err.to_string().is_empty());
    assert_ne!(err.to_string(), NOT_SIGNED_IN);

    // feeds
    let mut out = vec![];
    app.feeds(&mut out).await.unwrap();
    let s = text(&out);
    assert!(s.starts_with("ID  UNREAD  VIEW"), "{s}");
    assert!(s.contains("Upstream"), "{s}");
    assert!(s.ends_with("\n3 unread\n"), "{s}");

    // entries (human, then JSON)
    let q = commands::entry_query(Some(feed.id), None, None, None, true, false, 10, None);
    let mut out = vec![];
    let page = app.entries(&q, &mut out).await.unwrap();
    assert_eq!(page.entries.len(), 3);
    let s = text(&out);
    assert_eq!(s.lines().count(), 4, "{s}");
    assert!(s.contains("Upstream"), "{s}");
    assert!(s.contains("Post 0 about ferris"), "{s}");

    let mut out = vec![];
    json_app.entries(&q, &mut out).await.unwrap();
    let v: Value = serde_json::from_slice(&out).unwrap();
    assert_eq!(v["entries"].as_array().unwrap().len(), 3);

    // read
    let id = page.entries[0].id;
    let mut out = vec![];
    app.read(id, false, &mut out).await.unwrap();
    let s = text(&out);
    assert!(s.contains("about ferris"), "{s}");
    assert!(s.contains("https://s.test/"), "{s}");
    assert!(s.contains("Upstream · "), "{s}");

    // mark read
    let ids: Vec<i64> = page.entries.iter().take(2).map(|e| e.id).collect();
    let mut out = vec![];
    let n = app.mark(MarkAction::Read, &ids, &mut out).await.unwrap();
    assert_eq!(n, 2);
    assert_eq!(text(&out), "Marked 2 entries as read.\n");

    let mut out = vec![];
    let page = app.entries(&q, &mut out).await.unwrap();
    assert_eq!(page.entries.len(), 1, "only one unread left");

    // star + search
    app.mark(MarkAction::Star, &[id], &mut vec![])
        .await
        .unwrap();
    let starred = commands::entry_query(None, None, None, None, false, true, 10, None);
    let page = app.entries(&starred, &mut vec![]).await.unwrap();
    assert_eq!(page.entries.iter().map(|e| e.id).collect::<Vec<_>>(), [id]);

    let mut out = vec![];
    app.search("ferris", None, &mut out).await.unwrap();
    let s = text(&out);
    assert!(s.starts_with("ID  DATE"), "{s}");
    assert_eq!(s.lines().count(), 4, "{s}");

    // status JSON reflects the new unread count
    let mut out = vec![];
    json_app.status(&mut out).await.unwrap();
    let v: Value = serde_json::from_slice(&out).unwrap();
    assert_eq!(v["total_unread"], 1);
    assert_eq!(v["user"]["email"], "test@example.com");

    // OPML round trip
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("subs.opml");
    app.opml_export(Some(&file), &mut vec![]).await.unwrap();
    let opml = std::fs::read_to_string(&file).unwrap();
    assert!(opml.contains(&upstream.uri()), "{opml}");
    let report = app.opml_import(&file, None, &mut vec![]).await.unwrap();
    assert_eq!((report.feeds_added, report.feeds_skipped), (0, 1));

    // refresh one feed (waits for the report) and everything (queued)
    let mut out = vec![];
    app.refresh(Some(feed.id), None, &mut out).await.unwrap();
    let s = text(&out);
    assert!(s.starts_with(&format!("Feed #{}: ", feed.id)), "{s}");
    let mut out = vec![];
    app.refresh(None, None, &mut out).await.unwrap();
    assert_eq!(text(&out), "Queued 1 feed for refresh.\n");

    // lists, unsubscribe
    let mut out = vec![];
    app.lists(&mut out).await.unwrap();
    assert_eq!(text(&out), "No lists.\n");
    let mut out = vec![];
    app.unsubscribe(feed.id, &mut out).await.unwrap();
    assert_eq!(
        text(&out),
        format!("Unsubscribed from feed #{}.\n", feed.id)
    );
}

#[tokio::test]
async fn errors_and_signed_out_status() {
    let (server, engine) = serve().await;
    token_for(&engine).await;

    // No token: status still works, other commands say to sign in.
    let app = App {
        client: Client::new(&server, None).unwrap(),
        json: false,
    };
    let mut out = vec![];
    app.status(&mut out).await.unwrap();
    assert!(text(&out).contains("not signed in"), "{}", text(&out));
    let err = app.feeds(&mut vec![]).await.unwrap_err();
    assert_eq!(err.to_string(), NOT_SIGNED_IN);

    // A bad token is the same.
    let app = App {
        client: Client::new(&server, Some("lmn_wrong".into())).unwrap(),
        json: false,
    };
    let err = app.feeds(&mut vec![]).await.unwrap_err();
    assert_eq!(err.to_string(), NOT_SIGNED_IN);

    // A missing entry is a 404 with the API's message.
    let token = engine
        .issue_token(1, lumen_types::TokenKind::Token, "t", None)
        .await
        .unwrap()
        .0;
    let app = App {
        client: Client::new(&server, Some(token)).unwrap(),
        json: false,
    };
    let err = app.read(999, false, &mut vec![]).await.unwrap_err();
    assert_eq!(err.to_string(), "not found");
}

#[tokio::test]
async fn login_stores_token_and_logout_revokes_it() {
    let (server, engine) = serve().await;
    engine
        .setup(&lumen_types::NewAccount {
            email: "me@example.com".into(),
            name: "Me".into(),
            password: "correct horse".into(),
        })
        .await
        .unwrap();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("lumen/cli.json");

    // Wrong password: the API's message, nothing saved.
    let err = commands::login(
        &server,
        "me@example.com",
        "nope",
        Some(&path),
        false,
        &mut vec![],
    )
    .await
    .unwrap_err();
    assert_ne!(err.to_string(), NOT_SIGNED_IN);
    assert!(!path.exists());

    let mut out = vec![];
    let cfg = commands::login(
        &server,
        "me@example.com",
        "correct horse",
        Some(&path),
        false,
        &mut out,
    )
    .await
    .unwrap();
    assert!(
        text(&out).starts_with(&format!("Signed in to {server} as Me <me@example.com>.")),
        "{}",
        text(&out)
    );
    assert_eq!(config::load(&path).unwrap(), Some(cfg.clone()));

    // The stored token works.
    let settings = config::resolve(None, &|_| None, Some(&cfg));
    let app = App {
        client: Client::new(&settings.server, settings.token.clone()).unwrap(),
        json: false,
    };
    let mut out = vec![];
    app.status(&mut out).await.unwrap();
    assert!(text(&out).contains("User:    Me <me@example.com>"));

    // Logout revokes it server-side and deletes the file.
    let mut out = vec![];
    commands::logout(Some(&path), &mut out).await.unwrap();
    assert_eq!(text(&out), format!("Signed out of {server}.\n"));
    assert!(!path.exists());
    let err = app.feeds(&mut vec![]).await.unwrap_err();
    assert_eq!(err.to_string(), NOT_SIGNED_IN);
}
