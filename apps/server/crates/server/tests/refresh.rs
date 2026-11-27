//! The refresh pipeline against a mock feed server and a real database.

use std::{sync::Arc, time::Duration};

use futures::StreamExt;
use lumen_api::events::{Event, Events};
use lumen_core::{FetchSettings, Fetcher, Guard, PrivateNetworks};
use lumen_server::{
    refresh::{HostLimits, Outcome, Refresher},
    schedule::Bounds,
    worker::Worker,
};
use lumen_store::{EntryQuery, NewSubscription, NewUser, Store};
use tokio::sync::Notify;
use wiremock::{
    Mock, MockServer, ResponseTemplate,
    matchers::{header, method, path},
};

const RSS: &str = r#"<?xml version="1.0"?>
<rss version="2.0"><channel>
  <title>Example Feed</title><link>https://example.com/</link>
  <item><guid>1</guid><title>First</title><link>https://example.com/1</link>
    <description>&lt;p onclick="evil()"&gt;Hello&lt;script&gt;alert(1)&lt;/script&gt;&lt;/p&gt;</description>
    <pubDate>Mon, 25 Nov 2026 10:00:00 GMT</pubDate></item>
  <item><guid>2</guid><title>Second</title><link>https://example.com/2</link>
    <pubDate>Tue, 26 Nov 2026 10:00:00 GMT</pubDate></item>
</channel></rss>"#;

const BOUNDS: Bounds = Bounds {
    min: Duration::from_secs(600),
    default: Duration::from_secs(1800),
    max: Duration::from_secs(86_400),
};

struct Setup {
    store: Store,
    refresher: Arc<Refresher>,
    events: Events,
    user: i64,
}

async fn setup(pool: sqlx::PgPool) -> Setup {
    let store = Store::from_pool(pool);
    let user = store
        .create_user(NewUser {
            email: "me@example.com".into(),
            name: String::new(),
            password_hash: "x".into(),
            invite_code_hash: None,
        })
        .await
        .unwrap()
        .id;
    // Only the loopback literal wiremock listens on is reachable.
    let guard = Guard::new(PrivateNetworks::Block, ["127.0.0.1"]);
    let fetcher = Fetcher::new(&FetchSettings::default(), guard).unwrap();
    let events = Events::default();
    let refresher = Arc::new(Refresher {
        store: store.clone(),
        fetcher,
        rsshub: None,
        bounds: BOUNDS,
        events: events.clone(),
        hosts: HostLimits::new(2),
    });
    Setup {
        store,
        refresher,
        events,
        user,
    }
}

#[sqlx::test(migrator = "lumen_store::MIGRATOR")]
async fn fetch_store_notify_then_not_modified(pool: sqlx::PgPool) {
    let s = setup(pool).await;
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/feed.xml"))
        .and(header("if-none-match", "\"v1\""))
        .respond_with(ResponseTemplate::new(304))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/feed.xml"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "application/rss+xml")
                .insert_header("etag", "\"v1\"")
                .set_body_string(RSS),
        )
        .mount(&server)
        .await;

    let feed = s
        .store
        .upsert_feed(&format!("{}/feed.xml", server.uri()))
        .await
        .unwrap();
    s.store
        .subscribe(s.user, feed.id, &NewSubscription::default())
        .await
        .unwrap();
    let mut events = Box::pin(s.events.stream(s.user));

    let outcome = s.refresher.refresh(feed.id).await.unwrap();
    assert_eq!(outcome, Outcome::Updated { new_entries: 2 });
    assert_eq!(
        events.next().await,
        Some(Event::EntriesAdded {
            feed_id: feed.id,
            count: 2
        })
    );

    let stored = s.store.feed(feed.id).await.unwrap();
    assert_eq!(stored.title.as_deref(), Some("Example Feed"));
    assert_eq!(stored.etag.as_deref(), Some("\"v1\""));
    assert!(stored.next_check_at > chrono::Utc::now() + chrono::Duration::minutes(9));

    let entries = s
        .store
        .entries(
            s.user,
            &EntryQuery {
                limit: 10,
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert_eq!(entries.len(), 2);
    assert_eq!(entries[0].title.as_deref(), Some("Second"));
    // Feed HTML is sanitised before storage.
    let first = s.store.entry(s.user, entries[1].id).await.unwrap();
    let html = first.content_html.unwrap_or_default();
    assert!(html.contains("Hello"), "{html}");
    assert!(
        !html.contains("script") && !html.contains("onclick"),
        "{html}"
    );

    // The second fetch sends the ETag and gets 304.
    assert_eq!(
        s.refresher.refresh(feed.id).await.unwrap(),
        Outcome::NotModified
    );
}

#[sqlx::test(migrator = "lumen_store::MIGRATOR")]
async fn failures_back_off_and_private_addresses_are_refused(pool: sqlx::PgPool) {
    let s = setup(pool).await;
    let server = MockServer::start().await;
    Mock::given(path("/gone"))
        .respond_with(ResponseTemplate::new(500))
        .mount(&server)
        .await;
    let feed = s
        .store
        .upsert_feed(&format!("{}/gone", server.uri()))
        .await
        .unwrap();
    assert_eq!(
        s.refresher.refresh(feed.id).await.unwrap(),
        Outcome::Failed { error_count: 1 }
    );
    assert_eq!(
        s.refresher.refresh(feed.id).await.unwrap(),
        Outcome::Failed { error_count: 2 }
    );
    let stored = s.store.feed(feed.id).await.unwrap();
    assert_eq!(
        stored.last_error.as_deref(),
        Some("HTTP 500 Internal Server Error")
    );
    // Second failure: twice the minimum interval.
    assert!(stored.next_check_at > chrono::Utc::now() + chrono::Duration::minutes(19));

    // A feed pointing at a private address never gets fetched.
    for url in [
        "http://10.1.2.3/feed",
        "http://localhost:1/feed",
        "http://169.254.169.254/",
    ] {
        let f = s.store.upsert_feed(url).await.unwrap();
        assert!(
            matches!(
                s.refresher.refresh(f.id).await.unwrap(),
                Outcome::Failed { .. }
            ),
            "{url}"
        );
    }
}

#[sqlx::test(migrator = "lumen_store::MIGRATOR")]
async fn scheduler_queues_due_feeds_once(pool: sqlx::PgPool) {
    let s = setup(pool).await;
    let feed = s
        .store
        .upsert_feed("https://example.com/feed")
        .await
        .unwrap();
    s.store
        .subscribe(s.user, feed.id, &NewSubscription::default())
        .await
        .unwrap();
    let orphan = s
        .store
        .upsert_feed("https://nobody.example/feed")
        .await
        .unwrap();
    let worker = Worker {
        store: s.store.clone(),
        refresher: s.refresher.clone(),
        wakeup: Arc::new(Notify::new()),
        concurrency: 2,
        id: "test".into(),
    };
    assert_eq!(worker.schedule_due().await.unwrap(), 1);
    // Already queued: not queued twice.
    assert_eq!(worker.schedule_due().await.unwrap(), 0);
    assert_eq!(s.store.job_count().await.unwrap(), 1);
    let _ = orphan;
}
