//! Feeds are shared: a URL is stored and fetched once, however many users
//! follow it. Per-user presentation lives in
//! [`subscriptions`](crate::subscriptions).

use chrono::{DateTime, Utc};
use serde::Serialize;

use crate::{Store, StoreResult, expect_one};

/// A feed and its fetch state.
#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct Feed {
    pub id: i64,
    pub url: String,
    pub site_url: Option<String>,
    pub title: Option<String>,
    pub description: Option<String>,
    pub image: Option<String>,
    pub language: Option<String>,
    pub etag: Option<String>,
    pub last_modified: Option<String>,
    pub ttl_minutes: Option<i32>,
    pub next_check_at: DateTime<Utc>,
    pub last_checked_at: Option<DateTime<Utc>>,
    pub last_success_at: Option<DateTime<Utc>>,
    pub error_count: i32,
    pub error_since: Option<DateTime<Utc>>,
    pub last_error: Option<String>,
    pub created_at: DateTime<Utc>,
}

/// What a successful fetch learned about the feed. `None` metadata fields keep
/// the stored value.
#[derive(Debug, Clone, Default)]
pub struct FetchSuccess {
    pub title: Option<String>,
    pub site_url: Option<String>,
    pub description: Option<String>,
    pub image: Option<String>,
    pub language: Option<String>,
    pub ttl_minutes: Option<i32>,
    pub etag: Option<String>,
    pub last_modified: Option<String>,
    pub next_check_at: DateTime<Utc>,
}

/// A failed fetch: the message and when to try again (the caller computes the
/// backoff from [`Feed::error_count`]).
#[derive(Debug, Clone)]
pub struct FetchError {
    pub message: String,
    pub next_check_at: DateTime<Utc>,
}

const FEED_COLUMNS: &str = "id, url, site_url, title, description, image, language, etag, \
     last_modified, ttl_minutes, next_check_at, last_checked_at, last_success_at, error_count, \
     error_since, last_error, created_at";

impl Store {
    /// Returns the feed for `url`, creating it when no one follows it yet.
    /// A new feed is due for its first check immediately.
    pub async fn upsert_feed(&self, url: &str) -> StoreResult<Feed> {
        Ok(sqlx::query_as(sql!(
            "INSERT INTO feeds (url) VALUES ($1)
             ON CONFLICT (url) DO UPDATE SET url = EXCLUDED.url
             RETURNING {FEED_COLUMNS}"
        ))
        .bind(url)
        .fetch_one(&self.pool)
        .await?)
    }

    pub async fn feed(&self, id: i64) -> StoreResult<Feed> {
        Ok(
            sqlx::query_as(sql!("SELECT {FEED_COLUMNS} FROM feeds WHERE id = $1"))
                .bind(id)
                .fetch_one(&self.pool)
                .await?,
        )
    }

    pub async fn feed_by_url(&self, url: &str) -> StoreResult<Option<Feed>> {
        Ok(
            sqlx::query_as(sql!("SELECT {FEED_COLUMNS} FROM feeds WHERE url = $1"))
                .bind(url)
                .fetch_optional(&self.pool)
                .await?,
        )
    }

    /// Ids of feeds that are due for a check and have at least one subscriber,
    /// most overdue first.
    pub async fn due_feed_ids(&self, limit: i64) -> StoreResult<Vec<i64>> {
        Ok(sqlx::query_scalar(
            "SELECT f.id FROM feeds f
             WHERE f.next_check_at <= now()
               AND EXISTS (SELECT 1 FROM subscriptions s WHERE s.feed_id = f.id)
             ORDER BY f.next_check_at LIMIT $1",
        )
        .bind(limit)
        .fetch_all(&self.pool)
        .await?)
    }

    /// Records a fetch that returned a body (new or unchanged entries alike)
    /// and clears the error state.
    pub async fn record_fetch_success(&self, id: i64, ok: &FetchSuccess) -> StoreResult<()> {
        expect_one(
            sqlx::query(
                "UPDATE feeds SET
                    title = COALESCE($2, title),
                    site_url = COALESCE($3, site_url),
                    description = COALESCE($4, description),
                    image = COALESCE($5, image),
                    language = COALESCE($6, language),
                    ttl_minutes = $7,
                    etag = $8,
                    last_modified = $9,
                    next_check_at = $10,
                    last_checked_at = now(),
                    last_success_at = now(),
                    error_count = 0, error_since = NULL, last_error = NULL
                 WHERE id = $1",
            )
            .bind(id)
            .bind(&ok.title)
            .bind(&ok.site_url)
            .bind(&ok.description)
            .bind(&ok.image)
            .bind(&ok.language)
            .bind(ok.ttl_minutes)
            .bind(&ok.etag)
            .bind(&ok.last_modified)
            .bind(ok.next_check_at)
            .execute(&self.pool)
            .await?,
        )
    }

    /// Records a `304 Not Modified`: a success that changes nothing else.
    pub async fn record_not_modified(
        &self,
        id: i64,
        next_check_at: DateTime<Utc>,
    ) -> StoreResult<()> {
        expect_one(
            sqlx::query(
                "UPDATE feeds SET next_check_at = $2, last_checked_at = now(),
                    last_success_at = now(), error_count = 0, error_since = NULL,
                    last_error = NULL
                 WHERE id = $1",
            )
            .bind(id)
            .bind(next_check_at)
            .execute(&self.pool)
            .await?,
        )
    }

    /// Records a failed fetch and returns the new consecutive error count.
    pub async fn record_fetch_error(&self, id: i64, err: &FetchError) -> StoreResult<i32> {
        Ok(sqlx::query_scalar(
            "UPDATE feeds SET next_check_at = $2, last_checked_at = now(),
                error_count = error_count + 1, error_since = COALESCE(error_since, now()),
                last_error = $3
             WHERE id = $1 RETURNING error_count",
        )
        .bind(id)
        .bind(err.next_check_at)
        .bind(&err.message)
        .fetch_one(&self.pool)
        .await?)
    }

    /// When the feed's newest entries were published (newest first), to
    /// estimate how often it posts.
    pub async fn recent_entry_times(
        &self,
        feed_id: i64,
        limit: i64,
    ) -> StoreResult<Vec<DateTime<Utc>>> {
        Ok(sqlx::query_scalar(
            "SELECT sort_at FROM entries WHERE feed_id = $1
             ORDER BY sort_at DESC, id DESC LIMIT $2",
        )
        .bind(feed_id)
        .bind(limit)
        .fetch_all(&self.pool)
        .await?)
    }

    /// Makes a feed due now (a user asked for a refresh).
    pub async fn make_feed_due(&self, id: i64) -> StoreResult<()> {
        expect_one(
            sqlx::query("UPDATE feeds SET next_check_at = now() WHERE id = $1")
                .bind(id)
                .execute(&self.pool)
                .await?,
        )
    }

    /// Deletes feeds nobody follows, unless one is in a list or someone
    /// starred or saved one of their entries for later. Returns how many were
    /// deleted.
    pub async fn delete_orphan_feeds(&self) -> StoreResult<u64> {
        let done = sqlx::query(
            "DELETE FROM feeds f
             WHERE NOT EXISTS (SELECT 1 FROM subscriptions s WHERE s.feed_id = f.id)
               AND NOT EXISTS (SELECT 1 FROM list_feeds lf WHERE lf.feed_id = f.id)
               AND NOT EXISTS (
                   SELECT 1 FROM entries e JOIN entry_states st ON st.entry_id = e.id
                   WHERE e.feed_id = f.id
                     AND (st.starred_at IS NOT NULL OR st.read_later_at IS NOT NULL))",
        )
        .execute(&self.pool)
        .await?;
        Ok(done.rows_affected())
    }
}

#[cfg(test)]
mod tests {
    use chrono::Duration;

    use super::*;
    use crate::{NewSubscription, test_support::user};

    #[sqlx::test(migrator = "crate::MIGRATOR")]
    async fn one_row_per_url(pool: sqlx::PgPool) {
        let store = Store::from_pool(pool);
        let a = store.upsert_feed("https://example.com/feed").await.unwrap();
        let b = store.upsert_feed("https://example.com/feed").await.unwrap();
        assert_eq!(a.id, b.id);
    }

    #[sqlx::test(migrator = "crate::MIGRATOR")]
    async fn due_only_with_subscribers_and_error_counting(pool: sqlx::PgPool) {
        let store = Store::from_pool(pool);
        let feed = store.upsert_feed("https://example.com/feed").await.unwrap();
        assert!(store.due_feed_ids(10).await.unwrap().is_empty());

        let u = user(&store, "a@example.com").await;
        store
            .subscribe(u.id, feed.id, &NewSubscription::default())
            .await
            .unwrap();
        assert_eq!(store.due_feed_ids(10).await.unwrap(), vec![feed.id]);

        let later = Utc::now() + Duration::hours(1);
        let err = FetchError {
            message: "boom".into(),
            next_check_at: later,
        };
        assert_eq!(store.record_fetch_error(feed.id, &err).await.unwrap(), 1);
        assert_eq!(store.record_fetch_error(feed.id, &err).await.unwrap(), 2);
        assert!(store.due_feed_ids(10).await.unwrap().is_empty());

        let ok = FetchSuccess {
            title: Some("Example".into()),
            etag: Some("\"v1\"".into()),
            next_check_at: later,
            ..Default::default()
        };
        store.record_fetch_success(feed.id, &ok).await.unwrap();
        let feed = store.feed(feed.id).await.unwrap();
        assert_eq!(feed.error_count, 0);
        assert_eq!(feed.title.as_deref(), Some("Example"));
        assert_eq!(feed.etag.as_deref(), Some("\"v1\""));
        assert!(feed.last_error.is_none());
    }

    #[sqlx::test(migrator = "crate::MIGRATOR")]
    async fn orphans_are_deleted_unless_starred(pool: sqlx::PgPool) {
        let store = Store::from_pool(pool);
        store.upsert_feed("https://a.example/feed").await.unwrap();
        assert_eq!(store.delete_orphan_feeds().await.unwrap(), 1);
    }
}
