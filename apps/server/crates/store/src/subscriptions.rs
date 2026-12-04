//! A user following a shared feed: their title, folder, view and order.

use std::collections::{HashMap, HashSet};

use chrono::{DateTime, Utc};
use serde::Serialize;

use crate::{Store, StoreError, StoreResult, entries::has_picture, expect_one};

/// A subscription with its feed's details and the user's unread count.
#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Subscription {
    pub id: i64,
    pub feed_id: i64,
    pub folder_id: Option<i64>,
    /// The user's title, else the feed's own, else its URL.
    pub title: String,
    pub custom_title: Option<String>,
    pub url: String,
    pub site_url: Option<String>,
    pub image: Option<String>,
    /// 0 articles, 1 social, 2 pictures, 3 videos, 4 audio, 5 notifications.
    pub view_type: i16,
    pub sort_order: f64,
    pub created_at: DateTime<Utc>,
    /// Unread entries; in Pictures (2) only those with a picture, as its
    /// timeline lists them (`with_pictures`).
    pub unread_count: i64,
    pub last_success_at: Option<DateTime<Utc>>,
    /// When the server last tried to fetch the feed.
    pub last_checked_at: Option<DateTime<Utc>>,
    pub error_count: i32,
    /// When the current run of failures started.
    pub error_since: Option<DateTime<Utc>>,
    pub last_error: Option<String>,
    /// Seconds between checks; `None` follows the folder, else automatic.
    pub refresh_interval_secs: Option<i32>,
    /// Not fetched while paused (unless another subscriber still follows
    /// the feed).
    pub paused: bool,
    /// Fetch the article from the website for new entries; `None` follows
    /// the folder.
    pub full_text: Option<bool>,
    /// Hidden (its own setting; a hidden folder hides it too): left out of
    /// every answer unless the session unlocked hidden feeds.
    pub hidden: bool,
    /// Rules' "notify me" stays silent for this feed.
    pub mute_notifications: bool,
}

#[derive(Debug, Clone, Default)]
pub struct NewSubscription {
    pub folder_id: Option<i64>,
    pub custom_title: Option<String>,
    pub view_type: i16,
}

/// A subscription to follow again, with every setting (undoing an
/// unsubscribe, [`Store::restore_subscriptions`]).
#[derive(Debug, Clone, Default)]
pub struct RestoredSubscription {
    /// The feed's address.
    pub url: String,
    /// Kept only when it is one of the user's folders of `view_type`'s
    /// category; otherwise the top level.
    pub folder_id: Option<i64>,
    pub custom_title: Option<String>,
    pub view_type: i16,
    /// `None`: after everything before it.
    pub sort_order: Option<f64>,
    pub refresh_interval_secs: Option<i32>,
    pub paused: bool,
    pub full_text: Option<bool>,
    pub hidden: bool,
    pub mute_notifications: bool,
}

/// A partial update; `None` leaves a field as it is. The nested options set a
/// nullable field to a value (`Some(Some(_))`) or clear it (`Some(None)`).
#[derive(Debug, Clone, Default)]
pub struct SubscriptionPatch {
    pub custom_title: Option<Option<String>>,
    pub folder_id: Option<Option<i64>>,
    pub view_type: Option<i16>,
    pub sort_order: Option<f64>,
    pub refresh_interval_secs: Option<Option<i32>>,
    pub paused: Option<bool>,
    pub full_text: Option<Option<bool>>,
    pub hidden: Option<bool>,
    pub mute_notifications: Option<bool>,
}

impl SubscriptionPatch {
    /// Whether the patch can change how often a feed is checked.
    fn touches_schedule(&self) -> bool {
        self.refresh_interval_secs.is_some() || self.folder_id.is_some() || self.paused.is_some()
    }
}

/// Shortest and longest refresh interval a user may ask for, in seconds.
pub const REFRESH_INTERVAL_SECS: std::ops::RangeInclusive<i32> = 60..=604_800;

/// Why a feed can't go into a folder.
const OTHER_CATEGORY: &str = "a folder holds only feeds of its own category";

/// Most subscriptions one bulk change may name.
pub const MAX_BULK: usize = 1000;

/// A feed's activity, for the feed manager.
#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct SubscriptionStats {
    pub subscription_id: i64,
    pub feed_id: i64,
    /// Entries in the last 30 days.
    pub entries_30d: i64,
    /// When the newest entry was published (timeline time).
    pub latest_at: Option<DateTime<Utc>>,
}

/// How subscribers want a feed refreshed, combined: the shortest interval
/// any active subscription asks for, and whether all of them ask for one
/// (otherwise the automatic schedule still applies to the others).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RefreshOverride {
    pub shortest_secs: Option<i64>,
    pub all_set: bool,
}

/// Subscriptions with feed details and unread counts. Callers bind the user
/// id as `$1`. Unread = the feed's entries minus those this user read or
/// hid, counted once per query (grouped) rather than probing every entry's
/// state per subscription: about 40 ms instead of 950 ms for 200 feeds and
/// 100,000 entries. A Pictures subscription counts only entries with a
/// picture, the ones its timeline lists, probing each one's state: about
/// 1.5 ms more per Pictures feed of 500 entries.
const SUBSCRIPTION_SELECT: &str = concat!(
    "
    WITH done AS (
        SELECT e.feed_id, count(*) AS n
        FROM entry_states st JOIN entries e ON e.id = st.entry_id
        WHERE st.user_id = $1 AND (st.read_at IS NOT NULL OR st.hidden_at IS NOT NULL)
        GROUP BY e.feed_id)
    SELECT s.id, s.feed_id, s.folder_id,
           COALESCE(NULLIF(s.custom_title, ''), NULLIF(f.title, ''), f.url) AS title,
           s.custom_title, f.url, f.site_url, f.image, s.view_type, s.sort_order, s.created_at,
           CASE WHEN s.view_type = 2 THEN
               (SELECT count(*) FROM entries e
                WHERE e.feed_id = s.feed_id AND ",
    has_picture!(),
    "
                  AND NOT EXISTS (SELECT 1 FROM entry_states x
                                  WHERE x.user_id = $1 AND x.entry_id = e.id
                                    AND (x.read_at IS NOT NULL OR x.hidden_at IS NOT NULL)))
           ELSE GREATEST((SELECT count(*) FROM entries e WHERE e.feed_id = s.feed_id)
                         - COALESCE(d.n, 0), 0)
           END AS unread_count,
           f.last_success_at, f.last_checked_at, f.error_count, f.error_since, f.last_error,
           s.refresh_interval_secs, s.paused, s.full_text, s.hidden,
           s.mute_notifications
    FROM subscriptions s JOIN feeds f ON f.id = s.feed_id
    LEFT JOIN done d ON d.feed_id = s.feed_id"
);

impl Store {
    /// Subscribes `user_id` to a feed. Fails with `Conflict` when already
    /// subscribed and `Invalid` when the folder isn't the user's or holds
    /// another category.
    pub async fn subscribe(
        &self,
        user_id: i64,
        feed_id: i64,
        new: &NewSubscription,
    ) -> StoreResult<Subscription> {
        self.subscribe_hidden(user_id, feed_id, new, false).await
    }

    /// [`Store::subscribe`], hidden from the start when `hidden`: one
    /// statement, so a session with hidden feeds locked never sees the new
    /// subscription in between.
    pub async fn subscribe_hidden(
        &self,
        user_id: i64,
        feed_id: i64,
        new: &NewSubscription,
        hidden: bool,
    ) -> StoreResult<Subscription> {
        self.check_folder(user_id, new.folder_id).await?;
        crate::folders::check_category(new.view_type)?;
        if self
            .folder_category(user_id, new.folder_id)
            .await?
            .is_some_and(|c| c != new.view_type)
        {
            return Err(StoreError::Invalid(OTHER_CATEGORY.into()));
        }
        let id: i64 = sqlx::query_scalar(
            "INSERT INTO subscriptions (user_id, feed_id, folder_id, custom_title, view_type,
                                        sort_order, hidden)
             VALUES ($1, $2, $3, NULLIF($4, ''), $5,
                     (SELECT COALESCE(max(sort_order), 0) + 1 FROM subscriptions
                      WHERE user_id = $1), $6)
             RETURNING id",
        )
        .bind(user_id)
        .bind(feed_id)
        .bind(new.folder_id)
        .bind(&new.custom_title)
        .bind(new.view_type)
        .bind(hidden)
        .fetch_one(&self.pool)
        .await
        .map_err(|e| match StoreError::from(e) {
            StoreError::Conflict(_) => StoreError::Conflict("subscription".into()),
            other => other,
        })?;
        self.subscription(user_id, id).await
    }

    pub async fn subscription(&self, user_id: i64, id: i64) -> StoreResult<Subscription> {
        Ok(sqlx::query_as(sql!(
            "{SUBSCRIPTION_SELECT} WHERE s.user_id = $1 AND s.id = $2"
        ))
        .bind(user_id)
        .bind(id)
        .fetch_one(&self.pool)
        .await?)
    }

    /// The user's subscriptions in sidebar order.
    pub async fn subscriptions(&self, user_id: i64) -> StoreResult<Vec<Subscription>> {
        Ok(sqlx::query_as(sql!(
            "{SUBSCRIPTION_SELECT} WHERE s.user_id = $1 ORDER BY s.sort_order, s.id"
        ))
        .bind(user_id)
        .fetch_all(&self.pool)
        .await?)
    }

    pub async fn subscription_count(&self, user_id: i64) -> StoreResult<i64> {
        Ok(
            sqlx::query_scalar("SELECT count(*) FROM subscriptions WHERE user_id = $1")
                .bind(user_id)
                .fetch_one(&self.pool)
                .await?,
        )
    }

    /// The user's subscription to `feed_id`, if any.
    pub async fn subscription_for_feed(
        &self,
        user_id: i64,
        feed_id: i64,
    ) -> StoreResult<Option<Subscription>> {
        Ok(sqlx::query_as(sql!(
            "{SUBSCRIPTION_SELECT} WHERE s.user_id = $1 AND s.feed_id = $2"
        ))
        .bind(user_id)
        .bind(feed_id)
        .fetch_optional(&self.pool)
        .await?)
    }

    /// User ids subscribed to a feed (to address live events).
    pub async fn feed_subscribers(&self, feed_id: i64) -> StoreResult<Vec<i64>> {
        Ok(
            sqlx::query_scalar("SELECT user_id FROM subscriptions WHERE feed_id = $1")
                .bind(feed_id)
                .fetch_all(&self.pool)
                .await?,
        )
    }

    pub async fn update_subscription(
        &self,
        user_id: i64,
        id: i64,
        patch: &SubscriptionPatch,
    ) -> StoreResult<Subscription> {
        self.update_subscriptions(user_id, &[id], patch).await?;
        self.subscription(user_id, id).await
    }

    /// Applies one patch to several of the user's subscriptions, all or
    /// nothing: fails with `NotFound` when any id isn't theirs. Returns how
    /// many changed. A feed can only go into a folder of its category
    /// (`Invalid` otherwise); changing a feed's category without naming a
    /// folder moves it out of a folder of another category, to the top
    /// level.
    pub async fn update_subscriptions(
        &self,
        user_id: i64,
        ids: &[i64],
        patch: &SubscriptionPatch,
    ) -> StoreResult<u64> {
        if let Some(folder) = patch.folder_id {
            self.check_folder(user_id, folder).await?;
        }
        if patch.view_type.is_some_and(|v| !(0..=5).contains(&v)) {
            return Err(StoreError::Invalid("view_type must be 0 to 5".into()));
        }
        if let Some(Some(secs)) = patch.refresh_interval_secs
            && !REFRESH_INTERVAL_SECS.contains(&secs)
        {
            return Err(StoreError::Invalid(
                "the refresh interval must be 1 minute to 7 days".into(),
            ));
        }
        let ids = bulk_ids(ids)?;
        let mut tx = self.pool.begin().await?;
        let owned: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM subscriptions WHERE user_id = $1 AND id = ANY($2)",
        )
        .bind(user_id)
        .bind(&ids)
        .fetch_one(&mut *tx)
        .await?;
        if owned != ids.len() as i64 {
            return Err(StoreError::NotFound);
        }
        if let Some(Some(folder)) = patch.folder_id {
            let mismatched: bool = sqlx::query_scalar(
                "SELECT EXISTS (
                     SELECT 1 FROM subscriptions s, folders f
                     WHERE s.user_id = $1 AND s.id = ANY($2) AND f.id = $3
                       AND COALESCE($4, s.view_type) <> f.category)",
            )
            .bind(user_id)
            .bind(&ids)
            .bind(folder)
            .bind(patch.view_type)
            .fetch_one(&mut *tx)
            .await?;
            if mismatched {
                return Err(StoreError::Invalid(OTHER_CATEGORY.into()));
            }
        }
        let done = sqlx::query(
            "UPDATE subscriptions s SET
                custom_title = CASE WHEN $3 THEN NULLIF($4, '') ELSE custom_title END,
                folder_id = CASE
                    WHEN $5 THEN $6
                    WHEN $7::SMALLINT IS NOT NULL AND EXISTS (
                        SELECT 1 FROM folders f WHERE f.id = s.folder_id AND f.category <> $7)
                    THEN NULL
                    ELSE folder_id END,
                view_type = COALESCE($7, view_type),
                sort_order = COALESCE($8, sort_order),
                refresh_interval_secs = CASE WHEN $9 THEN $10 ELSE refresh_interval_secs END,
                paused = COALESCE($11, paused),
                full_text = CASE WHEN $12 THEN $13 ELSE full_text END,
                hidden = COALESCE($14, hidden),
                mute_notifications = COALESCE($15, mute_notifications)
             WHERE user_id = $1 AND id = ANY($2)",
        )
        .bind(user_id)
        .bind(&ids)
        .bind(patch.custom_title.is_some())
        .bind(patch.custom_title.clone().flatten())
        .bind(patch.folder_id.is_some())
        .bind(patch.folder_id.flatten())
        .bind(patch.view_type)
        .bind(patch.sort_order)
        .bind(patch.refresh_interval_secs.is_some())
        .bind(patch.refresh_interval_secs.flatten())
        .bind(patch.paused)
        .bind(patch.full_text.is_some())
        .bind(patch.full_text.flatten())
        .bind(patch.hidden)
        .bind(patch.mute_notifications)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        if patch.touches_schedule() {
            self.pull_in_checks(user_id).await?;
        }
        Ok(done.rows_affected())
    }

    /// Follows feeds again with all their settings (undo), in order and in
    /// one transaction. Feeds the user already follows, or that come twice,
    /// are skipped. Returns the new subscriptions, in order, and the feeds
    /// among them that were never fetched.
    pub async fn restore_subscriptions(
        &self,
        user_id: i64,
        restore: &[RestoredSubscription],
    ) -> StoreResult<(Vec<Subscription>, Vec<i64>)> {
        for r in restore {
            crate::folders::check_category(r.view_type)?;
            if r.refresh_interval_secs
                .is_some_and(|secs| !REFRESH_INTERVAL_SECS.contains(&secs))
            {
                return Err(StoreError::Invalid(
                    "the refresh interval must be 1 minute to 7 days".into(),
                ));
            }
        }
        if restore.is_empty() {
            return Ok((Vec::new(), Vec::new()));
        }
        let urls: Vec<&str> = restore.iter().map(|r| r.url.as_str()).collect();
        let mut tx = self.pool.begin().await?;
        // Each distinct address once (an upsert can't touch a row twice),
        // in a fixed order so concurrent restores lock feeds alike.
        let feeds: Vec<(i64, String, Option<DateTime<Utc>>)> = sqlx::query_as(sql!(
            "INSERT INTO feeds (url)
             SELECT DISTINCT u FROM unnest($1::TEXT[]) AS u ORDER BY u
             {ON_CONFLICT_RECLAIM}
             RETURNING id, url, last_checked_at",
            ON_CONFLICT_RECLAIM = crate::feeds::ON_CONFLICT_RECLAIM
        ))
        .bind(&urls)
        .fetch_all(&mut *tx)
        .await?;
        let feeds: HashMap<String, (i64, bool)> = feeds
            .into_iter()
            .map(|(id, url, checked)| (url, (id, checked.is_none())))
            .collect();
        let feed_ids: Vec<i64> = feeds.values().map(|&(id, _)| id).collect();
        let mut followed: HashSet<i64> = sqlx::query_scalar(
            "SELECT feed_id FROM subscriptions WHERE user_id = $1 AND feed_id = ANY($2)",
        )
        .bind(user_id)
        .bind(&feed_ids)
        .fetch_all(&mut *tx)
        .await?
        .into_iter()
        .collect();
        // A subscription without a position goes after everything before
        // it, as one subscribed after the other would.
        let mut last: f64 = sqlx::query_scalar(
            "SELECT COALESCE(max(sort_order), 0) FROM subscriptions WHERE user_id = $1",
        )
        .bind(user_id)
        .fetch_one(&mut *tx)
        .await?;
        let mut rows = Vec::new();
        for r in restore {
            let (feed_id, _) = feeds[&r.url];
            if !followed.insert(feed_id) {
                continue;
            }
            let sort_order = match r.sort_order {
                Some(order) => {
                    last = last.max(order);
                    order
                }
                None => {
                    last += 1.0;
                    last
                }
            };
            rows.push((feed_id, r, sort_order));
        }
        let inserted: Vec<(i64, i64)> = sqlx::query_as(
            "INSERT INTO subscriptions (user_id, feed_id, folder_id, custom_title, view_type,
                                        sort_order, refresh_interval_secs, paused, full_text,
                                        hidden, mute_notifications)
             SELECT $1, t.feed_id,
                    (SELECT f.id FROM folders f
                     WHERE f.id = t.folder_id AND f.user_id = $1 AND f.category = t.view_type),
                    NULLIF(t.custom_title, ''), t.view_type, t.sort_order, t.secs, t.paused,
                    t.full_text, t.hidden, t.mute
             FROM unnest($2::BIGINT[], $3::BIGINT[], $4::TEXT[], $5::SMALLINT[],
                         $6::FLOAT8[], $7::INT[], $8::BOOL[], $9::BOOL[], $10::BOOL[],
                         $11::BOOL[])
                  WITH ORDINALITY AS t(feed_id, folder_id, custom_title, view_type, sort_order,
                                       secs, paused, full_text, hidden, mute, n)
             ORDER BY t.n
             ON CONFLICT (user_id, feed_id) DO NOTHING
             RETURNING id, feed_id",
        )
        .bind(user_id)
        .bind(rows.iter().map(|(f, _, _)| *f).collect::<Vec<i64>>())
        .bind(rows.iter().map(|(_, r, _)| r.folder_id).collect::<Vec<_>>())
        .bind(
            rows.iter()
                .map(|(_, r, _)| r.custom_title.clone())
                .collect::<Vec<_>>(),
        )
        .bind(rows.iter().map(|(_, r, _)| r.view_type).collect::<Vec<_>>())
        .bind(rows.iter().map(|(_, _, o)| *o).collect::<Vec<f64>>())
        .bind(
            rows.iter()
                .map(|(_, r, _)| r.refresh_interval_secs)
                .collect::<Vec<_>>(),
        )
        .bind(rows.iter().map(|(_, r, _)| r.paused).collect::<Vec<_>>())
        .bind(rows.iter().map(|(_, r, _)| r.full_text).collect::<Vec<_>>())
        .bind(rows.iter().map(|(_, r, _)| r.hidden).collect::<Vec<_>>())
        .bind(
            rows.iter()
                .map(|(_, r, _)| r.mute_notifications)
                .collect::<Vec<_>>(),
        )
        .fetch_all(&mut *tx)
        .await?;
        let ids: Vec<i64> = inserted.iter().map(|&(id, _)| id).collect();
        let mut subs: HashMap<i64, Subscription> = sqlx::query_as(sql!(
            "{SUBSCRIPTION_SELECT} WHERE s.user_id = $1 AND s.id = ANY($2)"
        ))
        .bind(user_id)
        .bind(&ids)
        .fetch_all(&mut *tx)
        .await?
        .into_iter()
        .map(|sub: Subscription| (sub.feed_id, sub))
        .collect();
        tx.commit().await?;
        if !subs.is_empty() {
            self.pull_in_checks(user_id).await?;
        }
        let mut restored = Vec::with_capacity(subs.len());
        let mut unfetched = Vec::new();
        for (feed_id, r, _) in rows {
            if let Some(sub) = subs.remove(&feed_id) {
                if feeds[&r.url].1 {
                    unfetched.push(feed_id);
                }
                restored.push(sub);
            }
        }
        Ok((restored, unfetched))
    }

    /// Unsubscribes from several feeds at once, all or nothing (`NotFound`
    /// when any id isn't the user's). Returns the feed ids.
    pub async fn unsubscribe_many(&self, user_id: i64, ids: &[i64]) -> StoreResult<Vec<i64>> {
        let ids = bulk_ids(ids)?;
        let mut tx = self.pool.begin().await?;
        let feeds: Vec<i64> = sqlx::query_scalar(
            "DELETE FROM subscriptions WHERE user_id = $1 AND id = ANY($2) RETURNING feed_id",
        )
        .bind(user_id)
        .bind(&ids)
        .fetch_all(&mut *tx)
        .await?;
        if feeds.len() != ids.len() {
            // Rolls back: nothing is removed.
            return Err(StoreError::NotFound);
        }
        tx.commit().await?;
        Ok(feeds)
    }

    /// Feed ids of the user's subscriptions in `ids`, all or nothing.
    pub async fn subscription_feed_ids(&self, user_id: i64, ids: &[i64]) -> StoreResult<Vec<i64>> {
        let ids = bulk_ids(ids)?;
        let feeds: Vec<i64> = sqlx::query_scalar(
            "SELECT feed_id FROM subscriptions WHERE user_id = $1 AND id = ANY($2)",
        )
        .bind(user_id)
        .bind(&ids)
        .fetch_all(&self.pool)
        .await?;
        if feeds.len() != ids.len() {
            return Err(StoreError::NotFound);
        }
        Ok(feeds)
    }

    /// Feeds of the user's that a manual refresh may queue: in `folder_id`
    /// and its subfolders (or everywhere), not paused, not checked in the
    /// last minute, and not backing off after failures (the site may have
    /// asked us to wait). `feed_ids` narrows it further. `NotFound` when
    /// the folder isn't the user's. Hidden feeds only with `include_hidden`.
    pub async fn refreshable_feeds(
        &self,
        user_id: i64,
        folder_id: Option<i64>,
        feed_ids: Option<&[i64]>,
        include_hidden: bool,
    ) -> StoreResult<Vec<i64>> {
        if let Some(folder) = folder_id {
            self.check_folder(user_id, Some(folder))
                .await
                .map_err(|_| StoreError::NotFound)?;
        }
        Ok(sqlx::query_scalar(
            "SELECT DISTINCT f.id FROM subscriptions s JOIN feeds f ON f.id = s.feed_id
             WHERE s.user_id = $1 AND NOT s.paused
               AND ($2::BIGINT IS NULL OR s.folder_id IN (
                   WITH RECURSIVE sub(id) AS (
                       SELECT id FROM folders WHERE id = $2 AND user_id = $1
                       UNION SELECT c.id FROM folders c JOIN sub ON c.parent_id = sub.id)
                   SELECT id FROM sub))
               AND ($3::BIGINT[] IS NULL OR f.id = ANY($3))
               AND (f.last_checked_at IS NULL OR f.last_checked_at < now() - interval '60 seconds')
               AND NOT (f.error_count > 0 AND f.next_check_at > now())
               AND ($4 OR f.id NOT IN (SELECT feed_id FROM hidden_feeds($1)))",
        )
        .bind(user_id)
        .bind(folder_id)
        .bind(feed_ids)
        .bind(include_hidden)
        .fetch_all(&self.pool)
        .await?)
    }

    /// Activity of each of the user's feeds over the last 30 days.
    pub async fn subscription_stats(&self, user_id: i64) -> StoreResult<Vec<SubscriptionStats>> {
        Ok(sqlx::query_as(
            "SELECT s.id AS subscription_id, s.feed_id,
                    (SELECT count(*) FROM entries e
                     WHERE e.feed_id = s.feed_id AND e.sort_at > now() - interval '30 days')
                        AS entries_30d,
                    (SELECT max(e.sort_at) FROM entries e WHERE e.feed_id = s.feed_id) AS latest_at
             FROM subscriptions s WHERE s.user_id = $1 ORDER BY s.id",
        )
        .bind(user_id)
        .fetch_all(&self.pool)
        .await?)
    }

    /// Combines the refresh intervals the feed's active (unpaused)
    /// subscriptions ask for, their own or their folder's.
    pub async fn feed_refresh_override(&self, feed_id: i64) -> StoreResult<RefreshOverride> {
        let (shortest, all_set): (Option<i64>, Option<bool>) = sqlx::query_as(
            "SELECT min(x.secs)::BIGINT, bool_and(x.secs IS NOT NULL)
             FROM (SELECT COALESCE(s.refresh_interval_secs, fi.refresh_interval_secs) AS secs
                   FROM subscriptions s
                   LEFT JOIN LATERAL folder_inherited(s.folder_id) fi ON true
                   WHERE s.feed_id = $1 AND NOT s.paused) x",
        )
        .bind(feed_id)
        .fetch_one(&self.pool)
        .await?;
        Ok(RefreshOverride {
            shortest_secs: shortest,
            all_set: all_set.unwrap_or(false),
        })
    }

    /// Whether any active subscriber wants the feed's new entries fetched in
    /// full (their own setting, else their folder's).
    pub async fn feed_wants_full_text(&self, feed_id: i64) -> StoreResult<bool> {
        Ok(sqlx::query_scalar(
            "SELECT EXISTS (
                 SELECT 1 FROM subscriptions s
                 LEFT JOIN LATERAL folder_inherited(s.folder_id) fi ON true
                 WHERE s.feed_id = $1 AND NOT s.paused
                   AND COALESCE(s.full_text, fi.full_text, false))",
        )
        .bind(feed_id)
        .fetch_one(&self.pool)
        .await?)
    }

    /// Whether any active subscriber shows the feed in a view of pictures
    /// (Social, Pictures or Videos), where new entries' first pictures are
    /// worth preparing before anyone looks.
    pub async fn feed_in_picture_views(&self, feed_id: i64) -> StoreResult<bool> {
        Ok(sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM subscriptions
                            WHERE feed_id = $1 AND NOT paused AND view_type IN (1, 2, 3))",
        )
        .bind(feed_id)
        .fetch_one(&self.pool)
        .await?)
    }

    /// Brings forward the next check of the user's feeds whose (new)
    /// interval says they are due sooner than scheduled. Called after
    /// settings change; later checks are planned by the scheduler.
    pub async fn pull_in_checks(&self, user_id: i64) -> StoreResult<()> {
        sqlx::query(
            "UPDATE feeds f
             SET next_check_at = COALESCE(f.last_checked_at, now()) + make_interval(secs => o.secs)
             FROM (SELECT s.feed_id,
                          min(COALESCE(s.refresh_interval_secs, fi.refresh_interval_secs)) AS secs
                   FROM subscriptions s
                   LEFT JOIN LATERAL folder_inherited(s.folder_id) fi ON true
                   WHERE s.feed_id IN (SELECT feed_id FROM subscriptions WHERE user_id = $1)
                     AND NOT s.paused
                   GROUP BY s.feed_id) o
             WHERE f.id = o.feed_id AND o.secs IS NOT NULL AND f.error_count = 0
               AND COALESCE(f.last_checked_at, now()) + make_interval(secs => o.secs)
                   < f.next_check_at",
        )
        .bind(user_id)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Unsubscribes. The shared feed stays until the orphan sweep removes it.
    pub async fn unsubscribe(&self, user_id: i64, id: i64) -> StoreResult<()> {
        expect_one(
            sqlx::query("DELETE FROM subscriptions WHERE user_id = $1 AND id = $2")
                .bind(user_id)
                .bind(id)
                .execute(&self.pool)
                .await?,
        )
    }

    /// Fails with `Invalid` unless `folder_id` is `None` or one of the user's.
    pub async fn check_folder(&self, user_id: i64, folder_id: Option<i64>) -> StoreResult<()> {
        let Some(folder_id) = folder_id else {
            return Ok(());
        };
        let found: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM folders WHERE id = $1 AND user_id = $2)",
        )
        .bind(folder_id)
        .bind(user_id)
        .fetch_one(&self.pool)
        .await?;
        if found {
            Ok(())
        } else {
            Err(StoreError::Invalid("unknown folder".into()))
        }
    }
}

/// Distinct ids, at most [`MAX_BULK`] of them.
fn bulk_ids(ids: &[i64]) -> StoreResult<Vec<i64>> {
    let mut ids = ids.to_vec();
    ids.sort_unstable();
    ids.dedup();
    if ids.len() > MAX_BULK {
        return Err(StoreError::Invalid(format!(
            "at most {MAX_BULK} subscriptions at once"
        )));
    }
    Ok(ids)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{FolderSettingsPatch, test_support::user};

    #[sqlx::test(migrator = "crate::MIGRATOR")]
    async fn subscribing_hidden_is_hidden_from_the_start(pool: sqlx::PgPool) {
        let store = Store::from_pool(pool);
        let a = user(&store, "alpha").await;
        let feed = store.upsert_feed("https://x.example/feed").await.unwrap();
        let other = store.upsert_feed("https://y.example/feed").await.unwrap();
        let hidden = store
            .subscribe_hidden(a.id, feed.id, &NewSubscription::default(), true)
            .await
            .unwrap();
        assert!(hidden.hidden);
        let shown = store
            .subscribe(a.id, other.id, &NewSubscription::default())
            .await
            .unwrap();
        assert!(!shown.hidden);
        let ids = store.hidden_subscription_ids(a.id).await.unwrap();
        assert!(ids.contains(&hidden.id) && !ids.contains(&shown.id));
    }

    #[sqlx::test(migrator = "crate::MIGRATOR")]
    async fn subscribe_update_unsubscribe(pool: sqlx::PgPool) {
        let store = Store::from_pool(pool);
        let a = user(&store, "alpha").await;
        let b = user(&store, "bravo").await;
        let feed = store.upsert_feed("https://example.com/feed").await.unwrap();

        let sa = store
            .subscribe(a.id, feed.id, &NewSubscription::default())
            .await
            .unwrap();
        assert_eq!(sa.title, "https://example.com/feed");
        assert!(matches!(
            store
                .subscribe(a.id, feed.id, &NewSubscription::default())
                .await,
            Err(StoreError::Conflict(_))
        ));
        // Another user shares the same feed row.
        let sb = store
            .subscribe(b.id, feed.id, &NewSubscription::default())
            .await
            .unwrap();
        assert_eq!(sb.feed_id, sa.feed_id);

        let folder = store
            .create_folder(a.id, None, "Pictures", Some(2))
            .await
            .unwrap();
        // Into a folder of another category: refused.
        let wrong = SubscriptionPatch {
            folder_id: Some(Some(folder.id)),
            ..Default::default()
        };
        assert!(matches!(
            store.update_subscription(a.id, sa.id, &wrong).await,
            Err(StoreError::Invalid(_))
        ));
        let patch = SubscriptionPatch {
            custom_title: Some(Some("Mine".into())),
            folder_id: Some(Some(folder.id)),
            view_type: Some(2),
            ..Default::default()
        };
        let sa = store
            .update_subscription(a.id, sa.id, &patch)
            .await
            .unwrap();
        assert_eq!(sa.title, "Mine");
        assert_eq!(sa.folder_id, Some(folder.id));
        assert_eq!(sa.view_type, 2);
        // Another category moves it out of the folder, to the top level.
        let moved = store
            .update_subscription(
                a.id,
                sa.id,
                &SubscriptionPatch {
                    view_type: Some(3),
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        assert_eq!((moved.view_type, moved.folder_id), (3, None));
        let sa = store
            .update_subscription(a.id, sa.id, &patch)
            .await
            .unwrap();

        // b can't use a's folder or touch a's subscription.
        let steal = SubscriptionPatch {
            folder_id: Some(Some(folder.id)),
            ..Default::default()
        };
        assert!(matches!(
            store.update_subscription(b.id, sb.id, &steal).await,
            Err(StoreError::Invalid(_))
        ));
        assert!(store.unsubscribe(b.id, sa.id).await.is_err());

        store.unsubscribe(a.id, sa.id).await.unwrap();
        assert_eq!(store.subscription_count(a.id).await.unwrap(), 0);
        assert_eq!(store.feed_subscribers(feed.id).await.unwrap(), vec![b.id]);
    }

    async fn two_feeds(store: &Store, user: i64) -> (Subscription, Subscription) {
        let f1 = store.upsert_feed("https://one.example/feed").await.unwrap();
        let f2 = store.upsert_feed("https://two.example/feed").await.unwrap();
        let s1 = store
            .subscribe(user, f1.id, &NewSubscription::default())
            .await
            .unwrap();
        let s2 = store
            .subscribe(user, f2.id, &NewSubscription::default())
            .await
            .unwrap();
        (s1, s2)
    }

    #[sqlx::test(migrator = "crate::MIGRATOR")]
    async fn bulk_changes_are_scoped_and_all_or_nothing(pool: sqlx::PgPool) {
        let store = Store::from_pool(pool);
        let a = user(&store, "alpha").await;
        let b = user(&store, "bravo").await;
        let (a1, a2) = two_feeds(&store, a.id).await;
        let theirs = store
            .subscribe(b.id, a1.feed_id, &NewSubscription::default())
            .await
            .unwrap();
        let folder = store.create_folder(a.id, None, "News", None).await.unwrap();
        let move_in = SubscriptionPatch {
            folder_id: Some(Some(folder.id)),
            ..Default::default()
        };

        // Someone else's id spoils the whole request.
        assert!(matches!(
            store
                .update_subscriptions(a.id, &[a1.id, theirs.id], &move_in)
                .await,
            Err(StoreError::NotFound)
        ));
        assert_eq!(
            store.subscription(a.id, a1.id).await.unwrap().folder_id,
            None
        );

        let n = store
            .update_subscriptions(a.id, &[a1.id, a2.id, a2.id], &move_in)
            .await
            .unwrap();
        assert_eq!(n, 2);
        for s in store.subscriptions(a.id).await.unwrap() {
            assert_eq!(s.folder_id, Some(folder.id));
        }
        assert_eq!(
            store.subscription(b.id, theirs.id).await.unwrap().folder_id,
            None
        );

        let settings = SubscriptionPatch {
            refresh_interval_secs: Some(Some(900)),
            paused: Some(true),
            full_text: Some(Some(true)),
            hidden: Some(true),
            mute_notifications: Some(true),
            ..Default::default()
        };
        store
            .update_subscriptions(a.id, &[a1.id], &settings)
            .await
            .unwrap();
        let s = store.subscription(a.id, a1.id).await.unwrap();
        assert_eq!(s.refresh_interval_secs, Some(900));
        assert!(s.paused);
        assert!(s.mute_notifications);
        assert_eq!(
            store
                .muted_subscribers(s.feed_id, &[a.id, b.id])
                .await
                .unwrap(),
            vec![a.id]
        );
        assert_eq!(s.full_text, Some(true));
        assert!(s.hidden);

        for bad in [30, 700_000] {
            let p = SubscriptionPatch {
                refresh_interval_secs: Some(Some(bad)),
                ..Default::default()
            };
            assert!(matches!(
                store.update_subscriptions(a.id, &[a1.id], &p).await,
                Err(StoreError::Invalid(_))
            ));
        }
        let too_many: Vec<i64> = (1..=MAX_BULK as i64 + 1).collect();
        assert!(matches!(
            store.update_subscriptions(a.id, &too_many, &move_in).await,
            Err(StoreError::Invalid(_))
        ));

        // Unsubscribing several: someone else's id removes nothing.
        assert!(matches!(
            store.unsubscribe_many(a.id, &[a1.id, theirs.id]).await,
            Err(StoreError::NotFound)
        ));
        assert_eq!(store.subscription_count(a.id).await.unwrap(), 2);
        let mut feeds = store.unsubscribe_many(a.id, &[a1.id, a2.id]).await.unwrap();
        feeds.sort_unstable();
        assert_eq!(feeds, vec![a1.feed_id, a2.feed_id]);
        assert_eq!(store.subscription_count(a.id).await.unwrap(), 0);
        assert_eq!(store.subscription_count(b.id).await.unwrap(), 1);
    }

    #[sqlx::test(migrator = "crate::MIGRATOR")]
    async fn refresh_settings_combine_across_subscribers(pool: sqlx::PgPool) {
        let store = Store::from_pool(pool);
        let a = user(&store, "alpha").await;
        let b = user(&store, "bravo").await;
        let feed = store.upsert_feed("https://one.example/feed").await.unwrap();
        let sa = store
            .subscribe(a.id, feed.id, &NewSubscription::default())
            .await
            .unwrap();
        let sb = store
            .subscribe(b.id, feed.id, &NewSubscription::default())
            .await
            .unwrap();
        assert_eq!(
            store.feed_refresh_override(feed.id).await.unwrap(),
            RefreshOverride::default()
        );

        // a asks for 15 minutes; b is still automatic.
        let every = |secs| SubscriptionPatch {
            refresh_interval_secs: Some(Some(secs)),
            ..Default::default()
        };
        store
            .update_subscription(a.id, sa.id, &every(900))
            .await
            .unwrap();
        assert_eq!(
            store.feed_refresh_override(feed.id).await.unwrap(),
            RefreshOverride {
                shortest_secs: Some(900),
                all_set: false
            }
        );
        // b's folder asks for an hour: both set, the shortest wins.
        let folder = store.create_folder(b.id, None, "Slow", None).await.unwrap();
        store
            .update_folder_settings(
                b.id,
                folder.id,
                &FolderSettingsPatch {
                    refresh_interval_secs: Some(Some(3600)),
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        let into = SubscriptionPatch {
            folder_id: Some(Some(folder.id)),
            ..Default::default()
        };
        store.update_subscription(b.id, sb.id, &into).await.unwrap();
        assert_eq!(
            store.feed_refresh_override(feed.id).await.unwrap(),
            RefreshOverride {
                shortest_secs: Some(900),
                all_set: true
            }
        );
        // A paused subscription doesn't count, and a feed everyone paused
        // isn't due.
        let pause = SubscriptionPatch {
            paused: Some(true),
            ..Default::default()
        };
        store
            .update_subscription(a.id, sa.id, &pause)
            .await
            .unwrap();
        assert_eq!(
            store.feed_refresh_override(feed.id).await.unwrap(),
            RefreshOverride {
                shortest_secs: Some(3600),
                all_set: true
            }
        );
        assert_eq!(store.due_feed_ids(10).await.unwrap(), vec![feed.id]);
        store
            .update_subscription(b.id, sb.id, &pause)
            .await
            .unwrap();
        assert!(store.due_feed_ids(10).await.unwrap().is_empty());
        assert_eq!(
            store.feed_refresh_override(feed.id).await.unwrap(),
            RefreshOverride::default()
        );
    }

    #[sqlx::test(migrator = "crate::MIGRATOR")]
    async fn shorter_intervals_pull_the_next_check_in(pool: sqlx::PgPool) {
        let store = Store::from_pool(pool);
        let a = user(&store, "alpha").await;
        let (s1, _) = two_feeds(&store, a.id).await;
        let far = Utc::now() + chrono::Duration::days(1);
        store.record_not_modified(s1.feed_id, far).await.unwrap();
        store
            .update_subscription(
                a.id,
                s1.id,
                &SubscriptionPatch {
                    refresh_interval_secs: Some(Some(900)),
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        let next = store.feed(s1.feed_id).await.unwrap().next_check_at;
        let wait = next - Utc::now();
        assert!(
            wait <= chrono::Duration::seconds(905) && wait >= chrono::Duration::seconds(800),
            "{wait}"
        );
    }

    #[sqlx::test(migrator = "crate::MIGRATOR")]
    async fn full_text_and_refreshable_feeds(pool: sqlx::PgPool) {
        let store = Store::from_pool(pool);
        let a = user(&store, "alpha").await;
        let b = user(&store, "bravo").await;
        let (s1, s2) = two_feeds(&store, a.id).await;
        assert!(!store.feed_wants_full_text(s1.feed_id).await.unwrap());

        // Set on the folder, overridden off on one feed.
        let folder = store
            .create_folder(a.id, None, "Long reads", None)
            .await
            .unwrap();
        let child = store
            .create_folder(a.id, Some(folder.id), "Inner", None)
            .await
            .unwrap();
        store
            .update_folder_settings(
                a.id,
                folder.id,
                &FolderSettingsPatch {
                    full_text: Some(Some(true)),
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        let into = SubscriptionPatch {
            folder_id: Some(Some(child.id)),
            ..Default::default()
        };
        store
            .update_subscriptions(a.id, &[s1.id, s2.id], &into)
            .await
            .unwrap();
        store
            .update_subscription(
                a.id,
                s2.id,
                &SubscriptionPatch {
                    full_text: Some(Some(false)),
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        assert!(store.feed_wants_full_text(s1.feed_id).await.unwrap());
        assert!(!store.feed_wants_full_text(s2.feed_id).await.unwrap());

        // Refresh: the folder's feeds, not paused ones, not someone else's folder.
        let mut all = store
            .refreshable_feeds(a.id, Some(folder.id), None, true)
            .await
            .unwrap();
        all.sort_unstable();
        assert_eq!(all, vec![s1.feed_id, s2.feed_id]);
        store
            .update_subscription(
                a.id,
                s2.id,
                &SubscriptionPatch {
                    paused: Some(true),
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        assert_eq!(
            store
                .refreshable_feeds(a.id, None, None, true)
                .await
                .unwrap(),
            vec![s1.feed_id]
        );
        assert!(matches!(
            store
                .refreshable_feeds(b.id, Some(folder.id), None, true)
                .await,
            Err(StoreError::NotFound)
        ));
        assert!(
            store
                .refreshable_feeds(b.id, None, None, true)
                .await
                .unwrap()
                .is_empty()
        );
        // Checked a moment ago: not queued again.
        store
            .record_not_modified(s1.feed_id, Utc::now() + chrono::Duration::hours(1))
            .await
            .unwrap();
        assert!(
            store
                .refreshable_feeds(a.id, None, Some(&[s1.feed_id]), true)
                .await
                .unwrap()
                .is_empty()
        );
    }

    #[sqlx::test(migrator = "crate::MIGRATOR")]
    async fn stats_count_the_last_thirty_days(pool: sqlx::PgPool) {
        let store = Store::from_pool(pool);
        let a = user(&store, "alpha").await;
        let (s1, s2) = two_feeds(&store, a.id).await;
        let items: Vec<crate::NewEntry> = [1, 2, 40]
            .iter()
            .map(|days| crate::NewEntry {
                guid: format!("g{days}"),
                dedupe_hash: format!("h{days}"),
                published_at: Some(Utc::now() - chrono::Duration::days(*days)),
                ..Default::default()
            })
            .collect();
        store.insert_entries(s1.feed_id, &items).await.unwrap();
        let stats = store.subscription_stats(a.id).await.unwrap();
        let one = stats.iter().find(|x| x.subscription_id == s1.id).unwrap();
        assert_eq!(one.entries_30d, 2);
        assert!(one.latest_at.is_some());
        let two = stats.iter().find(|x| x.subscription_id == s2.id).unwrap();
        assert_eq!(two.entries_30d, 0);
        assert!(two.latest_at.is_none());
        let other = user(&store, "bravo").await;
        assert!(store.subscription_stats(other.id).await.unwrap().is_empty());
    }
}
