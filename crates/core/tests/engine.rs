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

async fn engine() -> (Engine, i64) {
    // Mock upstreams run on 127.0.0.1.
    lumen_core::net::set_block_private(Some(false));
    let db = Db::open_in_memory().await.unwrap();
    let uid = db
        .create_user("test@example.com", "Test", "x", true)
        .await
        .unwrap()
        .id;
    (Engine::new(db).await.unwrap(), uid)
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

    let (e, uid) = engine().await;
    let folder = e
        .db()
        .create_folder(
            uid,
            NewFolder {
                name: "News".into(),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    let mut events = e.subscribe_events();
    let feed = e
        .subscribe(
            uid,
            SubscribeRequest {
                url: format!("{}/feed.xml", server.uri()),
                folder_id: Some(folder.id),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert_eq!(feed.title.as_deref(), Some("Mock"));
    assert_eq!(feed.folder_id, Some(folder.id));
    assert!(feed.next_check_at > lumen_db::now_ms());
    let page = e
        .db()
        .list_entries(uid, &EntryQuery::default())
        .await
        .unwrap();
    assert_eq!(page.entries.len(), 2);
    assert!(matches!(
        events.recv().await.unwrap(),
        (Some(to), lumen_core::Event::EntriesAdded { .. }) if to == uid
    ));

    let report = e
        .refresh_feed(&e.db().feed(feed.id).await.unwrap())
        .await
        .unwrap();
    assert!(report.not_modified, "{report:?}");
    assert_eq!(e.db().tree(uid).await.unwrap().total_unread, 2);
}

#[tokio::test]
async fn refresh_errors_back_off_and_recover() {
    let server = MockServer::start().await;
    let (e, uid) = engine().await;
    Mock::given(path("/f"))
        .respond_with(ResponseTemplate::new(200).set_body_string(rss(&[("1", "One")])))
        .up_to_n_times(1)
        .mount(&server)
        .await;
    let feed = e
        .subscribe(
            uid,
            SubscribeRequest {
                url: format!("{}/f", server.uri()),
                ..Default::default()
            },
        )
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
    let broken = e.db().broken_feeds(uid).await.unwrap();
    assert_eq!(broken.len(), 1);
    let since = broken[0]
        .error_since
        .expect("error_since is set on the first failure");
    assert!(
        broken[0].last_checked_at.unwrap() >= since,
        "and kept across later failures"
    );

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
    assert_eq!(
        (f.error_count, f.last_error, f.error_since),
        (0, None, None)
    );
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
    let (e, uid) = engine().await;
    let opml_doc: String = format!(
        r#"<opml version="2.0"><body><outline text="All">{}</outline></body></opml>"#,
        (0..30)
            .map(|i| format!(
                r#"<outline xmlUrl="{}/feed/{i}" text="F{i}"/>"#,
                server.uri()
            ))
            .collect::<String>()
    );
    let rep = e.import_opml(uid, &opml_doc, None).await.unwrap();
    assert_eq!((rep.folders_created, rep.feeds_added), (1, 30));
    let (feeds, new_entries) = e.refresh_due().await.unwrap();
    assert_eq!((feeds, new_entries), (30, 30));
    // Nothing is due any more.
    assert_eq!(e.refresh_due().await.unwrap(), (0, 0));
    assert_eq!(e.db().tree(uid).await.unwrap().folders[0].unread, 30);
}

#[tokio::test]
async fn opml_round_trip_preserves_nesting() {
    let (e, uid) = engine().await;
    let rep = e
        .import_opml(uid, &fixture("nested.opml"), None)
        .await
        .unwrap();
    assert_eq!(rep.feeds_added, 5);
    assert_eq!(rep.folders_created, 4); // Tech, Rust, WASM, Empty folder
    // Importing again skips duplicates and reuses folders.
    let again = e
        .import_opml(uid, &fixture("nested.opml"), None)
        .await
        .unwrap();
    assert_eq!(
        (
            again.feeds_added,
            again.feeds_skipped,
            again.folders_created
        ),
        (0, 5, 0)
    );

    let exported = e.export_opml(uid).await.unwrap();
    let a = opml::parse(&fixture("nested.opml")).unwrap();
    let b = opml::parse(&exported).unwrap();
    assert_eq!(b.feed_count(), a.feed_count());

    // Re-import the export into a fresh DB and compare trees structurally.
    let (e2, uid2) = engine().await;
    e2.import_opml(uid2, &exported, None).await.unwrap();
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
        shape(&e.db().tree(uid).await.unwrap()),
        shape(&e2.db().tree(uid2).await.unwrap())
    );
    assert!(
        shape(&e2.db().tree(uid2).await.unwrap())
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
    let (e, _) = engine().await;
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
    let (e, _) = engine().await;
    let found = e.discover(&server.uri()).await.unwrap();
    assert_eq!(
        found.iter().map(|c| c.url.clone()).collect::<Vec<_>>(),
        vec![format!("{}/rss.xml", server.uri())]
    );
}

#[tokio::test]
async fn permanent_redirect_migrates_feed_url_temporary_does_not() {
    let server = MockServer::start().await;
    let (e, uid) = engine().await;
    Mock::given(path("/new.xml"))
        .respond_with(ResponseTemplate::new(200).set_body_string(rss(&[("1", "One")])))
        .mount(&server)
        .await;
    Mock::given(path("/temp.xml"))
        .respond_with(ResponseTemplate::new(302).insert_header("location", "/new.xml"))
        .mount(&server)
        .await;
    Mock::given(path("/old.xml"))
        .respond_with(ResponseTemplate::new(301).insert_header("location", "/new.xml"))
        .mount(&server)
        .await;

    // Subscribe to the temporary URL: following works, URL is kept.
    let t = e
        .subscribe(
            uid,
            SubscribeRequest {
                url: format!("{}/temp.xml", server.uri()),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    e.refresh_feed(&e.db().feed(t.id).await.unwrap())
        .await
        .unwrap();
    assert_eq!(
        e.db().feed(t.id).await.unwrap().url,
        format!("{}/temp.xml", server.uri())
    );

    // A feed whose URL now answers 301 is moved to the new URL on refresh.
    let old_url = format!("{}/old.xml", server.uri());
    let f = e
        .db()
        .insert_feed(lumen_db::feeds::NewFeed {
            user_id: uid,
            url: old_url.clone(),
            ..Default::default()
        })
        .await
        .unwrap();
    let r = e.refresh_feed(&f).await.unwrap();
    assert_eq!(r.error, None);
    let moved = e.db().feed(f.id).await.unwrap();
    assert_eq!(moved.url, format!("{}/new.xml", server.uri()));
    assert_eq!(moved.previous_url.as_deref(), Some(old_url.as_str()));
}

#[tokio::test]
async fn retry_after_delays_next_check() {
    let server = MockServer::start().await;
    Mock::given(path("/f"))
        .respond_with(ResponseTemplate::new(200).set_body_string(rss(&[("1", "One")])))
        .up_to_n_times(1)
        .mount(&server)
        .await;
    let (e, uid) = engine().await;
    let feed = e
        .subscribe(
            uid,
            SubscribeRequest {
                url: format!("{}/f", server.uri()),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    server.reset().await;
    Mock::given(path("/f"))
        .respond_with(ResponseTemplate::new(429).insert_header("retry-after", "7200"))
        .mount(&server)
        .await;
    let before = lumen_db::now_ms();
    let r = e
        .refresh_feed(&e.db().feed(feed.id).await.unwrap())
        .await
        .unwrap();
    assert_eq!(r.error.as_deref(), Some("HTTP 429 Too Many Requests"));
    let next = e.db().feed(feed.id).await.unwrap().next_check_at;
    // Plain backoff after one error would be 5 minutes; Retry-After asks for 2 hours.
    assert!(
        next - before >= 7_200_000 - 1_000,
        "next check in {} ms",
        next - before
    );
}

#[tokio::test]
async fn folder_refresh_interval_is_inherited() {
    let server = MockServer::start().await;
    Mock::given(path("/f"))
        .respond_with(ResponseTemplate::new(200).set_body_string(rss(&[("1", "One")])))
        .mount(&server)
        .await;
    let (e, uid) = engine().await;
    let parent = e
        .db()
        .create_folder(
            uid,
            NewFolder {
                name: "Slow".into(),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    e.db()
        .update_folder(
            parent.id,
            lumen_db::folders::FolderPatch {
                settings: Some(lumen_db::FolderSettings {
                    refresh_interval_secs: Some(6 * 3600),
                    ..Default::default()
                }),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    let child = e
        .db()
        .create_folder(
            uid,
            NewFolder {
                name: "Child".into(),
                parent_id: Some(parent.id),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert_eq!(
        e.db()
            .effective_folder_settings(child.id)
            .await
            .unwrap()
            .refresh_interval_secs,
        Some(6 * 3600)
    );

    let before = lumen_db::now_ms();
    let feed = e
        .subscribe(
            uid,
            SubscribeRequest {
                url: format!("{}/f", server.uri()),
                folder_id: Some(child.id),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    let delay = feed.next_check_at - before;
    // 6 h ± 10 % jitter.
    assert!(
        (19_440_000..=23_760_000).contains(&delay),
        "delay {delay} ms"
    );

    // Too-short folder intervals are rejected.
    let err = e
        .db()
        .update_folder(
            parent.id,
            lumen_db::folders::FolderPatch {
                settings: Some(lumen_db::FolderSettings {
                    refresh_interval_secs: Some(10),
                    ..Default::default()
                }),
                ..Default::default()
            },
        )
        .await;
    assert!(err.is_err());
}

fn png(w: u32, h: u32) -> Vec<u8> {
    let mut img = image::RgbaImage::new(w, h);
    for (x, y, p) in img.enumerate_pixels_mut() {
        *p = image::Rgba([(x % 255) as u8, (y % 255) as u8, 90, 255]);
    }
    let mut out = std::io::Cursor::new(Vec::new());
    img.write_to(&mut out, image::ImageFormat::Png).unwrap();
    out.into_inner()
}

#[tokio::test]
async fn media_probe_job_fills_dimensions_and_blurhash() {
    let server = MockServer::start().await;
    let body = format!(
        r#"<?xml version="1.0"?><rss version="2.0"><channel><title>Pics</title><link>https://site.test/</link><description>d</description>
        <item><guid>p1</guid><title>Photo</title><link>https://site.test/p1</link>
        <description><![CDATA[<img src="{0}/a.png"><img src="{0}/b.png"><img src="{0}/missing.png">]]></description></item>
        </channel></rss>"#,
        server.uri()
    );
    Mock::given(path("/feed"))
        .respond_with(ResponseTemplate::new(200).set_body_string(body))
        .mount(&server)
        .await;
    Mock::given(path("/a.png"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "image/png")
                .set_body_bytes(png(64, 48)),
        )
        .mount(&server)
        .await;
    Mock::given(path("/b.png"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "image/png")
                .set_body_bytes(png(30, 90)),
        )
        .mount(&server)
        .await;
    let (e, uid) = engine().await;
    e.subscribe(
        uid,
        SubscribeRequest {
            url: format!("{}/feed", server.uri()),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    assert_eq!(
        e.run_jobs_once().await.unwrap(),
        1,
        "one probe job queued for the new entry"
    );
    assert_eq!(e.run_jobs_once().await.unwrap(), 0, "and it completed");

    let id = e
        .db()
        .list_entries(uid, &EntryQuery::default())
        .await
        .unwrap()
        .entries[0]
        .id;
    let entry = e.db().entry(id).await.unwrap();
    let m = &entry.media;
    assert_eq!((m[0].width, m[0].height), (Some(64), Some(48)));
    assert!(m[0].blurhash.is_some(), "first image gets a blurhash");
    assert_eq!((m[1].width, m[1].height), (Some(30), Some(90)));
    assert!(m[1].blurhash.is_none());
    assert_eq!(m[2].width, None, "a broken image is skipped, not fatal");
}

#[tokio::test]
async fn job_queue_dedupes_and_retries() {
    let db = Db::open_in_memory().await.unwrap();
    assert!(db.enqueue_job("x", Some("k"), &1, 0).await.unwrap());
    assert!(
        !db.enqueue_job("x", Some("k"), &1, 0).await.unwrap(),
        "duplicate while queued"
    );
    let jobs = db.claim_jobs(10).await.unwrap();
    assert_eq!(jobs.len(), 1);
    assert!(
        db.claim_jobs(10).await.unwrap().is_empty(),
        "running jobs are not claimed twice"
    );
    db.fail_job(&jobs[0], "boom").await.unwrap();
    assert!(
        db.claim_jobs(10).await.unwrap().is_empty(),
        "retry is delayed"
    );
    assert_eq!(db.requeue_stale_jobs().await.unwrap(), 0);
    let counts = db.job_counts().await.unwrap();
    assert_eq!(counts, vec![("x".to_string(), "queued".to_string(), 1)]);
}

#[tokio::test]
async fn shared_artwork_is_probed_once() {
    let server = MockServer::start().await;
    let items: String = (0..5)
        .map(|i| format!(r#"<item><guid>e{i}</guid><title>Ep {i}</title><description><![CDATA[<img src="{}/cover.png">]]></description></item>"#, server.uri()))
        .collect();
    let body = format!(
        r#"<?xml version="1.0"?><rss version="2.0"><channel><title>Pod</title><link>https://p.test/</link><description>d</description>{items}</channel></rss>"#
    );
    Mock::given(path("/feed"))
        .respond_with(ResponseTemplate::new(200).set_body_string(body))
        .mount(&server)
        .await;
    Mock::given(path("/cover.png"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(png(20, 20)))
        .expect(1) // five entries share it; parallel jobs single-flight on the URL
        .mount(&server)
        .await;
    let (e, uid) = engine().await;
    e.subscribe(
        uid,
        SubscribeRequest {
            url: format!("{}/feed", server.uri()),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    // All five probe jobs are claimed in one batch and run concurrently.
    assert_eq!(e.run_jobs_once().await.unwrap(), 5);
    let page = e
        .db()
        .list_entries(uid, &EntryQuery::default())
        .await
        .unwrap();
    for s in &page.entries {
        let m = &e.db().entry(s.id).await.unwrap().media[0];
        assert_eq!((m.width, m.height), (Some(20), Some(20)));
        assert!(m.blurhash.is_some());
    }
}

#[tokio::test]
async fn podcast_transcript_is_fetched_once_and_cached() {
    let server = MockServer::start().await;
    let feed = format!(
        r#"<?xml version="1.0"?><rss version="2.0" xmlns:podcast="https://podcastindex.org/namespace/1.0"><channel><title>Pod</title><link>https://pod.test/</link><description>d</description>
        <item><guid>e1</guid><title>Episode</title><enclosure url="{0}/e1.mp3" type="audio/mpeg" length="1"/>
        <podcast:transcript url="{0}/e1.vtt" type="text/vtt"/></item></channel></rss>"#,
        server.uri()
    );
    Mock::given(method("GET"))
        .and(path("/feed.xml"))
        .respond_with(ResponseTemplate::new(200).set_body_string(feed))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/e1.vtt"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "text/vtt")
                .set_body_string(
                    "WEBVTT\n\n00:00:01.000 --> 00:00:02.000\n<v Host>Welcome to the show.\n",
                ),
        )
        .expect(1)
        .mount(&server)
        .await;
    let (e, uid) = engine().await;
    e.subscribe(
        uid,
        SubscribeRequest {
            url: format!("{}/feed.xml", server.uri()),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    let page = e
        .db()
        .list_entries(uid, &EntryQuery::default())
        .await
        .unwrap();
    let id = page.entries[0].id;
    assert!(page.entries[0].audio().is_some());
    let t = e.transcript(id).await.unwrap();
    assert_eq!(t.cues.len(), 1);
    assert_eq!(t.cues[0].speaker.as_deref(), Some("Host"));
    // Second call is served from the cache (the mock expects exactly one hit).
    assert_eq!(e.transcript(id).await.unwrap(), t);
}

#[tokio::test]
async fn rules_apply_at_ingest_on_star_and_on_demand() {
    use lumen_db::{
        entries::{EntryQuery, EntryStatePatch, Filter},
        rules::{RuleInput, RuleTrigger},
    };
    use lumen_types::{Condition, Conditions, Field, Op, Operation, Rewrite, RewriteTarget};
    use wiremock::matchers::body_partial_json;

    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/feed.xml"))
        .respond_with(ResponseTemplate::new(200).set_body_string(rss(&[
            ("a", "Rust release [AD]"),
            ("b", "Sponsored: buy things"),
            ("c", "Plain news"),
        ])))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/hook"))
        .and(body_partial_json(serde_json::json!({"view": 0})))
        .respond_with(ResponseTemplate::new(200))
        .expect(2)
        .mount(&server)
        .await;
    let (e, uid) = engine().await;
    let cond = |field, op, value: &str| Condition {
        field,
        op,
        value: value.into(),
    };
    e.create_rule(
        uid,
        &RuleInput {
            name: "Clean and star releases".into(),
            enabled: true,
            conditions: Conditions {
                any: vec![vec![cond(Field::EntryTitle, Op::Contains, "release")]],
            },
            operations: vec![
                Operation::Rewrite {
                    rules: vec![Rewrite {
                        from: " [AD]".into(),
                        to: "".into(),
                        regex: false,
                        target: RewriteTarget::Title,
                    }],
                },
                Operation::Star,
                Operation::Notify,
                Operation::Webhook {
                    urls: vec![format!("{}/hook", server.uri())],
                },
            ],
            ..Default::default()
        },
    )
    .await
    .unwrap();
    e.create_rule(
        uid,
        &RuleInput {
            name: "Hide ads".into(),
            enabled: true,
            conditions: Conditions {
                any: vec![vec![cond(Field::EntryTitle, Op::Regex, "^Sponsored")]],
            },
            operations: vec![Operation::Block],
            ..Default::default()
        },
    )
    .await
    .unwrap();
    let starred_hook = e
        .create_rule(
            uid,
            &RuleInput {
                name: "Forward starred".into(),
                enabled: true,
                trigger: RuleTrigger::Starred,
                operations: vec![Operation::Webhook {
                    urls: vec![format!("{}/hook", server.uri())],
                }],
                ..Default::default()
            },
        )
        .await
        .unwrap();

    e.subscribe(
        uid,
        SubscribeRequest {
            url: format!("{}/feed.xml", server.uri()),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    let page = e
        .db()
        .list_entries(uid, &EntryQuery::default())
        .await
        .unwrap();
    let titles: Vec<_> = page
        .entries
        .iter()
        .map(|x| x.title.clone().unwrap())
        .collect();
    assert!(
        titles.contains(&"Rust release".to_string()),
        "rewritten: {titles:?}"
    );
    assert!(!titles.iter().any(|t| t.starts_with("Sponsored")), "hidden");
    let release = page
        .entries
        .iter()
        .find(|x| x.title.as_deref() == Some("Rust release"))
        .unwrap();
    assert!(release.starred_at.is_some());
    assert_eq!(
        e.db().notifications(uid, 10).await.unwrap()[0].title,
        "Rust release"
    );

    // Starring "Plain news" by hand runs the "when starred" rule.
    let plain = page
        .entries
        .iter()
        .find(|x| x.title.as_deref() == Some("Plain news"))
        .unwrap();
    e.db()
        .set_entry_state(
            uid,
            &EntryStatePatch {
                ids: vec![plain.id],
                starred: Some(true),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    e.on_starred(uid, &[plain.id]).await.unwrap();
    // Deliver the queued webhooks (one at ingest, one on star).
    for _ in 0..5 {
        e.run_jobs_once().await.unwrap();
    }

    // Stale versions are refused.
    let mut edit = RuleInput::from(&starred_hook);
    edit.name = "Renamed".into();
    e.update_rule(uid, starred_hook.id, &edit).await.unwrap();
    assert!(matches!(
        e.update_rule(uid, starred_hook.id, &edit).await,
        Err(lumen_core::EngineError::Db(lumen_db::DbError::Conflict(_)))
    ));

    // Run on existing entries: mark everything read.
    let all_read = e
        .create_rule(
            uid,
            &RuleInput {
                name: "Read all".into(),
                enabled: false,
                operations: vec![Operation::MarkRead],
                ..Default::default()
            },
        )
        .await
        .unwrap();
    let r = e.run_rule(uid, all_read.id).await.unwrap();
    assert_eq!(r.matched, 3);
    let unread = e
        .db()
        .list_entries(
            uid,
            &EntryQuery {
                filter: Filter::Unread,
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert!(unread.entries.is_empty());
    // Testing a rule doesn't change anything.
    let t = e
        .test_rule(
            uid,
            &RuleInput {
                name: "t".into(),
                operations: vec![Operation::Star],
                conditions: Conditions {
                    any: vec![vec![cond(Field::EntryTitle, Op::Contains, "news")]],
                },
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert_eq!((t.checked, t.matched), (3, 1));
}

#[tokio::test]
async fn notification_channels_deliver_with_their_secrets() {
    use lumen_db::{
        channels::{ChannelConfig, ChannelInput, ChannelKind},
        rules::RuleInput,
    };
    use lumen_types::Operation;
    use wiremock::matchers::{body_partial_json, header as h};

    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/alerts"))
        .and(h("authorization", "Bearer ntfy-token"))
        .and(h("title", "Lumen test notification"))
        .respond_with(ResponseTemplate::new(200))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/message"))
        .and(h("x-gotify-key", "gotify-app"))
        .respond_with(ResponseTemplate::new(200))
        .expect(2)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/botTOKEN/sendMessage"))
        .and(body_partial_json(serde_json::json!({"chat_id": "42"})))
        .respond_with(ResponseTemplate::new(200))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/hook"))
        .respond_with(ResponseTemplate::new(500))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/feed.xml"))
        .respond_with(ResponseTemplate::new(200).set_body_string(rss(&[("n1", "Big news")])))
        .mount(&server)
        .await;

    let (e, uid) = engine().await;
    let mk = |kind, name: &str, config: ChannelConfig, secret: Option<&str>| ChannelInput {
        kind,
        name: name.into(),
        enabled: true,
        config,
        secret: secret.map(String::from),
    };
    let ntfy = e
        .create_channel(
            uid,
            &mk(
                ChannelKind::Ntfy,
                "phone",
                ChannelConfig {
                    url: Some(server.uri()),
                    topic: Some("alerts".into()),
                    ..Default::default()
                },
                Some("ntfy-token"),
            ),
        )
        .await
        .unwrap();
    assert!(ntfy.has_secret);
    let gotify = e
        .create_channel(
            uid,
            &mk(
                ChannelKind::Gotify,
                "gotify",
                ChannelConfig {
                    url: Some(server.uri()),
                    ..Default::default()
                },
                Some("gotify-app"),
            ),
        )
        .await
        .unwrap();
    let tg = e
        .create_channel(
            uid,
            &mk(
                ChannelKind::Telegram,
                "tg",
                ChannelConfig {
                    url: Some(server.uri()),
                    chat_id: Some("42".into()),
                    ..Default::default()
                },
                Some("TOKEN"),
            ),
        )
        .await
        .unwrap();
    let hook = e
        .create_channel(
            uid,
            &mk(
                ChannelKind::Webhook,
                "hook",
                ChannelConfig {
                    url: Some(format!("{}/hook", server.uri())),
                    ..Default::default()
                },
                None,
            ),
        )
        .await
        .unwrap();
    // Validation: ntfy without a topic, web push without a subscription.
    assert!(
        e.create_channel(
            uid,
            &mk(ChannelKind::Ntfy, "x", ChannelConfig::default(), None)
        )
        .await
        .is_err()
    );
    assert!(
        e.create_channel(
            uid,
            &mk(ChannelKind::WebPush, "x", ChannelConfig::default(), None)
        )
        .await
        .is_err()
    );
    // Secrets are stored encrypted.
    let raw = e.db().channel_secret(ntfy.id).await.unwrap().unwrap();
    assert!(!String::from_utf8_lossy(&raw).contains("ntfy-token"));

    e.test_channel(ntfy.id).await.unwrap();
    e.test_channel(tg.id).await.unwrap();
    let err = e.test_channel(hook.id).await.unwrap_err().to_string();
    assert!(err.contains("500"), "{err}");
    assert!(e.db().channel(hook.id).await.unwrap().last_error.is_some());

    // A rule notification goes to every enabled channel (Gotify gets its second call).
    e.update_channel(
        uid,
        ntfy.id,
        &ChannelInput {
            enabled: false,
            ..mk(ChannelKind::Ntfy, "phone", ntfy.config.clone(), None)
        },
    )
    .await
    .unwrap();
    e.update_channel(
        uid,
        tg.id,
        &ChannelInput {
            enabled: false,
            ..mk(ChannelKind::Telegram, "tg", tg.config.clone(), None)
        },
    )
    .await
    .unwrap();
    e.update_channel(
        uid,
        hook.id,
        &ChannelInput {
            enabled: false,
            ..mk(ChannelKind::Webhook, "hook", hook.config.clone(), None)
        },
    )
    .await
    .unwrap();
    e.create_rule(
        uid,
        &RuleInput {
            name: "notify".into(),
            enabled: true,
            operations: vec![Operation::Notify],
            ..Default::default()
        },
    )
    .await
    .unwrap();
    e.subscribe(
        uid,
        SubscribeRequest {
            url: format!("{}/feed.xml", server.uri()),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    // Delivery runs in background tasks.
    for _ in 0..50 {
        if e.db()
            .channel(gotify.id)
            .await
            .unwrap()
            .last_sent_at
            .is_some()
        {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    assert!(
        e.db()
            .channel(gotify.id)
            .await
            .unwrap()
            .last_sent_at
            .is_some()
    );
    e.test_channel(gotify.id).await.unwrap();
    // The VAPID key is created once and kept.
    assert_eq!(
        e.vapid().await.unwrap().public_b64(),
        e.vapid().await.unwrap().public_b64()
    );
}

#[tokio::test]
async fn popular_sites_map_to_feeds_and_explain_refusals() {
    let server = MockServer::start().await;
    // The instance refuses X (like the public one does) but serves Threads.
    Mock::given(method("GET"))
        .and(path("/twitter/user/NASA"))
        .respond_with(ResponseTemplate::new(404))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/threads/zuck"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "application/rss+xml")
                .set_body_string(rss(&[("t1", "Post")])),
        )
        .mount(&server)
        .await;
    let (e, uid) = engine().await;
    e.db()
        .save_settings(&lumen_db::settings::FetchSettings {
            rsshub_url: server.uri(),
            ..Default::default()
        })
        .await
        .unwrap();

    // Discovery offers the route instead of scraping the sign-in wall.
    let found = e.discover("https://x.com/NASA").await.unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].url, "rsshub://twitter/user/NASA");

    let err = e
        .preview(uid, "https://x.com/NASA")
        .await
        .unwrap_err()
        .to_string();
    assert!(err.contains("X credentials"), "{err}");
    assert!(err.contains("404"), "{err}");

    // A working route subscribes, stored by route.
    let feed = e
        .subscribe(
            uid,
            SubscribeRequest {
                url: "https://www.threads.net/@zuck".into(),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert_eq!(feed.url, "rsshub://threads/zuck");
    assert!(feed.is_rsshub);

    let err = e
        .discover("https://www.facebook.com/nasa")
        .await
        .unwrap_err()
        .to_string();
    assert!(err.contains("Facebook can't be followed"), "{err}");
}
