//! The retention job reads the admin's live setting and never deletes what
//! someone kept.

use std::sync::Arc;

use chrono::{Duration, Utc};
use lumen_api::{
    ApiConfig, AppState,
    events::Events,
    fetch_settings::{Effective, Retention},
};
use lumen_core::{FetchSettings, Fetcher, Guard, PrivateNetworks};
use lumen_server::upkeep::run_retention;
use lumen_store::{EntryStatePatch, NewEntry, NewSubscription, NewUser, Store};
use tokio::sync::Notify;

#[sqlx::test(migrator = "lumen_store::MIGRATOR")]
async fn retention_follows_the_live_setting(pool: sqlx::PgPool) {
    let store = Store::from_pool(pool);
    let guard = Guard::new(PrivateNetworks::Block, [""; 0]);
    let state = AppState::new(
        store.clone(),
        ApiConfig::default(),
        Fetcher::new(&FetchSettings::default(), guard.clone()).unwrap(),
        guard,
        Events::default(),
        Arc::new(Notify::new()),
    );
    let user = store
        .create_user(NewUser {
            email: "me@example.com".into(),
            name: String::new(),
            password_hash: "x".into(),
            invite_code_hash: None,
            first_only: false,
        })
        .await
        .unwrap()
        .id;
    let feed = store.upsert_feed("https://example.com/feed").await.unwrap();
    store
        .subscribe(user, feed.id, &NewSubscription::default())
        .await
        .unwrap();
    // 210 entries a year old (the newest 200 of a feed always stay).
    let new: Vec<NewEntry> = (0..210)
        .map(|i| NewEntry {
            guid: format!("g{i}"),
            dedupe_hash: format!("h{i}"),
            published_at: Some(Utc::now() - Duration::days(365) - Duration::minutes(i)),
            ..Default::default()
        })
        .collect();
    let ids = store.insert_entries(feed.id, &new).await.unwrap();
    sqlx::query("UPDATE entries SET inserted_at = sort_at")
        .execute(store.pool())
        .await
        .unwrap();
    store
        .set_entry_state(
            user,
            &ids,
            EntryStatePatch {
                read: Some(true),
                ..Default::default()
            },
            true,
        )
        .await
        .unwrap();
    let oldest = *ids.last().unwrap();
    store
        .set_entry_state(
            user,
            &[oldest],
            EntryStatePatch {
                starred: Some(true),
                ..Default::default()
            },
            true,
        )
        .await
        .unwrap();

    // Off by default.
    assert_eq!(run_retention(&state).await.unwrap(), 0);
    state.live.set(Effective {
        retention: Retention { days: 30 },
        ..Effective::default()
    });
    assert_eq!(run_retention(&state).await.unwrap(), 9, "10 old, 1 starred");
    assert!(
        store.entry(user, oldest).await.is_ok(),
        "the starred one stays"
    );
}
