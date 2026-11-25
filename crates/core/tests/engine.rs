//! Engine tests against a local mock HTTP server (no internet).

use lumen_core::{Engine, SubscribeRequest, opml};
use lumen_db::{Db, entries::EntryQuery, folders::NewFolder};
use wiremock::{
    Mock, MockServer, ResponseTemplate,
    matchers::{header, method, path},
};

fn fixture(name: &str) -> String {
    std::fs::read_to_string(format!(
        "{}/tests/fixtures/{name}",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap()
}

fn rss(items: &[(&str, &str)]) -> String {
    let items: String = items
        .iter()
        .map(|(guid, title)| {
            format!("<item><guid>{guid}</guid><title>{title}</title><link>https://site.test/{guid}</link></item>")
        })
        .collect();
    format!(
        r#"<?xml version="1.0"?><rss version="2.0"><channel><title>Mock</title><link>https://site.test/</link><description>d</description>{items}</channel></rss>"#
    )
}

async fn engine() -> Engine {
    Engine::new(Db::open_in_memory().await.unwrap())
        .await
        .unwrap()
}

#[tokio::test]
async fn subscribe_then_conditional_refresh() {
    let server = MockServer::start().await;
    // Conditional request with the stored ETag → 304. Mounted first so it wins.
    Mock::given(method("GET"))
        .and(path("/feed.xml"))
        .and(header("if-none-match", "\"v1\""))
        .respond_with(ResponseTemplate::new(304))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/feed.xml"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "application/rss+xml")
                .insert_header("etag", "\"v1\"")
                .set_body_string(rss(&[("a", "A"), ("b", "B")])),
        )
        .mount(&server)
        .await;

    let e = engine().await;
    let folder = e
        .db()
        .create_folder(NewFolder {
            name: "News".into(),
            ..Default::default()
        })
        .await
        .unwrap();
    let mut events = e.subscribe_events();
    let feed = e
        .subscribe(SubscribeRequest {
            url: format!("{}/feed.xml", server.uri()),
            folder_id: Some(folder.id),
            ..Default::default()
        })
        .await
        .unwrap();
    assert_eq!(feed.title.as_deref(), Some("Mock"));
    assert_eq!(feed.folder_id, Some(folder.id));
    assert!(feed.next_check_at > lumen_db::now_ms());
    let page = e.db().list_entries(&EntryQuery::default()).await.unwrap();
    assert_eq!(page.entries.len(), 2);
    assert!(matches!(
        events.recv().await.unwrap(),
        lumen_core::Event::EntriesAdded { .. }
    ));

    let report = e
        .refresh_feed(&e.db().feed(feed.id).await.unwrap())
        .await
        .unwrap();
    assert!(report.not_modified, "{report:?}");
    assert_eq!(e.db().tree().await.unwrap().total_unread, 2);
}

#[tokio::test]
async fn refresh_errors_back_off_and_recover() {
    let server = MockServer::start().await;
    let e = engine().await;
    Mock::given(path("/f"))
        .respond_with(ResponseTemplate::new(200).set_body_string(rss(&[("1", "One")])))
        .up_to_n_times(1)
        .mount(&server)
        .await;
    let feed = e
        .subscribe(SubscribeRequest {
            url: format!("{}/f", server.uri()),
            ..Default::default()
        })
        .await
        .unwrap();

    server.reset().await;
    Mock::given(path("/f"))
        .respond_with(ResponseTemplate::new(503))
        .mount(&server)
        .await;
    for expected in 1..=3 {
        let r = e
            .refresh_feed(&e.db().feed(feed.id).await.unwrap())
            .await
            .unwrap();
        assert_eq!(r.error.as_deref(), Some("HTTP 503 Service Unavailable"));
        let f = e.db().feed(feed.id).await.unwrap();
        assert_eq!(f.error_count, expected);
    }
    assert_eq!(e.db().broken_feeds().await.unwrap().len(), 1);

    server.reset().await;
    Mock::given(path("/f"))
        .respond_with(
            ResponseTemplate::new(200).set_body_string(rss(&[("1", "One"), ("2", "Two")])),
        )
        .mount(&server)
        .await;
    let r = e
        .refresh_feed(&e.db().feed(feed.id).await.unwrap())
        .await
        .unwrap();
    assert_eq!((r.new_entries, r.error), (1, None));
    let f = e.db().feed(feed.id).await.unwrap();
    assert_eq!((f.error_count, f.last_error), (0, None));
}

#[tokio::test]
async fn scheduler_pass_refreshes_due_feeds_concurrently() {
    let server = MockServer::start().await;
    for i in 0..30 {
        Mock::given(path(format!("/feed/{i}")))
            .respond_with(
                ResponseTemplate::new(200).set_body_string(rss(&[(&format!("{i}-x"), "X")])),
            )
            .mount(&server)
            .await;
    }
    let e = engine().await;
    let opml_doc: String = format!(
        r#"<opml version="2.0"><body><outline text="All">{}</outline></body></opml>"#,
        (0..30)
            .map(|i| format!(
                r#"<outline xmlUrl="{}/feed/{i}" text="F{i}"/>"#,
                server.uri()
            ))
            .collect::<String>()
    );
    let rep = e.import_opml(&opml_doc, None).await.unwrap();
    assert_eq!((rep.folders_created, rep.feeds_added), (1, 30));
    let (feeds, new_entries) = e.refresh_due().await.unwrap();
    assert_eq!((feeds, new_entries), (30, 30));
    // Nothing is due any more.
    assert_eq!(e.refresh_due().await.unwrap(), (0, 0));
    assert_eq!(e.db().tree().await.unwrap().folders[0].unread, 30);
}

#[tokio::test]
async fn opml_round_trip_preserves_nesting() {
    let e = engine().await;
    let rep = e.import_opml(&fixture("nested.opml"), None).await.unwrap();
    assert_eq!(rep.feeds_added, 5);
    assert_eq!(rep.folders_created, 4); // Tech, Rust, WASM, Empty folder
    // Importing again skips duplicates and reuses folders.
    let again = e.import_opml(&fixture("nested.opml"), None).await.unwrap();
    assert_eq!(
        (
            again.feeds_added,
            again.feeds_skipped,
            again.folders_created
        ),
        (0, 5, 0)
    );

    let exported = e.export_opml().await.unwrap();
    let a = opml::parse(&fixture("nested.opml")).unwrap();
    let b = opml::parse(&exported).unwrap();
    assert_eq!(b.feed_count(), a.feed_count());

    // Re-import the export into a fresh DB and compare trees structurally.
    let e2 = engine().await;
    e2.import_opml(&exported, None).await.unwrap();
    let shape = |t: &lumen_db::Tree| {
        fn walk(n: &lumen_db::FolderNode, out: &mut Vec<String>, prefix: &str) {
            let p = format!("{prefix}/{}", n.folder.name);
            out.push(p.clone());
            for f in &n.feeds {
                out.push(format!("{p}:{}", f.feed.url));
            }
            for c in &n.children {
                walk(c, out, &p);
            }
        }
        let mut out = vec![];
        for n in &t.folders {
            walk(n, &mut out, "");
        }
        for f in &t.feeds {
            out.push(format!(":{}", f.feed.url));
        }
        out.sort();
        out
    };
    assert_eq!(
        shape(&e.db().tree().await.unwrap()),
        shape(&e2.db().tree().await.unwrap())
    );
    assert!(
        shape(&e2.db().tree().await.unwrap())
            .contains(&"/Tech/Rust/WASM:https://leptos.example/feed.xml".to_string())
    );
}

#[tokio::test]
async fn discovery_from_html_page() {
    let server = MockServer::start().await;
    Mock::given(path("/"))
        .respond_with(ResponseTemplate::new(200).insert_header("content-type", "text/html").set_body_string(
            r#"<html><head><title>Site</title><link rel="alternate" type="application/atom+xml" href="/atom.xml"></head></html>"#,
        ))
        .mount(&server)
        .await;
    let e = engine().await;
    let found = e.discover(&server.uri()).await.unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].url, format!("{}/atom.xml", server.uri()));
    assert_eq!(found[0].title.as_deref(), Some("Site"));
}

#[tokio::test]
async fn discovery_probes_common_paths() {
    let server = MockServer::start().await;
    Mock::given(path("/rss.xml"))
        .respond_with(ResponseTemplate::new(200).set_body_string(rss(&[])))
        .mount(&server)
        .await;
    Mock::given(path("/"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_string("<html><head><title>No links</title></head></html>"),
        )
        .mount(&server)
        .await;
    let e = engine().await;
    let found = e.discover(&server.uri()).await.unwrap();
    assert_eq!(
        found.iter().map(|c| c.url.clone()).collect::<Vec<_>>(),
        vec![format!("{}/rss.xml", server.uri())]
    );
}
