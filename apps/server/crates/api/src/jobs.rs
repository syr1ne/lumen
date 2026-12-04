//! Background job kinds the API queues. The worker that runs them lives in
//! the `lumen-server` binary.

use lumen_store::{EntryBatch, Store, StoreResult};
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

/// Queues fetching a new entry's full text (no-op when already queued)
/// with the entry itself, so it is queued if and only if the entry is
/// stored.
pub async fn enqueue_full_text_job(
    batch: &mut EntryBatch,
    entry_id: i64,
) -> StoreResult<Option<i64>> {
    let payload = serde_json::to_value(FullText { entry_id }).expect("serialisable");
    batch
        .enqueue_job(
            FULL_TEXT,
            &payload,
            Some(&format!("{FULL_TEXT}:{entry_id}")),
        )
        .await
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct RefreshFeed {
    pub feed_id: i64,
    /// Ignore HTTP caches (no ETag / Last-Modified): a "re-fetch".
    #[serde(default)]
    pub force: bool,
    /// The user to tell how it went ([`crate::events::Event::FeedRefreshed`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub report_to: Option<i64>,
}

/// The dedupe key of a feed's refresh job: one queued refresh per feed
/// (the scheduler leaves feeds with one queued alone).
pub fn refresh_key(feed_id: i64) -> String {
    lumen_store::refresh_job_key(feed_id)
}

/// Queues a refresh of `feed_id` now. Returns `None` when one is already
/// queued.
pub async fn enqueue_refresh_job(store: &Store, feed_id: i64) -> StoreResult<Option<i64>> {
    let payload = serde_json::to_value(RefreshFeed {
        feed_id,
        force: false,
        report_to: None,
    })
    .expect("serialisable");
    store
        .enqueue_job(REFRESH_FEED, &payload, Some(&refresh_key(feed_id)), None)
        .await
}

/// Queues a refresh of each feed now, in one statement (feeds already
/// queued are left as they are).
pub async fn enqueue_refresh_jobs(store: &Store, feed_ids: &[i64]) -> StoreResult<u64> {
    let jobs: Vec<(serde_json::Value, String)> = feed_ids
        .iter()
        .map(|&feed_id| {
            let payload = serde_json::to_value(RefreshFeed {
                feed_id,
                force: false,
                report_to: None,
            })
            .expect("serialisable");
            (payload, refresh_key(feed_id))
        })
        .collect();
    store.enqueue_jobs(REFRESH_FEED, &jobs).await
}

/// The dedupe key of `user`'s re-fetch of a feed: its own, so a queued
/// scheduled refresh doesn't swallow it, and one per user, so each person
/// who asked hears how it went.
pub fn refetch_key(feed_id: i64, user: i64) -> String {
    format!("{}:force:{user}", refresh_key(feed_id))
}

/// Queues a re-fetch of `feed_id` that ignores HTTP caches and tells
/// `user` the result, and wakes the worker. One per feed and user at a
/// time ([`refetch_key`]).
pub async fn enqueue_refetch(s: &AppState, feed_id: i64, user: i64) -> ApiResult<()> {
    let payload = serde_json::to_value(RefreshFeed {
        feed_id,
        force: true,
        report_to: Some(user),
    })
    .expect("serialisable");
    s.store
        .enqueue_job(
            REFRESH_FEED,
            &payload,
            Some(&refetch_key(feed_id, user)),
            None,
        )
        .await?;
    s.job_wakeup.notify_one();
    Ok(())
}

/// Queues a refresh of `feed_id` now (no-op when one is already queued) and
/// wakes the worker.
pub async fn enqueue_refresh(s: &AppState, feed_id: i64) -> ApiResult<()> {
    enqueue_refresh_job(&s.store, feed_id).await?;
    s.job_wakeup.notify_one();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_refresh_key_is_the_one_the_scheduler_skips() {
        assert_eq!(refresh_key(42), format!("{REFRESH_FEED}:42"));
        assert_eq!(refresh_key(42), lumen_store::refresh_job_key(42));
    }
}
