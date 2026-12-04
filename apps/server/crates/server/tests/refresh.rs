//! The refresh pipeline against a mock feed server and a real database.

use std::sync::Arc;

use futures::StreamExt;
use lumen_api::{
    events::{Event, Events},
    fetch_settings::{Effective, LiveSettings, RefreshIntervals},
    push::PushSlot,
    rules::RuleCache,
};
use lumen_core::{FetchSettings, Fetcher, Guard, PrivateNetworks, RsshubInstance, RsshubSettings};
use lumen_server::{
    refresh::{HostLimits, Outcome, Refresher},
    worker::Worker,
};
use lumen_store::{EntryQuery, NewSubscription, NewUser, RuleInput, Store};
use serde_json::json;
use tokio::sync::Notify;
use wiremock::{
    Mock, MockServer, ResponseTemplate,
    matchers::{header, method, path, query_param},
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

/// Settings as the environment's defaults give them (10 min to a day),
/// with an RSSHub instance or none.
fn settings(rsshub: Option<RsshubSettings>) -> LiveSettings {
    LiveSettings::new(Effective {
        rsshub,
        ..Effective::default()
    })
}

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
            username: "myself".into(),
            name: String::new(),
            password_hash: "x".into(),
            invite_code_hash: None,
            first_only: false,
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
        settings: settings(None),
        events: events.clone(),
        hosts: HostLimits::new(2),
        rules: RuleCache::default(),
        push: PushSlot::default(),
        images: None,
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
    // Numbered as stored: a list loaded now shows them (lu-82n).
    let all = EntryQuery {
        limit: 10,
        ..Default::default()
    };
    let (_, mark) = s.store.entries_with_mark(s.user, &all).await.unwrap();
    assert_eq!(
        events.next().await,
        Some(Event::EntriesAdded {
            feed_id: feed.id,
            count: 2,
            stored_seq: mark,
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
async fn items_without_guid_link_or_title_are_stored_once(pool: sqlx::PgPool) {
    let s = setup(pool).await;
    let server = MockServer::start().await;
    // No validators, so every refresh reads the whole document again.
    Mock::given(method("GET"))
        .and(path("/feed.xml"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "application/rss+xml")
                .set_body_string(
                    r#"<rss version="2.0"><channel><title>Status</title>
<item><description>Power is back on.</description></item>
<item><description>Power is out.</description></item>
</channel></rss>"#,
                ),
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
    assert_eq!(
        s.refresher.refresh(feed.id).await.unwrap(),
        Outcome::Updated { new_entries: 2 }
    );
    assert_eq!(
        s.refresher.refresh(feed.id).await.unwrap(),
        Outcome::Updated { new_entries: 0 }
    );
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
}

/// lu-i8c: two posts with their own guids, no link and the same title are
/// two entries, not one; each is still stored once.
#[sqlx::test(migrator = "lumen_store::MIGRATOR")]
async fn link_less_posts_with_the_same_title_are_kept_apart(pool: sqlx::PgPool) {
    let s = setup(pool).await;
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/feed.xml"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "application/rss+xml")
                .set_body_string(
                    r#"<rss version="2.0"><channel><title>Status</title>
<item><guid isPermaLink="false">s-2</guid><title>Status update</title>
  <description>Power is back on.</description></item>
<item><guid isPermaLink="false">s-1</guid><title>Status update</title>
  <description>Power is out.</description></item>
</channel></rss>"#,
                ),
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
    assert_eq!(
        s.refresher.refresh(feed.id).await.unwrap(),
        Outcome::Updated { new_entries: 2 }
    );
    assert_eq!(
        s.refresher.refresh(feed.id).await.unwrap(),
        Outcome::Updated { new_entries: 0 }
    );
    let mut summaries: Vec<String> = listed(&s)
        .await
        .into_iter()
        .filter_map(|e| e.summary)
        .collect();
    summaries.sort();
    assert_eq!(summaries, ["Power is back on.", "Power is out."]);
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
async fn rsshub_routes_fall_back_and_send_keys(pool: sqlx::PgPool) {
    let s = setup(pool).await;
    let primary = MockServer::start().await;
    let fallback = MockServer::start().await;
    Mock::given(path("/github/x"))
        .and(query_param("key", "k1"))
        .respond_with(ResponseTemplate::new(503))
        .expect(1)
        .mount(&primary)
        .await;
    Mock::given(path("/github/x"))
        .and(query_param("key", "k 2"))
        .respond_with(ResponseTemplate::new(200).set_body_string(RSS))
        .expect(1)
        .mount(&fallback)
        .await;
    let hub = RsshubSettings {
        url: primary.uri(),
        key: Some("k1".into()),
        fallbacks: vec![RsshubInstance {
            url: fallback.uri(),
            key: Some("k 2".into()),
        }],
    };
    let refresher = Refresher {
        store: s.store.clone(),
        fetcher: s.refresher.fetcher.clone(),
        settings: settings(Some(hub)),
        events: s.events.clone(),
        hosts: HostLimits::new(2),
        rules: RuleCache::default(),
        push: PushSlot::default(),
        images: None,
    };
    let feed = s.store.upsert_feed("rsshub://github/x").await.unwrap();
    assert!(matches!(
        refresher.refresh(feed.id).await.unwrap(),
        Outcome::Updated { new_entries: 2 }
    ));
    // The stored address stays the route: no instance or key in it.
    assert_eq!(
        s.store.feed(feed.id).await.unwrap().url,
        "rsshub://github/x"
    );

    // Without an instance, a route fails with a reason instead of being fetched.
    assert!(matches!(
        s.refresher.refresh(feed.id).await.unwrap(),
        Outcome::Failed { .. }
    ));
}

#[sqlx::test(migrator = "lumen_store::MIGRATOR")]
async fn admin_settings_reach_the_refresher_live(pool: sqlx::PgPool) {
    let s = setup(pool).await;
    assert_eq!(s.refresher.bounds().min.as_secs(), 600);
    // The admin narrows the bounds: the next schedule uses them.
    s.refresher.settings.set(Effective {
        refresh: RefreshIntervals {
            min_secs: 120,
            default_secs: 300,
            max_secs: 900,
        },
        ..Effective::default()
    });
    let b = s.refresher.bounds();
    assert_eq!(
        (b.min.as_secs(), b.default.as_secs(), b.max.as_secs()),
        (120, 300, 900)
    );
    let server = MockServer::start().await;
    Mock::given(path("/feed.xml"))
        .respond_with(ResponseTemplate::new(200).set_body_string(RSS))
        .mount(&server)
        .await;
    let feed = s
        .store
        .upsert_feed(&format!("{}/feed.xml", server.uri()))
        .await
        .unwrap();
    s.refresher.refresh(feed.id).await.unwrap();
    let next = s.store.feed(feed.id).await.unwrap().next_check_at;
    let wait = (next - chrono::Utc::now()).num_seconds();
    assert!(
        wait <= 990,
        "within the new longest interval (+10% jitter): {wait}"
    );

    // RSSHub switched on while running: the route is fetched from it.
    let hub = MockServer::start().await;
    Mock::given(path("/github/y"))
        .respond_with(ResponseTemplate::new(200).set_body_string(RSS))
        .expect(1)
        .mount(&hub)
        .await;
    let route = s.store.upsert_feed("rsshub://github/y").await.unwrap();
    assert!(matches!(
        s.refresher.refresh(route.id).await.unwrap(),
        Outcome::Failed { .. }
    ));
    s.refresher.settings.set(Effective {
        rsshub: Some(RsshubSettings {
            url: hub.uri(),
            key: None,
            fallbacks: vec![],
        }),
        ..Effective::default()
    });
    assert!(matches!(
        s.refresher.refresh(route.id).await.unwrap(),
        Outcome::Updated { .. }
    ));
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
        shutdown_grace: std::time::Duration::from_secs(1),
    };
    assert_eq!(worker.schedule_due().await.unwrap(), 1);
    // Already queued: not queued twice.
    assert_eq!(worker.schedule_due().await.unwrap(), 0);
    assert_eq!(s.store.job_count().await.unwrap(), 1);
    let _ = orphan;
}

#[sqlx::test(migrator = "lumen_store::MIGRATOR")]
async fn rules_act_for_their_owner_only(pool: sqlx::PgPool) {
    let s = setup(pool).await;
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/feed.xml"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "application/rss+xml")
                .set_body_string(RSS),
        )
        .mount(&server)
        .await;
    let feed = s
        .store
        .upsert_feed(&format!("{}/feed.xml", server.uri()))
        .await
        .unwrap();
    let other = s
        .store
        .create_user(NewUser {
            username: "other".into(),
            name: String::new(),
            password_hash: "x".into(),
            invite_code_hash: None,
            first_only: false,
        })
        .await
        .unwrap()
        .id;
    for user in [s.user, other] {
        s.store
            .subscribe(user, feed.id, &NewSubscription::default())
            .await
            .unwrap();
    }
    // Only `s.user` has rules: hide "First", mark "Second" read and notify.
    let rule = |name: &str, title: &str, actions: serde_json::Value| RuleInput {
        name: name.into(),
        enabled: true,
        sort_order: None,
        trigger: "new_entry".into(),
        scope_folder_id: None,
        scope_feed_id: Some(feed.id),
        conditions: json!({"any": [[{"field": "entry_title", "op": "eq", "value": title}]]}),
        actions,
        version: None,
    };
    s.store
        .create_rule(s.user, &rule("hide", "first", json!([{"type": "hide"}])))
        .await
        .unwrap();
    s.store
        .create_rule(
            s.user,
            &rule(
                "quiet",
                "second",
                json!([{"type": "mark_read"}, {"type": "notify"}]),
            ),
        )
        .await
        .unwrap();
    // A disabled rule does nothing.
    let mut disabled = rule("off", "second", json!([{"type": "star"}]));
    disabled.enabled = false;
    s.store.create_rule(s.user, &disabled).await.unwrap();

    let mut mine = Box::pin(s.events.stream(s.user));
    let mut theirs = Box::pin(s.events.stream(other));
    assert_eq!(
        s.refresher.refresh(feed.id).await.unwrap(),
        Outcome::Updated { new_entries: 2 }
    );

    // The hidden entry isn't announced to its owner; the other one is, and
    // the rule's notification follows.
    assert_eq!(
        mine.next().await,
        Some(Event::EntriesAdded {
            feed_id: feed.id,
            count: 1,
            stored_seq: 1,
        })
    );
    match mine.next().await {
        Some(Event::Notify {
            title, feed_title, ..
        }) => {
            assert_eq!(title.as_deref(), Some("Second"));
            assert_eq!(feed_title, "Example Feed");
        }
        other => panic!("expected a notification, got {other:?}"),
    }
    assert_eq!(
        theirs.next().await,
        Some(Event::EntriesAdded {
            feed_id: feed.id,
            count: 2,
            stored_seq: 1,
        })
    );

    let all = EntryQuery {
        limit: 10,
        ..Default::default()
    };
    let listed = s.store.entries(s.user, &all).await.unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].title.as_deref(), Some("Second"));
    assert!(listed[0].read_at.is_some());
    assert!(listed[0].starred_at.is_none(), "disabled rule");
    let sub = s
        .store
        .subscription_for_feed(s.user, feed.id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(sub.unread_count, 0);

    // The other subscriber's state is untouched.
    let theirs_listed = s.store.entries(other, &all).await.unwrap();
    assert_eq!(theirs_listed.len(), 2);
    assert!(theirs_listed.iter().all(|e| e.read_at.is_none()));
}

#[sqlx::test(migrator = "lumen_store::MIGRATOR")]
async fn subscriber_settings_shape_schedule_and_full_text(pool: sqlx::PgPool) {
    let s = setup(pool).await;
    let server = MockServer::start().await;
    let base = server.uri();
    let rss = format!(
        r#"<?xml version="1.0"?><rss version="2.0"><channel><title>Long reads</title>
        <item><guid>a</guid><title>Article</title><link>{base}/article</link>
          <description>Teaser.</description></item></channel></rss>"#
    );
    let page = format!(
        "<html><body><nav>Home</nav><article><h1>Article</h1>{}</article></body></html>",
        "<p>The whole article text goes on for a while so the extractor keeps it.</p>".repeat(6)
    );
    Mock::given(method("GET"))
        .and(path("/feed.xml"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "application/rss+xml")
                .set_body_string(rss),
        )
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/article"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "text/html")
                .set_body_string(page),
        )
        .mount(&server)
        .await;
    let feed = s
        .store
        .upsert_feed(&format!("{base}/feed.xml"))
        .await
        .unwrap();
    let sub = s
        .store
        .subscribe(s.user, feed.id, &NewSubscription::default())
        .await
        .unwrap();
    // Every subscriber asks for a day, and for full text.
    s.store
        .update_subscription(
            s.user,
            sub.id,
            &lumen_store::SubscriptionPatch {
                refresh_interval_secs: Some(Some(86_400)),
                full_text: Some(Some(true)),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert_eq!(
        s.refresher.refresh(feed.id).await.unwrap(),
        Outcome::Updated { new_entries: 1 }
    );
    let next = s.store.feed(feed.id).await.unwrap().next_check_at - chrono::Utc::now();
    assert!(
        next > chrono::Duration::hours(21) && next < chrono::Duration::hours(27),
        "{next}"
    );

    // The new entry's full text was queued; running the job stores it.
    assert_eq!(s.store.job_count().await.unwrap(), 1);
    let entry = s
        .store
        .entries(
            s.user,
            &EntryQuery {
                limit: 1,
                ..Default::default()
            },
        )
        .await
        .unwrap()[0]
        .id;
    s.refresher.full_text(entry).await.unwrap();
    let full = s.store.entry(s.user, entry).await.unwrap().content_full;
    assert!(full.unwrap_or_default().contains("whole article text"));

    // Paused by its only subscriber: not scheduled.
    s.store
        .update_subscription(
            s.user,
            sub.id,
            &lumen_store::SubscriptionPatch {
                paused: Some(true),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    s.store
        .record_not_modified(feed.id, chrono::Utc::now() - chrono::Duration::minutes(1))
        .await
        .unwrap();
    assert!(s.store.due_feed_ids(10).await.unwrap().is_empty());
}

#[sqlx::test(migrator = "lumen_store::MIGRATOR")]
async fn a_rule_asks_for_full_text_of_matching_entries(pool: sqlx::PgPool) {
    let s = setup(pool).await;
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/feed.xml"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "application/rss+xml")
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
    // The feed itself doesn't ask for full text; the rule does, for "First".
    s.store
        .create_rule(
            s.user,
            &RuleInput {
                name: "first in full".into(),
                enabled: true,
                sort_order: None,
                trigger: "new_entry".into(),
                scope_folder_id: None,
                scope_feed_id: None,
                conditions: json!({"any": [[{"field": "entry_title", "op": "eq", "value": "first"}]]}),
                actions: json!([{"type": "full_text"}]),
                version: None,
            },
        )
        .await
        .unwrap();
    assert_eq!(
        s.refresher.refresh(feed.id).await.unwrap(),
        Outcome::Updated { new_entries: 2 }
    );
    // One job: "First" only (no state changed, nothing hidden).
    assert_eq!(s.store.job_count().await.unwrap(), 1);
    let listed = s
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
    assert_eq!(listed.len(), 2);
    assert!(listed.iter().all(|e| e.read_at.is_none()));
}

const NOTICES: &str = r#"<!doctype html><html><head><title>Town notices</title></head><body>
<div class="notice"><h2><a href="/n/1">Road works</a></h2><time datetime="2026-11-20T09:00:00Z">20 Nov</time>
  <div class="text"><p onclick="x()">Main street closed.<script>alert(1)</script></p></div></div>
<div class="notice"><h2><a href="/n/2">Market day</a></h2><time datetime="2026-11-21T09:00:00Z">21 Nov</time></div>
</body></html>"#;

#[sqlx::test(migrator = "lumen_store::MIGRATOR")]
async fn page_to_feed_feeds_are_scraped(pool: sqlx::PgPool) {
    let s = setup(pool).await;
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/notices"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "text/html")
                .set_body_string(NOTICES),
        )
        .mount(&server)
        .await;
    let page = format!("{}/notices", server.uri());
    let config = json!({"item": ".notice", "title": "h2", "link": "h2 a", "date": "time",
        "date_attr": "datetime", "content": ".text"});
    let feed = s
        .store
        .upsert_scrape_feed("scrape://test", &page, &config, "127.0.0.1")
        .await
        .unwrap();
    s.store
        .subscribe(s.user, feed.id, &NewSubscription::default())
        .await
        .unwrap();

    let outcome = s.refresher.refresh(feed.id).await.unwrap();
    assert_eq!(outcome, Outcome::Updated { new_entries: 2 });
    let stored = s.store.feed(feed.id).await.unwrap();
    assert_eq!(stored.title.as_deref(), Some("Town notices"));
    assert_eq!(stored.error_count, 0);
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
    assert_eq!(entries[0].title.as_deref(), Some("Market day"));
    let first = s.store.entry(s.user, entries[1].id).await.unwrap();
    assert_eq!(first.summary.url, Some(format!("{}/n/1", server.uri())));
    let html = first.content_html.unwrap_or_default();
    assert!(html.contains("Main street closed."), "{html}");
    assert!(
        !html.contains("script") && !html.contains("onclick"),
        "{html}"
    );

    // The page again: nothing new.
    let outcome = s.refresher.refresh(feed.id).await.unwrap();
    assert_eq!(outcome, Outcome::Updated { new_entries: 0 });

    // Selectors that no longer match fail like a broken feed.
    let broken = s
        .store
        .upsert_scrape_feed(
            "scrape://broken",
            &page,
            &json!({"item": "article"}),
            "127.0.0.1",
        )
        .await
        .unwrap();
    s.store
        .subscribe(s.user, broken.id, &NewSubscription::default())
        .await
        .unwrap();
    let outcome = s.refresher.refresh(broken.id).await.unwrap();
    assert_eq!(outcome, Outcome::Failed { error_count: 1 });
    let stored = s.store.feed(broken.id).await.unwrap();
    assert!(
        stored
            .last_error
            .unwrap_or_default()
            .contains("no items matched"),
        "the error says why"
    );

    // A scrape:// feed without its settings fails instead of fetching.
    let orphan = s.store.upsert_feed("scrape://missing").await.unwrap();
    let outcome = s.refresher.refresh(orphan.id).await.unwrap();
    assert_eq!(outcome, Outcome::Failed { error_count: 1 });
}

#[sqlx::test(migrator = "lumen_store::MIGRATOR")]
async fn refetch_ignores_caches_and_reports(pool: sqlx::PgPool) {
    let s = setup(pool).await;
    let server = MockServer::start().await;
    // A conditional request would get 304; a re-fetch must not send one.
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
    assert_eq!(
        s.refresher.refresh(feed.id).await.unwrap(),
        Outcome::Updated { new_entries: 2 }
    );
    assert_eq!(
        s.refresher.refresh(feed.id).await.unwrap(),
        Outcome::NotModified
    );

    let mut events = Box::pin(s.events.stream(s.user));
    // Fetched whole again: nothing new, and the user hears so.
    assert_eq!(
        s.refresher.refetch_for(feed.id, s.user).await.unwrap(),
        Outcome::Updated { new_entries: 0 }
    );
    assert_eq!(
        events.next().await,
        Some(Event::FeedRefreshed {
            feed_id: feed.id,
            new_entries: Some(0),
            error: None
        })
    );

    // A failing re-fetch says why.
    let gone = s
        .store
        .upsert_feed(&format!("{}/missing.xml", server.uri()))
        .await
        .unwrap();
    assert!(matches!(
        s.refresher.refetch_for(gone.id, s.user).await.unwrap(),
        Outcome::Failed { .. }
    ));
    match events.next().await {
        Some(Event::FeedRefreshed {
            feed_id,
            new_entries: None,
            error: Some(error),
        }) => {
            assert_eq!(feed_id, gone.id);
            assert!(error.contains("404"), "{error}");
        }
        other => panic!("unexpected {other:?}"),
    }
}

#[sqlx::test(migrator = "lumen_store::MIGRATOR")]
async fn notify_rules_push_except_for_muted_and_hidden_feeds(pool: sqlx::PgPool) {
    use lumen_api::push::{Push, PushConfig};
    use lumen_core::webpush::EndpointPolicy;
    use lumen_store::{NewPushSubscription, SessionKind, SubscriptionPatch};

    let mut s = setup(pool).await;
    let server = MockServer::start().await;
    for p in ["/a.xml", "/b.xml", "/c.xml"] {
        Mock::given(method("GET"))
            .and(path(p))
            .respond_with(
                ResponseTemplate::new(200)
                    .insert_header("content-type", "application/rss+xml")
                    .set_body_string(RSS),
            )
            .mount(&server)
            .await;
    }
    Mock::given(method("POST"))
        .and(path("/push/1"))
        .and(header("content-encoding", "aes128gcm"))
        .respond_with(ResponseTemplate::new(201))
        .mount(&server)
        .await;

    let push = PushSlot::default();
    push.set(
        Push::start(
            s.store.clone(),
            &PushConfig {
                private_key: None,
                subject: "mailto:test@example.com".into(),
                policy: EndpointPolicy::AllowLocal,
            },
        )
        .await
        .unwrap(),
    );
    let refresher = Refresher {
        store: s.store.clone(),
        fetcher: s.refresher.fetcher.clone(),
        settings: settings(None),
        events: s.events.clone(),
        hosts: HostLimits::new(2),
        rules: RuleCache::default(),
        push,
        images: None,
    };
    s.refresher = Arc::new(refresher);

    let a = s
        .store
        .upsert_feed(&format!("{}/a.xml", server.uri()))
        .await
        .unwrap();
    let b = s
        .store
        .upsert_feed(&format!("{}/b.xml", server.uri()))
        .await
        .unwrap();
    s.store
        .subscribe(s.user, a.id, &NewSubscription::default())
        .await
        .unwrap();
    let sub_b = s
        .store
        .subscribe(s.user, b.id, &NewSubscription::default())
        .await
        .unwrap();
    s.store
        .update_subscription(
            s.user,
            sub_b.id,
            &SubscriptionPatch {
                mute_notifications: Some(true),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    // A hidden feed is silent too.
    let c = s
        .store
        .upsert_feed(&format!("{}/c.xml", server.uri()))
        .await
        .unwrap();
    let sub_c = s
        .store
        .subscribe(s.user, c.id, &NewSubscription::default())
        .await
        .unwrap();
    s.store
        .update_subscription(
            s.user,
            sub_c.id,
            &SubscriptionPatch {
                hidden: Some(true),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    // One rule for every feed: notify about "Second".
    s.store
        .create_rule(
            s.user,
            &RuleInput {
                name: "ping".into(),
                enabled: true,
                sort_order: None,
                trigger: "new_entry".into(),
                scope_folder_id: None,
                scope_feed_id: None,
                conditions: json!({"any": [[{"field": "entry_title", "op": "eq", "value": "second"}]]}),
                actions: json!([{"type": "notify"}]),
                version: None,
            },
        )
        .await
        .unwrap();
    let session = s
        .store
        .create_session(s.user, b"push", SessionKind::Browser, "", None, None)
        .await
        .unwrap();
    s.store
        .upsert_push_subscription(
            s.user,
            session.id,
            &NewPushSubscription {
                endpoint: format!("{}/push/1", server.uri()),
                // RFC 8291's example browser key.
                p256dh: "BCVxsr7N_eNgVRqvHtD0zTZsEc6-VV-JvLexhqUzORcxaOzi6-AYWXvTBHm4bjyPjs7Vd8pZGH6SRpkNtoIAiw4".into(),
                auth: "BTBZMqHH6r4Tts7J_aSIgg".into(),
                name: "Test".into(),
            },
        )
        .await
        .unwrap();

    let pushes = || async {
        server
            .received_requests()
            .await
            .unwrap()
            .iter()
            .filter(|r| r.url.path() == "/push/1")
            .count()
    };
    let mut events = Box::pin(s.events.stream(s.user));
    s.refresher.refresh(a.id).await.unwrap();
    assert!(matches!(
        events.next().await,
        Some(Event::EntriesAdded { .. })
    ));
    assert!(matches!(events.next().await, Some(Event::Notify { .. })));
    // Pushes are sent in the background.
    for _ in 0..100 {
        if pushes().await > 0 {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    assert_eq!(pushes().await, 1);

    // The muted feed: entries arrive, no notification, no push.
    s.refresher.refresh(b.id).await.unwrap();
    // Feed A's title update, then feed B's entries and title.
    assert!(matches!(events.next().await, Some(Event::FeedUpdated { feed_id }) if feed_id == a.id));
    assert!(
        matches!(events.next().await, Some(Event::EntriesAdded { feed_id, .. }) if feed_id == b.id)
    );
    assert!(matches!(events.next().await, Some(Event::FeedUpdated { feed_id }) if feed_id == b.id));
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    assert_eq!(pushes().await, 1);

    // The hidden feed: entries arrive, no notification, no push.
    s.refresher.refresh(c.id).await.unwrap();
    assert!(
        matches!(events.next().await, Some(Event::EntriesAdded { feed_id, .. }) if feed_id == c.id)
    );
    assert!(matches!(events.next().await, Some(Event::FeedUpdated { feed_id }) if feed_id == c.id));
    assert!(
        tokio::time::timeout(std::time::Duration::from_millis(200), events.next())
            .await
            .is_err(),
        "no notification for a hidden feed"
    );
    assert_eq!(pushes().await, 1);
    let devices = s.store.push_devices(s.user, session.id).await.unwrap();
    assert!(devices[0].last_sent_at.is_some());
    assert!(devices[0].last_error.is_none());
}

/// A photo-like JPEG, `w` × `h`.
fn jpeg(w: u32, h: u32) -> Vec<u8> {
    use image::{ImageEncoder, Rgb, RgbImage, codecs::jpeg::JpegEncoder};
    let img = RgbImage::from_fn(w, h, |x, y| {
        Rgb([(x % 251) as u8, (y % 241) as u8, ((x ^ y) % 256) as u8])
    });
    let mut out = Vec::new();
    JpegEncoder::new_with_quality(&mut out, 95)
        .write_image(img.as_raw(), w, h, image::ExtendedColorType::Rgb8)
        .unwrap();
    out
}

#[sqlx::test(migrator = "lumen_store::MIGRATOR")]
async fn new_pictures_get_their_thumbnails_made(pool: sqlx::PgPool) {
    use lumen_api::{
        image_cache::{ImageCache, variant_key},
        thumbnail::{ImageLoader, PREFETCH_WIDTH},
    };
    let mut s = setup(pool).await;
    let server = MockServer::start().await;
    let picture = format!("{}/photo.jpg", server.uri());
    let rss = format!(
        r#"<?xml version="1.0"?>
<rss version="2.0" xmlns:media="http://search.yahoo.com/mrss/"><channel>
  <title>Photos</title><link>https://example.com/</link>
  <item><guid>p1</guid><title>A photo</title><link>https://example.com/p1</link>
    <media:content url="{picture}" medium="image" type="image/jpeg"/></item>
</channel></rss>"#
    );
    Mock::given(path("/feed.xml"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "application/rss+xml")
                .set_body_string(rss),
        )
        .mount(&server)
        .await;
    let original = jpeg(1600, 1200);
    Mock::given(path("/photo.jpg"))
        .respond_with(ResponseTemplate::new(200).set_body_raw(original.clone(), "image/jpeg"))
        .expect(1)
        .mount(&server)
        .await;

    let dir = std::env::temp_dir().join(format!("lumen-warm-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let cache = ImageCache::new(Some(dir.clone()));
    cache.set_max_bytes(64 * 1024 * 1024);
    let images = ImageLoader::new(cache.clone(), s.refresher.fetcher.clone());
    s.refresher = Arc::new(Refresher {
        store: s.store.clone(),
        fetcher: s.refresher.fetcher.clone(),
        settings: settings(None),
        events: s.events.clone(),
        hosts: HostLimits::new(2),
        rules: RuleCache::default(),
        push: PushSlot::default(),
        images: Some(images.clone()),
    });

    // Shown as Articles: nothing is warmed.
    let feed = s
        .store
        .upsert_feed(&format!("{}/feed.xml", server.uri()))
        .await
        .unwrap();
    let sub = s
        .store
        .subscribe(s.user, feed.id, &NewSubscription::default())
        .await
        .unwrap();
    assert_eq!(
        s.refresher.refresh(feed.id).await.unwrap(),
        Outcome::Updated { new_entries: 1 }
    );
    assert_eq!(images.warming(), 0);

    // Shown as Pictures: a new entry's picture is made at the grid width.
    s.store.unsubscribe(s.user, sub.id).await.unwrap();
    let feed = s
        .store
        .upsert_feed(&format!("{}/feed.xml?v=pictures", server.uri()))
        .await
        .unwrap();
    s.store
        .subscribe(
            s.user,
            feed.id,
            &NewSubscription {
                view_type: 2,
                ..NewSubscription::default()
            },
        )
        .await
        .unwrap();
    assert_eq!(
        s.refresher.refresh(feed.id).await.unwrap(),
        Outcome::Updated { new_entries: 1 }
    );
    let key = variant_key(&picture, PREFETCH_WIDTH);
    let mut made = None;
    // Up to 20 s: decoding and resizing in a debug build, while the rest of
    // the workspace's tests run, took over the 5 s this used to allow.
    for _ in 0..800 {
        made = cache.get(&key).await;
        if made.is_some() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(25)).await;
    }
    let (content_type, body) = made.expect("the thumbnail was made");
    assert_eq!(content_type, "image/jpeg");
    assert!(body.len() < original.len() / 4);
    // The original fetched for it isn't kept.
    assert!(cache.get(&picture).await.is_none());
    let _ = std::fs::remove_dir_all(&dir);
}

/// A `new_entry` rule on `feed_id` for entries titled `title`.
fn arrival_rule(feed_id: i64, title: &str, actions: serde_json::Value) -> RuleInput {
    RuleInput {
        name: title.into(),
        enabled: true,
        sort_order: None,
        trigger: "new_entry".into(),
        scope_folder_id: None,
        scope_feed_id: Some(feed_id),
        conditions: json!({"any": [[{"field": "entry_title", "op": "eq", "value": title}]]}),
        actions,
        version: None,
    }
}

/// A subscribed feed serving [`RSS`], whose subscriber wants full text and
/// has a rule that marks "Second" read and notifies about it.
async fn feed_with_arrival_work(s: &Setup, server: &MockServer) -> i64 {
    Mock::given(method("GET"))
        .and(path("/feed.xml"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "application/rss+xml")
                .set_body_string(RSS),
        )
        .mount(server)
        .await;
    let feed = s
        .store
        .upsert_feed(&format!("{}/feed.xml", server.uri()))
        .await
        .unwrap();
    let sub = s
        .store
        .subscribe(s.user, feed.id, &NewSubscription::default())
        .await
        .unwrap();
    s.store
        .update_subscription(
            s.user,
            sub.id,
            &lumen_store::SubscriptionPatch {
                full_text: Some(Some(true)),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    s.store
        .create_rule(
            s.user,
            &arrival_rule(
                feed.id,
                "second",
                json!([{"type": "mark_read"}, {"type": "notify"}]),
            ),
        )
        .await
        .unwrap();
    feed.id
}

/// Makes writes to `table` fail (those matching `when`), until
/// [`allow_writes`].
async fn refuse_writes(store: &Store, table: &str, when: &str) {
    sqlx::query(
        "CREATE OR REPLACE FUNCTION refuse_write() RETURNS trigger LANGUAGE plpgsql
         AS $$ BEGIN RAISE EXCEPTION 'injected failure'; END $$",
    )
    .execute(store.pool())
    .await
    .unwrap();
    sqlx::query(sqlx::AssertSqlSafe(format!(
        "CREATE TRIGGER refuse_write BEFORE INSERT OR UPDATE ON {table}
         FOR EACH ROW WHEN ({when}) EXECUTE FUNCTION refuse_write()"
    )))
    .execute(store.pool())
    .await
    .unwrap();
}

async fn allow_writes(store: &Store, table: &str) {
    sqlx::query(sqlx::AssertSqlSafe(format!(
        "DROP TRIGGER refuse_write ON {table}"
    )))
    .execute(store.pool())
    .await
    .unwrap();
}

/// The user's entries, newest first.
async fn listed(s: &Setup) -> Vec<lumen_store::EntrySummary> {
    s.store
        .entries(
            s.user,
            &EntryQuery {
                limit: 10,
                ..Default::default()
            },
        )
        .await
        .unwrap()
}

/// What the event stream has right now (nothing within 200 ms: `None`).
async fn next_event(events: &mut (impl futures::Stream<Item = Event> + Unpin)) -> Option<Event> {
    tokio::time::timeout(std::time::Duration::from_millis(200), events.next())
        .await
        .ok()
        .flatten()
}

#[sqlx::test(migrator = "lumen_store::MIGRATOR")]
async fn a_failure_after_storing_entries_still_runs_rules_once(pool: sqlx::PgPool) {
    let s = setup(pool).await;
    let server = MockServer::start().await;
    let feed = feed_with_arrival_work(&s, &server).await;
    let mut events = Box::pin(s.events.stream(s.user));

    // Recording the fetch (after the entries are stored) fails.
    refuse_writes(&s.store, "feeds", "NEW.last_success_at IS NOT NULL").await;
    assert_eq!(
        s.refresher.refresh(feed).await.unwrap(),
        Outcome::Updated { new_entries: 2 }
    );
    // The rule ran, both full texts were queued and subscribers were told.
    let entries = listed(&s).await;
    assert_eq!(entries.len(), 2);
    assert!(entries[0].read_at.is_some(), "\"Second\" was marked read");
    assert!(entries[1].read_at.is_none());
    assert_eq!(s.store.job_count().await.unwrap(), 2);
    assert_eq!(
        next_event(&mut events).await,
        Some(Event::EntriesAdded {
            feed_id: feed,
            count: 2,
            stored_seq: 1,
        })
    );
    assert!(matches!(
        next_event(&mut events).await,
        Some(Event::Notify { title, feed_title, .. })
            if title.as_deref() == Some("Second") && feed_title == "Example Feed"
    ));
    assert_eq!(
        next_event(&mut events).await,
        Some(Event::FeedUpdated { feed_id: feed })
    );
    assert_eq!(next_event(&mut events).await, None);

    // The next refresh records the fetch; nothing happens twice.
    allow_writes(&s.store, "feeds").await;
    assert_eq!(
        s.refresher.refresh(feed).await.unwrap(),
        Outcome::Updated { new_entries: 0 }
    );
    assert!(s.store.feed(feed).await.unwrap().last_success_at.is_some());
    assert_eq!(next_event(&mut events).await, None);
    assert_eq!(s.store.job_count().await.unwrap(), 2);
}

#[sqlx::test(migrator = "lumen_store::MIGRATOR")]
async fn entries_are_stored_with_their_rule_actions_or_not_at_all(pool: sqlx::PgPool) {
    let s = setup(pool).await;
    let server = MockServer::start().await;
    let feed = feed_with_arrival_work(&s, &server).await;
    let mut events = Box::pin(s.events.stream(s.user));

    // Writing the rule's action fails (as a stopped process would leave
    // it): the refresh fails and stores nothing, so the entries are still
    // new next time.
    refuse_writes(&s.store, "entry_states", "true").await;
    assert!(s.refresher.refresh(feed).await.is_err());
    assert!(listed(&s).await.is_empty());
    assert_eq!(s.store.job_count().await.unwrap(), 0);
    assert_eq!(next_event(&mut events).await, None);

    allow_writes(&s.store, "entry_states").await;
    assert_eq!(
        s.refresher.refresh(feed).await.unwrap(),
        Outcome::Updated { new_entries: 2 }
    );
    let entries = listed(&s).await;
    assert_eq!(entries.len(), 2);
    assert!(entries[0].read_at.is_some(), "\"Second\" was marked read");
    assert_eq!(s.store.job_count().await.unwrap(), 2);
    assert_eq!(
        next_event(&mut events).await,
        Some(Event::EntriesAdded {
            feed_id: feed,
            count: 2,
            stored_seq: 1,
        })
    );
    assert!(matches!(
        next_event(&mut events).await,
        Some(Event::Notify { .. })
    ));
    assert_eq!(next_event(&mut events).await, None);
}

/// Polls `check` every 50 ms until it holds (at most `secs` seconds).
async fn eventually<F, Fut>(secs: u64, mut check: F) -> bool
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = bool>,
{
    let until = tokio::time::Instant::now() + std::time::Duration::from_secs(secs);
    while tokio::time::Instant::now() < until {
        if check().await {
            return true;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    false
}

/// `(feed_id, attempts, locked)` of every queued job.
async fn jobs(store: &Store) -> Vec<(i64, i32, bool)> {
    sqlx::query_as(
        "SELECT (payload->>'feed_id')::BIGINT, attempts, locked_by IS NOT NULL
         FROM jobs ORDER BY id",
    )
    .fetch_all(store.pool())
    .await
    .unwrap()
}

#[sqlx::test(migrator = "lumen_store::MIGRATOR")]
async fn a_slow_host_leaves_worker_slots_to_other_hosts(pool: sqlx::PgPool) {
    let s = setup(pool).await;
    let server = MockServer::start().await;
    // The mock server's host answers after 20 s (2 fetches at once from it).
    Mock::given(method("GET"))
        .and(path("/slow.xml"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "application/rss+xml")
                .set_body_string(RSS)
                .set_delay(std::time::Duration::from_secs(20)),
        )
        .mount(&server)
        .await;
    let mut slow = Vec::new();
    for n in 0..6 {
        let feed = s
            .store
            .upsert_feed(&format!("{}/slow.xml?n={n}", server.uri()))
            .await
            .unwrap();
        s.store
            .subscribe(s.user, feed.id, &NewSubscription::default())
            .await
            .unwrap();
        lumen_api::jobs::enqueue_refresh_job(&s.store, feed.id)
            .await
            .unwrap();
        slow.push(feed.id);
    }
    // Another host's feed, queued last (it fails at once: no such host).
    let other = s
        .store
        .upsert_feed("http://other.invalid/feed.xml")
        .await
        .unwrap();
    s.store
        .subscribe(s.user, other.id, &NewSubscription::default())
        .await
        .unwrap();
    lumen_api::jobs::enqueue_refresh_job(&s.store, other.id)
        .await
        .unwrap();

    // Five slots: the slow host gets four (two fetching, two waiting); the
    // fifth job for it goes back to the queue and the other host's runs.
    let worker = Arc::new(Worker {
        store: s.store.clone(),
        refresher: s.refresher.clone(),
        wakeup: Arc::new(Notify::new()),
        concurrency: 5,
        id: "test".into(),
        shutdown_grace: std::time::Duration::from_secs(1),
    });
    let (stop, stopped) = tokio::sync::watch::channel(false);
    let running = tokio::spawn(worker.run(stopped));
    let store = s.store.clone();
    assert!(
        eventually(15, || async {
            // Fetched, and its job done.
            store.feed(other.id).await.unwrap().last_error.is_some()
                && !jobs(&store).await.iter().any(|j| j.0 == other.id)
        })
        .await,
        "the other host's feed was never fetched"
    );
    let queued = jobs(&s.store).await;
    // The slow host's jobs: at most four held; the turned-away ones wait
    // without using an attempt.
    assert_eq!(queued.len(), 6, "{queued:?}");
    assert!(queued.iter().filter(|j| j.2).count() <= 4, "{queued:?}");
    assert!(
        queued.iter().filter(|j| !j.2).all(|j| j.1 == 0),
        "{queued:?}"
    );
    for id in slow {
        assert_eq!(s.store.feed(id).await.unwrap().error_count, 0);
    }
    let _ = stop.send(true);
    running.abort();
}

#[sqlx::test(migrator = "lumen_store::MIGRATOR")]
async fn shutdown_finishes_or_hands_back_running_jobs(pool: sqlx::PgPool) {
    let s = setup(pool).await;
    let server = MockServer::start().await;
    for (p, secs) in [("/quick.xml", 0), ("/stuck.xml", 25)] {
        Mock::given(method("GET"))
            .and(path(p))
            .respond_with(
                ResponseTemplate::new(200)
                    .insert_header("content-type", "application/rss+xml")
                    .set_body_string(RSS)
                    .set_delay(std::time::Duration::from_millis(300 + secs * 1000)),
            )
            .mount(&server)
            .await;
    }
    let mut feeds = Vec::new();
    for p in ["/quick.xml", "/stuck.xml"] {
        let feed = s
            .store
            .upsert_feed(&format!("{}{p}", server.uri()))
            .await
            .unwrap();
        s.store
            .subscribe(s.user, feed.id, &NewSubscription::default())
            .await
            .unwrap();
        lumen_api::jobs::enqueue_refresh_job(&s.store, feed.id)
            .await
            .unwrap();
        feeds.push(feed.id);
    }
    let worker = Arc::new(Worker {
        store: s.store.clone(),
        refresher: s.refresher.clone(),
        wakeup: Arc::new(Notify::new()),
        concurrency: 4,
        id: "test".into(),
        shutdown_grace: std::time::Duration::from_secs(1),
    });
    let (stop, stopped) = tokio::sync::watch::channel(false);
    let running = tokio::spawn(worker.run(stopped));
    let store = s.store.clone();
    assert!(
        eventually(5, || async {
            jobs(&store).await.iter().filter(|j| j.2).count() == 2
        })
        .await
    );

    // Shutdown waits (at most the grace period) for running jobs: the quick
    // one finishes, the stuck one is stopped and handed back.
    stop.send(true).unwrap();
    tokio::time::timeout(std::time::Duration::from_secs(5), running)
        .await
        .expect("the worker stops within its grace period")
        .unwrap();
    assert_eq!(
        s.store.feed(feeds[0]).await.unwrap().title.as_deref(),
        Some("Example Feed")
    );
    assert_eq!(jobs(&s.store).await, vec![(feeds[1], 0, false)]);
    // Claimable at once, not after the stale timeout.
    let next = s
        .store
        .claim_jobs("next", 10, std::time::Duration::from_secs(600))
        .await
        .unwrap();
    assert_eq!(next.len(), 1);
    assert_eq!(next[0].attempts, 1);
}

#[sqlx::test(migrator = "lumen_store::MIGRATOR")]
async fn a_finished_job_frees_its_slot_at_once(pool: sqlx::PgPool) {
    let s = setup(pool).await;
    // Jobs that end at once (an unknown kind fails and waits a minute).
    for n in 0..3 {
        s.store
            .enqueue_job("no_such_kind", &json!({ "n": n }), None, None)
            .await
            .unwrap();
    }
    let worker = Arc::new(Worker {
        store: s.store.clone(),
        refresher: s.refresher.clone(),
        wakeup: Arc::new(Notify::new()),
        concurrency: 1,
        id: "test".into(),
        shutdown_grace: std::time::Duration::from_secs(1),
    });
    let (stop, stopped) = tokio::sync::watch::channel(false);
    let running = tokio::spawn(worker.run(stopped));
    let store = s.store.clone();
    // One slot: each job runs as soon as the one before ends, not a poll
    // (5 s) later.
    let all_ran = eventually(3, || async {
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM jobs WHERE last_error IS NOT NULL")
            .fetch_one(store.pool())
            .await
            .unwrap()
            == 3
    })
    .await;
    let _ = stop.send(true);
    running.await.unwrap();
    assert!(all_ran, "the slot waited for the next poll");
}

#[sqlx::test(migrator = "lumen_store::MIGRATOR")]
async fn each_person_who_asks_for_a_refetch_hears_how_it_went(pool: sqlx::PgPool) {
    let s = setup(pool).await;
    let other = s
        .store
        .create_user(NewUser {
            username: "someone".into(),
            name: String::new(),
            password_hash: "x".into(),
            invite_code_hash: None,
            first_only: false,
        })
        .await
        .unwrap()
        .id;
    let feed = s
        .store
        .upsert_feed("https://example.com/feed")
        .await
        .unwrap();
    let guard = Guard::new(PrivateNetworks::Block, [""; 0]);
    let state = lumen_api::AppState::new(
        s.store.clone(),
        lumen_api::ApiConfig::default(),
        Fetcher::new(&FetchSettings::default(), guard.clone()).unwrap(),
        guard,
        s.events.clone(),
        Arc::new(Notify::new()),
    );
    // Two people ask before the first re-fetch runs: each is told.
    for user in [s.user, other, s.user] {
        lumen_api::jobs::enqueue_refetch(&state, feed.id, user)
            .await
            .unwrap();
    }
    let report_to: Vec<i64> =
        sqlx::query_scalar("SELECT (payload->>'report_to')::BIGINT FROM jobs ORDER BY id")
            .fetch_all(s.store.pool())
            .await
            .unwrap();
    assert_eq!(report_to, [s.user, other]);
}

#[sqlx::test(migrator = "lumen_store::MIGRATOR")]
async fn housekeeping_first_runs_before_its_period(pool: sqlx::PgPool) {
    let s = setup(pool).await;
    let session = s
        .store
        .create_session(
            s.user,
            b"token",
            lumen_store::SessionKind::Browser,
            "",
            None,
            Some(std::time::Duration::from_secs(3600)),
        )
        .await
        .unwrap();
    sqlx::query("UPDATE sessions SET expires_at = now() - interval '1 minute' WHERE id = $1")
        .bind(session.id)
        .execute(s.store.pool())
        .await
        .unwrap();
    let worker = Arc::new(Worker {
        store: s.store.clone(),
        refresher: s.refresher.clone(),
        wakeup: Arc::new(Notify::new()),
        concurrency: 1,
        id: "test".into(),
        shutdown_grace: std::time::Duration::from_secs(1),
    });
    let (stop, stopped) = tokio::sync::watch::channel(false);
    let sweeping = tokio::spawn({
        let worker = worker.clone();
        async move {
            worker
                .housekeeping_every(
                    std::time::Duration::from_millis(50),
                    std::time::Duration::from_secs(3600),
                    stopped,
                )
                .await;
        }
    });
    // The first sweep comes after `first`, not after the hour.
    let store = s.store.clone();
    let swept = eventually(5, || async {
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM sessions")
            .fetch_one(store.pool())
            .await
            .unwrap()
            == 0
    })
    .await;
    stop.send(true).unwrap();
    tokio::time::timeout(std::time::Duration::from_secs(5), sweeping)
        .await
        .expect("housekeeping stops at shutdown")
        .unwrap();
    assert!(swept, "the expired session was never swept");
}
