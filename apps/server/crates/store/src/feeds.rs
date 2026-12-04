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
    /// When the feed was stored, or last looked up to be followed while
    /// nobody followed it (the orphan sweep's grace period counts from it).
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

/// `ON CONFLICT (url)` of the feed upserts: a feed nobody follows that is
/// looked up again (to be followed next) counts as new for the orphan sweep,
/// which spares feeds younger than [`ORPHAN_GRACE_MINUTES`].
pub(crate) const ON_CONFLICT_RECLAIM: &str = "ON CONFLICT (url) DO UPDATE SET url = EXCLUDED.url,
         created_at = CASE WHEN EXISTS (SELECT 1 FROM subscriptions s WHERE s.feed_id = feeds.id)
                           THEN feeds.created_at ELSE now() END";

/// Feeds stored (or reclaimed, see above) this recently are never deleted
/// as orphans: storing a feed and subscribing to it are separate steps, and
/// a sweep in between would delete the feed under the subscription.
pub const ORPHAN_GRACE_MINUTES: i32 = 10;

/// What a feed's scheduled refresh job is keyed by (`jobs.dedupe_key`),
/// before the feed's id.
const REFRESH_JOB_KEY_PREFIX: &str = "refresh_feed:";

/// The dedupe key of a feed's scheduled refresh job: one queued per feed.
pub fn refresh_job_key(feed_id: i64) -> String {
    format!("{REFRESH_JOB_KEY_PREFIX}{feed_id}")
}

impl Store {
    /// Returns the feed for `url`, creating it when no one follows it yet.
    /// A new feed is due for its first check immediately.
    pub async fn upsert_feed(&self, url: &str) -> StoreResult<Feed> {
        Ok(sqlx::query_as(sql!(
            "INSERT INTO feeds (url) VALUES ($1)
             {ON_CONFLICT_RECLAIM}
             RETURNING {FEED_COLUMNS}"
        ))
        .bind(url)
        .fetch_one(&self.pool)
        .await?)
    }

    /// The feed stored for `url`, if anyone follows (or followed) it.
    pub async fn feed_by_url(&self, url: &str) -> StoreResult<Option<Feed>> {
        Ok(
            sqlx::query_as(sql!("SELECT {FEED_COLUMNS} FROM feeds WHERE url = $1"))
                .bind(url)
                .fetch_optional(&self.pool)
                .await?,
        )
    }

    /// Returns the page-to-feed feed for `url` (`scrape://…`), creating it
    /// with its page and configuration when it is new. An existing feed
    /// keeps its configuration (the URL is derived from it). A new feed is
    /// named after `title` until its first fetch names it after the page.
    pub async fn upsert_scrape_feed(
        &self,
        url: &str,
        page_url: &str,
        config: &serde_json::Value,
        title: &str,
    ) -> StoreResult<Feed> {
        let mut tx = self.pool.begin().await?;
        let feed: Feed = sqlx::query_as(sql!(
            "INSERT INTO feeds (url, site_url, title) VALUES ($1, $2, $3)
             {ON_CONFLICT_RECLAIM}
             RETURNING {FEED_COLUMNS}"
        ))
        .bind(url)
        .bind(page_url)
        .bind(title)
        .fetch_one(&mut *tx)
        .await?;
        sqlx::query(
            "INSERT INTO feed_scrapes (feed_id, page_url, config) VALUES ($1, $2, $3)
             ON CONFLICT (feed_id) DO NOTHING",
        )
        .bind(feed.id)
        .bind(page_url)
        .bind(config)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(feed)
    }

    /// The page and configuration of a page-to-feed feed; `None` for other
    /// feeds.
    pub async fn feed_scrape(
        &self,
        feed_id: i64,
    ) -> StoreResult<Option<(String, serde_json::Value)>> {
        Ok(
            sqlx::query_as("SELECT page_url, config FROM feed_scrapes WHERE feed_id = $1")
                .bind(feed_id)
                .fetch_optional(&self.pool)
                .await?,
        )
    }

    pub async fn feed(&self, id: i64) -> StoreResult<Feed> {
        Ok(
            sqlx::query_as(sql!("SELECT {FEED_COLUMNS} FROM feeds WHERE id = $1"))
                .bind(id)
                .fetch_one(&self.pool)
                .await?,
        )
    }

    /// Ids of feeds that are due for a check and have at least one subscriber
    /// who hasn't paused it, most overdue first. Feeds whose refresh is
    /// already queued (a job keyed [`refresh_job_key`]) are left out: they
    /// stay due until it runs, and a batch full of them would keep every
    /// other due feed waiting.
    pub async fn due_feed_ids(&self, limit: i64) -> StoreResult<Vec<i64>> {
        Ok(sqlx::query_scalar(
            "SELECT f.id FROM feeds f
             WHERE f.next_check_at <= now()
               AND EXISTS (SELECT 1 FROM subscriptions s WHERE s.feed_id = f.id AND NOT s.paused)
               AND NOT EXISTS (SELECT 1 FROM jobs j WHERE j.dedupe_key = $2 || f.id)
             ORDER BY f.next_check_at LIMIT $1",
        )
        .bind(limit)
        .bind(REFRESH_JOB_KEY_PREFIX)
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

    /// Stores the title and site a fetch found (kept when `None`), ahead of
    /// [`Store::record_fetch_success`]: rules run on the new entries see
    /// the feed as this fetch describes it.
    pub async fn record_feed_title(
        &self,
        id: i64,
        title: Option<&str>,
        site_url: Option<&str>,
    ) -> StoreResult<()> {
        expect_one(
            sqlx::query(
                "UPDATE feeds SET title = COALESCE($2, title), site_url = COALESCE($3, site_url)
                 WHERE id = $1",
            )
            .bind(id)
            .bind(title)
            .bind(site_url)
            .execute(&self.pool)
            .await?,
        )
    }

    /// Names a feed that has no name yet (`title`, from an OPML import's
    /// outline), so it isn't listed by its address until a fetch names it.
    /// A fetch that finds the feed's own title replaces it; a named feed
    /// keeps its name.
    pub async fn seed_feed_title(&self, id: i64, title: &str) -> StoreResult<()> {
        sqlx::query("UPDATE feeds SET title = $2 WHERE id = $1 AND title IS NULL")
            .bind(id)
            .bind(title)
            .execute(&self.pool)
            .await?;
        Ok(())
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

    /// Deletes feeds nobody follows, unless someone starred, saved for
    /// later or highlighted one of their entries, or the feed was stored in
    /// the last [`ORPHAN_GRACE_MINUTES`] (about to be followed).
    /// Returns how many were deleted.
    pub async fn delete_orphan_feeds(&self) -> StoreResult<u64> {
        let done = sqlx::query(
            "DELETE FROM feeds f
             WHERE f.created_at < now() - make_interval(mins => $1)
               AND NOT EXISTS (SELECT 1 FROM subscriptions s WHERE s.feed_id = f.id)
               AND NOT EXISTS (
                   SELECT 1 FROM entries e JOIN entry_states st ON st.entry_id = e.id
                   WHERE e.feed_id = f.id
                     AND (st.starred_at IS NOT NULL OR st.read_later_at IS NOT NULL))
               AND NOT EXISTS (
                   SELECT 1 FROM entries e JOIN highlights h ON h.entry_id = e.id
                   WHERE e.feed_id = f.id)",
        )
        .bind(ORPHAN_GRACE_MINUTES)
        .execute(&self.pool)
        .await?;
        Ok(done.rows_affected())
    }
}

#[cfg(test)]
mod tests {
    use chrono::Duration;

    use super::*;
    use crate::{
        NewSubscription,
        test_support::{age_feeds, user},
    };

    #[sqlx::test(migrator = "crate::MIGRATOR")]
    async fn one_row_per_url(pool: sqlx::PgPool) {
        let store = Store::from_pool(pool);
        let a = store.upsert_feed("https://example.com/feed").await.unwrap();
        let b = store.upsert_feed("https://example.com/feed").await.unwrap();
        assert_eq!(a.id, b.id);
    }

    #[sqlx::test(migrator = "crate::MIGRATOR")]
    async fn a_seeded_title_lasts_until_a_fetch_names_the_feed(pool: sqlx::PgPool) {
        let store = Store::from_pool(pool);
        let feed = store.upsert_feed("https://example.com/feed").await.unwrap();
        store.seed_feed_title(feed.id, "From OPML").await.unwrap();
        assert_eq!(
            store.feed(feed.id).await.unwrap().title.as_deref(),
            Some("From OPML")
        );
        // A second seed doesn't rename it.
        store.seed_feed_title(feed.id, "Another").await.unwrap();
        assert_eq!(
            store.feed(feed.id).await.unwrap().title.as_deref(),
            Some("From OPML")
        );
        store
            .record_feed_title(feed.id, Some("Its own"), None)
            .await
            .unwrap();
        store.seed_feed_title(feed.id, "Later OPML").await.unwrap();
        assert_eq!(
            store.feed(feed.id).await.unwrap().title.as_deref(),
            Some("Its own")
        );
    }

    #[sqlx::test(migrator = "crate::MIGRATOR")]
    async fn due_only_with_subscribers_and_error_counting(pool: sqlx::PgPool) {
        let store = Store::from_pool(pool);
        let feed = store.upsert_feed("https://example.com/feed").await.unwrap();
        assert!(store.due_feed_ids(10).await.unwrap().is_empty());

        let u = user(&store, "alpha").await;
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
    async fn scrape_feeds_keep_their_first_configuration(pool: sqlx::PgPool) {
        let store = Store::from_pool(pool);
        let cfg = serde_json::json!({"item": "li"});
        let a = store
            .upsert_scrape_feed("scrape://abc", "https://a.example/news", &cfg, "a.example")
            .await
            .unwrap();
        assert_eq!(a.site_url.as_deref(), Some("https://a.example/news"));
        assert_eq!(a.title.as_deref(), Some("a.example"));
        let other = serde_json::json!({"item": "article"});
        let b = store
            .upsert_scrape_feed("scrape://abc", "https://b.example/", &other, "b.example")
            .await
            .unwrap();
        assert_eq!(a.id, b.id);
        let (page, config) = store.feed_scrape(a.id).await.unwrap().unwrap();
        assert_eq!((page.as_str(), config), ("https://a.example/news", cfg));
        assert_eq!(
            store
                .feed_by_url("scrape://abc")
                .await
                .unwrap()
                .map(|f| f.id),
            Some(a.id)
        );
        let plain = store.upsert_feed("https://a.example/feed").await.unwrap();
        assert!(store.feed_scrape(plain.id).await.unwrap().is_none());
        // Deleting the feed deletes its configuration.
        age_feeds(&store).await;
        assert_eq!(store.delete_orphan_feeds().await.unwrap(), 2);
        assert!(store.feed_scrape(a.id).await.unwrap().is_none());
    }

    #[sqlx::test(migrator = "crate::MIGRATOR")]
    async fn orphans_are_deleted_unless_starred(pool: sqlx::PgPool) {
        let store = Store::from_pool(pool);
        store.upsert_feed("https://a.example/feed").await.unwrap();
        age_feeds(&store).await;
        assert_eq!(store.delete_orphan_feeds().await.unwrap(), 1);
    }

    #[sqlx::test(migrator = "crate::MIGRATOR")]
    async fn the_sweep_spares_feeds_about_to_be_followed(pool: sqlx::PgPool) {
        let store = Store::from_pool(pool);
        let u = user(&store, "alpha").await;
        // Stored a moment ago, not followed yet (subscribing comes next):
        // the hourly sweep in between leaves it.
        let new = store.upsert_feed("https://new.example/feed").await.unwrap();
        assert_eq!(store.delete_orphan_feeds().await.unwrap(), 0);
        store
            .subscribe(u.id, new.id, &NewSubscription::default())
            .await
            .unwrap();
        // A feed nobody has followed for a while, looked up again to follow
        // (an undone unsubscribe): spared too.
        let old = store.upsert_feed("https://old.example/feed").await.unwrap();
        age_feeds(&store).await;
        let again = store.upsert_feed("https://old.example/feed").await.unwrap();
        assert_eq!(again.id, old.id);
        assert_eq!(store.delete_orphan_feeds().await.unwrap(), 0);
        store
            .subscribe(u.id, old.id, &NewSubscription::default())
            .await
            .unwrap();
        // Once the grace is over, an unfollowed feed goes; a followed one's
        // lookups don't touch it.
        store
            .upsert_feed("https://gone.example/feed")
            .await
            .unwrap();
        age_feeds(&store).await;
        store.upsert_feed("https://new.example/feed").await.unwrap();
        assert_eq!(store.delete_orphan_feeds().await.unwrap(), 1);
        assert!(
            store
                .feed_by_url("https://gone.example/feed")
                .await
                .unwrap()
                .is_none()
        );
        let followed = store.feed(new.id).await.unwrap();
        assert!(followed.created_at < Utc::now() - Duration::hours(1));
    }

    #[sqlx::test(migrator = "crate::MIGRATOR")]
    async fn feeds_already_queued_dont_fill_the_due_batch(pool: sqlx::PgPool) {
        let store = Store::from_pool(pool);
        let u = user(&store, "alpha").await;
        let mut feeds = Vec::new();
        for (n, overdue) in [(1, 3), (2, 2), (3, 1)] {
            let feed = store
                .upsert_feed(&format!("https://example.com/{n}"))
                .await
                .unwrap();
            store
                .subscribe(u.id, feed.id, &NewSubscription::default())
                .await
                .unwrap();
            store
                .record_not_modified(feed.id, Utc::now() - Duration::hours(overdue))
                .await
                .unwrap();
            feeds.push(feed.id);
        }
        assert_eq!(store.due_feed_ids(2).await.unwrap(), feeds[..2]);
        // The most overdue one's refresh is queued (say, waiting for a busy
        // host): the batch goes on to the next due feeds.
        store
            .enqueue_job(
                "refresh_feed",
                &serde_json::json!({}),
                Some(&refresh_job_key(feeds[0])),
                None,
            )
            .await
            .unwrap();
        assert_eq!(store.due_feed_ids(2).await.unwrap(), feeds[1..]);
        // Another kind of job for it (a re-fetch someone asked for) doesn't count.
        store
            .enqueue_job(
                "refresh_feed",
                &serde_json::json!({}),
                Some(&format!("{}:force", refresh_job_key(feeds[1]))),
                None,
            )
            .await
            .unwrap();
        assert_eq!(store.due_feed_ids(2).await.unwrap(), feeds[1..]);
    }
}
