//! Background job kinds the API queues. The worker that runs them lives in
//! the `lumen-server` binary.

use lumen_store::{Store, StoreResult};
use serde::{Deserialize, Serialize};

use crate::{AppState, error::ApiResult};

/// Fetch one feed and store its new entries.
pub const REFRESH_FEED: &str = "refresh_feed";
/// Fetch the article of one new entry from its website (a subscriber asked
/// for full text on arrival).
pub const FULL_TEXT: &str = "full_text";

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct FullText {
    pub entry_id: i64,
}

/// Queues fetching one entry's full text (no-op when already queued).
pub async fn enqueue_full_text_job(store: &Store, entry_id: i64) -> StoreResult<Option<i64>> {
    let payload = serde_json::to_value(FullText { entry_id }).expect("serialisable");
    store
        .enqueue_job(
            FULL_TEXT,
            &payload,
            Some(&format!("{FULL_TEXT}:{entry_id}")),
            None,
        )
        .await
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct RefreshFeed {
    pub feed_id: i64,
}

/// The dedupe key of a feed's refresh job: one queued refresh per feed.
pub fn refresh_key(feed_id: i64) -> String {
    format!("{REFRESH_FEED}:{feed_id}")
}

/// Queues a refresh of `feed_id` now. Returns `None` when one is already
/// queued.
pub async fn enqueue_refresh_job(store: &Store, feed_id: i64) -> StoreResult<Option<i64>> {
    let payload = serde_json::to_value(RefreshFeed { feed_id }).expect("serialisable");
    store
        .enqueue_job(REFRESH_FEED, &payload, Some(&refresh_key(feed_id)), None)
        .await
}

/// Queues a refresh of `feed_id` now (no-op when one is already queued) and
/// wakes the worker.
pub async fn enqueue_refresh(s: &AppState, feed_id: i64) -> ApiResult<()> {
    enqueue_refresh_job(&s.store, feed_id).await?;
    s.job_wakeup.notify_one();
    Ok(())
}
