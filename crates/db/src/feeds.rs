//! Feed repository.

pub use lumen_types::FeedPatch;
use sqlx::AssertSqlSafe;

use crate::{Db, DbError, DbResult, Feed, ViewType, now_ms};

const FEED_COLS: &str = "id, url, site_url, title, custom_title, description, image, language,
    folder_id, sort_order, view_type, etag, last_modified, ttl, refresh_interval_override,
    next_check_at, error_count, last_error, error_since, last_checked_at, last_success_at, is_rsshub,
    rsshub_route, websub_hub, paused, settings_json AS settings, created_at, unsubscribed_at,
    previous_url";

#[derive(Debug, Clone, Default)]
pub struct NewFeed {
    /// The owner.
    pub user_id: i64,
    pub url: String,
    pub site_url: Option<String>,
    pub title: Option<String>,
    pub custom_title: Option<String>,
    pub description: Option<String>,
    pub image: Option<String>,
    pub language: Option<String>,
    pub folder_id: Option<i64>,
    pub view_type: ViewType,
    pub is_rsshub: bool,
    pub rsshub_route: Option<String>,
}

/// Metadata learned from a successful fetch.
#[derive(Debug, Clone, Default)]
pub struct FeedFetchMeta {
    pub title: Option<String>,
    pub site_url: Option<String>,
    pub description: Option<String>,
    pub image: Option<String>,
    pub language: Option<String>,
    pub ttl: Option<i64>,
    pub websub_hub: Option<String>,
    pub websub_topic: Option<String>,
    pub etag: Option<String>,
    pub last_modified: Option<String>,
}

impl Db {
    /// Entry counts and posting rate per feed (last 30 days).
    pub async fn feed_stats(&self, uid: i64) -> DbResult<Vec<lumen_types::FeedStats>> {
        let since = now_ms() - 30 * 86_400_000;
        Ok(sqlx::query_as(
            "SELECT feed_id, COUNT(*) AS entries,
                CAST(SUM(CASE WHEN COALESCE(published_at, inserted_at) >= ?1 THEN 1 ELSE 0 END) AS REAL) * 7.0 / 30.0 AS per_week,
                MAX(COALESCE(published_at, inserted_at)) AS latest_at
             FROM entries WHERE feed_id IS NOT NULL AND user_id = ?2 GROUP BY feed_id",
        )
        .bind(since)
        .bind(uid)
        .fetch_all(&self.pool)
        .await?)
    }

    pub async fn feeds(&self, uid: i64) -> DbResult<Vec<Feed>> {
        Ok(sqlx::query_as::<_, Feed>(AssertSqlSafe(format!(
            "SELECT {FEED_COLS} FROM feeds WHERE user_id = ? AND unsubscribed_at IS NULL ORDER BY sort_order, COALESCE(custom_title, title, url) COLLATE NOCASE"
        )))
        .bind(uid)
        .fetch_all(&self.pool)
        .await?)
    }

    pub async fn feed(&self, id: i64) -> DbResult<Feed> {
        sqlx::query_as::<_, Feed>(AssertSqlSafe(format!(
            "SELECT {FEED_COLS} FROM feeds WHERE id = ?"
        )))
        .bind(id)
        .fetch_optional(&self.pool)
        .await?
        .ok_or(DbError::NotFound)
    }

    pub async fn feed_by_url(&self, uid: i64, url: &str) -> DbResult<Option<Feed>> {
        Ok(sqlx::query_as::<_, Feed>(AssertSqlSafe(format!(
            "SELECT {FEED_COLS} FROM feeds WHERE user_id IS ? AND url = ?"
        )))
        .bind(uid)
        .bind(url)
        .fetch_optional(&self.pool)
        .await?)
    }

    /// Feeds due for a refresh, oldest-due first.
    pub async fn due_feeds(&self, now: i64, limit: i64) -> DbResult<Vec<Feed>> {
        Ok(sqlx::query_as::<_, Feed>(AssertSqlSafe(format!(
            "SELECT {FEED_COLS} FROM feeds WHERE paused = 0 AND unsubscribed_at IS NULL AND next_check_at <= ?
             ORDER BY next_check_at LIMIT ?"
        )))
        .bind(now)
        .bind(limit)
        .fetch_all(&self.pool)
        .await?)
    }

    /// Feeds with errors, for the feed-health view.
    pub async fn broken_feeds(&self, uid: i64) -> DbResult<Vec<Feed>> {
        Ok(sqlx::query_as::<_, Feed>(AssertSqlSafe(format!(
            "SELECT {FEED_COLS} FROM feeds WHERE user_id = ? AND error_count > 0 AND unsubscribed_at IS NULL ORDER BY error_count DESC, last_checked_at DESC"
        )))
        .bind(uid)
        .fetch_all(&self.pool)
        .await?)
    }

    /// Feed ids inside a folder subtree.
    pub async fn feed_ids_in_folder(&self, folder_id: i64) -> DbResult<Vec<i64>> {
        Ok(sqlx::query_scalar(
            "WITH RECURSIVE sub(id) AS (
                 SELECT ?1 UNION ALL SELECT f.id FROM folders f JOIN sub ON f.parent_id = sub.id
             ) SELECT id FROM feeds WHERE unsubscribed_at IS NULL AND folder_id IN (SELECT id FROM sub)",
        )
        .bind(folder_id)
        .fetch_all(&self.pool)
        .await?)
    }

    /// Insert a feed, or revive it if it was unsubscribed earlier (its saved
    /// entries are kept and it becomes a normal subscription again).
    pub async fn insert_feed(&self, f: NewFeed) -> DbResult<Feed> {
        let existing = self.feed_by_url(f.user_id, &f.url).await?;
        if let Some(e) = &existing
            && e.unsubscribed_at.is_none()
        {
            return Err(DbError::Conflict(format!(
                "already subscribed to {}",
                f.url
            )));
        }
        if let Some(folder) = f.folder_id {
            self.owns("folders", folder, f.user_id).await?;
        }
        let next: f64 = sqlx::query_scalar(
            "SELECT COALESCE(MAX(sort_order), 0.0) + 1.0 FROM feeds WHERE folder_id IS ? AND user_id = ?",
        )
        .bind(f.folder_id)
        .bind(f.user_id)
        .fetch_one(&self.pool)
        .await?;
        if let Some(old) = existing {
            sqlx::query(
                "UPDATE feeds SET unsubscribed_at = NULL, paused = 0, next_check_at = 0,
                     error_count = 0, last_error = NULL, folder_id = ?, sort_order = ?,
                     view_type = ?, custom_title = ?,
                     title = COALESCE(?, title), site_url = COALESCE(?, site_url),
                     description = COALESCE(?, description), image = COALESCE(?, image),
                     language = COALESCE(?, language)
                 WHERE id = ?",
            )
            .bind(f.folder_id)
            .bind(next)
            .bind(f.view_type.as_i64())
            .bind(f.custom_title)
            .bind(f.title)
            .bind(f.site_url)
            .bind(f.description)
            .bind(f.image)
            .bind(f.language)
            .bind(old.id)
            .execute(&self.pool)
            .await?;
            return self.feed(old.id).await;
        }
        let id = sqlx::query(
            "INSERT INTO feeds (user_id, url, site_url, title, custom_title, description, image, language,
                 folder_id, sort_order, view_type, is_rsshub, rsshub_route, created_at)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(f.user_id)
        .bind(&f.url)
        .bind(f.site_url)
        .bind(f.title)
        .bind(f.custom_title)
        .bind(f.description)
        .bind(f.image)
        .bind(f.language)
        .bind(f.folder_id)
        .bind(next)
        .bind(f.view_type.as_i64())
        .bind(f.is_rsshub)
        .bind(f.rsshub_route)
        .bind(now_ms())
        .execute(&self.pool)
        .await?
        .last_insert_rowid();
        self.feed(id).await
    }

    pub async fn update_feed(&self, id: i64, p: FeedPatch) -> DbResult<Feed> {
        let cur = self.feed(id).await?;
        let owner = self.owner_of("feeds", id).await?;
        if let Some(Some(folder)) = p.folder_id
            && self.owner_of("folders", folder).await? != owner
        {
            return Err(DbError::NotFound);
        }
        let folder_id = p.folder_id.unwrap_or(cur.folder_id);
        let sort_order =
            match p.sort_order {
                Some(s) => s,
                None if folder_id != cur.folder_id => sqlx::query_scalar(
                    "SELECT COALESCE(MAX(sort_order), 0.0) + 1.0 FROM feeds WHERE folder_id IS ? AND user_id IS ?",
                )
                .bind(folder_id)
                .bind(owner)
                .fetch_one(&self.pool)
                .await?,
                None => cur.sort_order,
            };
        let interval = p
            .refresh_interval_override
            .unwrap_or(cur.refresh_interval_override);
        if matches!(interval, Some(s) if s < 60) {
            return Err(DbError::Invalid(
                "refresh interval must be at least 60 seconds".into(),
            ));
        }
        let custom_title = p
            .custom_title
            .unwrap_or(cur.custom_title)
            .map(|t| t.trim().to_string())
            .filter(|t| !t.is_empty());
        sqlx::query(
            "UPDATE feeds SET custom_title = ?, folder_id = ?, sort_order = ?, view_type = ?,
                 refresh_interval_override = ?, paused = ?, settings_json = ? WHERE id = ?",
        )
        .bind(custom_title)
        .bind(folder_id)
        .bind(sort_order)
        .bind(p.view_type.unwrap_or(cur.view_type).as_i64())
        .bind(interval)
        .bind(p.paused.unwrap_or(cur.paused))
        .bind(serde_json::to_string(&p.settings.unwrap_or(cur.settings))?)
        .bind(id)
        .execute(&self.pool)
        .await?;
        self.feed(id).await
    }

    /// Unsubscribe. Starred and read-later entries are kept (the feed row stays,
    /// hidden, so they still show their source); everything else is deleted.
    pub async fn delete_feed(&self, id: i64) -> DbResult<()> {
        let feed = self.feed(id).await?;
        if feed.unsubscribed_at.is_some() {
            return Err(DbError::NotFound);
        }
        let mut tx = self.pool.begin().await?;
        unsubscribe_feeds(&mut tx, &[id]).await?;
        tx.commit().await?;
        Ok(())
    }

    /// Record a successful fetch and schedule the next one.
    pub async fn record_fetch_success(
        &self,
        id: i64,
        meta: FeedFetchMeta,
        next_check_at: i64,
    ) -> DbResult<()> {
        let now = now_ms();
        sqlx::query(
            "UPDATE feeds SET
                 title = COALESCE(?, title), site_url = COALESCE(?, site_url),
                 description = COALESCE(?, description), image = COALESCE(?, image),
                 language = COALESCE(?, language), ttl = ?, websub_hub = COALESCE(?, websub_hub),
                 websub_topic = COALESCE(?, websub_topic),
                 etag = ?, last_modified = ?, error_count = 0, last_error = NULL, error_since = NULL,
                 last_checked_at = ?, last_success_at = ?, next_check_at = ?
             WHERE id = ?",
        )
        .bind(meta.title)
        .bind(meta.site_url)
        .bind(meta.description)
        .bind(meta.image)
        .bind(meta.language)
        .bind(meta.ttl)
        .bind(meta.websub_hub)
        .bind(meta.websub_topic)
        .bind(meta.etag)
        .bind(meta.last_modified)
        .bind(now)
        .bind(now)
        .bind(next_check_at)
        .bind(id)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Record a 304 Not Modified.
    pub async fn record_not_modified(&self, id: i64, next_check_at: i64) -> DbResult<()> {
        let now = now_ms();
        sqlx::query(
            "UPDATE feeds SET error_count = 0, last_error = NULL, error_since = NULL, last_checked_at = ?,
                 last_success_at = ?, next_check_at = ? WHERE id = ?",
        )
        .bind(now)
        .bind(now)
        .bind(next_check_at)
        .bind(id)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Record a failed fetch. Returns the new error count.
    pub async fn record_fetch_error(
        &self,
        id: i64,
        error: &str,
        next_check_at: i64,
    ) -> DbResult<i64> {
        Ok(sqlx::query_scalar(
            "UPDATE feeds SET error_count = error_count + 1, last_error = ?1, last_checked_at = ?2,
                 error_since = COALESCE(error_since, ?2), next_check_at = ?3 WHERE id = ?4
             RETURNING error_count",
        )
        .bind(error)
        .bind(now_ms())
        .bind(next_check_at)
        .bind(id)
        .fetch_one(&self.pool)
        .await?)
    }

    /// Point a feed at its new URL after a permanent redirect. Returns false (and
    /// changes nothing) if another subscription already uses that URL.
    pub async fn migrate_feed_url(&self, id: i64, new_url: &str) -> DbResult<bool> {
        let owner = self.owner_of("feeds", id).await?.unwrap_or(0);
        if self.feed_by_url(owner, new_url).await?.is_some() {
            return Ok(false);
        }
        sqlx::query(
            "UPDATE feeds SET previous_url = url, url = ?, etag = NULL, last_modified = NULL
             WHERE id = ?",
        )
        .bind(new_url)
        .bind(id)
        .execute(&self.pool)
        .await?;
        Ok(true)
    }

    /// Forget HTTP validators (ETag / Last-Modified) so the next fetch is a
    /// full download, and make the feed due now. Used by "Re-fetch feed".
    pub async fn reset_feed_cache(&self, id: i64) -> DbResult<()> {
        let n = sqlx::query(
            "UPDATE feeds SET etag = NULL, last_modified = NULL, next_check_at = 0 WHERE id = ?",
        )
        .bind(id)
        .execute(&self.pool)
        .await?;
        if n.rows_affected() == 0 {
            return Err(DbError::NotFound);
        }
        Ok(())
    }

    /// Feeds hidden from the "All" timeline, by their own setting or one
    /// inherited from a folder.
    pub async fn timeline_hidden_feed_ids(&self, uid: i64) -> DbResult<Vec<i64>> {
        let feeds = self.feeds(uid).await?;
        let mut hidden = vec![];
        let mut folder_cache: std::collections::HashMap<i64, bool> =
            std::collections::HashMap::new();
        for f in feeds {
            if f.settings.hide_from_timeline {
                hidden.push(f.id);
                continue;
            }
            if let Some(fid) = f.folder_id {
                let h = match folder_cache.get(&fid) {
                    Some(h) => *h,
                    None => {
                        let h = self
                            .effective_folder_settings(fid)
                            .await?
                            .hide_from_timeline
                            .unwrap_or(false);
                        folder_cache.insert(fid, h);
                        h
                    }
                };
                if h {
                    hidden.push(f.id);
                }
            }
        }
        Ok(hidden)
    }

    /// Make feeds due immediately (manual refresh).
    pub async fn mark_feeds_due(&self, ids: &[i64]) -> DbResult<()> {
        let mut tx = self.pool.begin().await?;
        for id in ids {
            sqlx::query("UPDATE feeds SET next_check_at = 0 WHERE id = ?")
                .bind(id)
                .execute(&mut *tx)
                .await?;
        }
        tx.commit().await?;
        Ok(())
    }

    /// Publication timestamps of the newest entries of a feed (for adaptive refresh).
    pub async fn recent_publish_times(&self, feed_id: i64, n: i64) -> DbResult<Vec<i64>> {
        Ok(sqlx::query_scalar(
            "SELECT COALESCE(published_at, inserted_at) FROM entries WHERE feed_id = ?
             ORDER BY COALESCE(published_at, inserted_at) DESC LIMIT ?",
        )
        .bind(feed_id)
        .bind(n)
        .fetch_all(&self.pool)
        .await?)
    }
}

/// Shared by unsubscribe and "delete folder with its feeds".
pub(crate) async fn unsubscribe_feeds(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    ids: &[i64],
) -> DbResult<()> {
    let now = now_ms();
    for id in ids {
        sqlx::query(
            "DELETE FROM entries WHERE feed_id = ? AND starred_at IS NULL AND read_later_at IS NULL",
        )
        .bind(id)
        .execute(&mut **tx)
        .await?;
        let kept: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM entries WHERE feed_id = ?")
            .bind(id)
            .fetch_one(&mut **tx)
            .await?;
        if kept == 0 {
            sqlx::query("DELETE FROM feeds WHERE id = ?")
                .bind(id)
                .execute(&mut **tx)
                .await?;
        } else {
            sqlx::query(
                "UPDATE feeds SET unsubscribed_at = ?, paused = 1, folder_id = NULL, etag = NULL,
                     last_modified = NULL, error_count = 0, last_error = NULL WHERE id = ?",
            )
            .bind(now)
            .bind(id)
            .execute(&mut **tx)
            .await?;
        }
    }
    Ok(())
}
