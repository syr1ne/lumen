//! Background job kinds the API queues. The worker that runs them lives in
//! the `lumen-server` binary.

use serde::{Deserialize, Serialize};

use crate::{AppState, error::ApiResult};

/// Fetch one feed and store its new entries.
pub const REFRESH_FEED: &str = "refresh_feed";

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct RefreshFeed {
    pub feed_id: i64,
}

/// The dedupe key of a feed's refresh job: one queued refresh per feed.
pub fn refresh_key(feed_id: i64) -> String {
    format!("{REFRESH_FEED}:{feed_id}")
}

/// Queues a refresh of `feed_id` now (no-op when one is already queued) and
/// wakes the worker.
pub async fn enqueue_refresh(s: &AppState, feed_id: i64) -> ApiResult<()> {
    let payload = serde_json::to_value(RefreshFeed { feed_id }).expect("serialisable");
    s.store
        .enqueue_job(REFRESH_FEED, &payload, Some(&refresh_key(feed_id)), None)
        .await?;
    s.job_wakeup.notify_one();
    Ok(())
}
