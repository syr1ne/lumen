//! Hidden feeds (ADR 0018): subscriptions and folders a user hid, the
//! per-session unlock that shows them, and the optional separate password.
//!
//! A feed is hidden when its subscription is, or when any folder above it
//! is (`hidden_feeds(uid)`, migration 0017). Callers decide per request
//! what to show with [`HiddenFeeds`]; the API passes `Exclude` unless the
//! session unlocked hidden feeds.

use std::collections::HashSet;

use chrono::{DateTime, Utc};
use sqlx::{Postgres, QueryBuilder};

use crate::{Store, StoreResult, expect_one};

/// How long hidden feeds stay unlocked without a request, in seconds; each
/// request while unlocked starts the window again.
pub const HIDDEN_IDLE_SECS: i32 = 600;

/// Which entries a listing covers with respect to hidden feeds.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum HiddenFeeds {
    /// Leave hidden feeds' entries out (always, while locked).
    #[default]
    Exclude,
    /// Only hidden feeds' entries (the Hidden tab, unlocked).
    Only,
    /// Everything (unlocked listings that aren't timelines).
    Include,
}

impl HiddenFeeds {
    /// `AND` the entry `e` is (or isn't) from one of `user_id`'s hidden feeds.
    pub(crate) fn push(self, qb: &mut QueryBuilder<Postgres>, user_id: i64) {
        let op = match self {
            HiddenFeeds::Include => return,
            HiddenFeeds::Exclude => " AND e.feed_id NOT IN",
            HiddenFeeds::Only => " AND e.feed_id IN",
        };
        qb.push(op)
            .push(" (SELECT feed_id FROM hidden_feeds(")
            .push_bind(user_id)
            .push("))");
    }
}

impl Store {
    /// Ids of the user's hidden subscriptions (their own setting or a
    /// hidden folder's).
    pub async fn hidden_subscription_ids(&self, user_id: i64) -> StoreResult<HashSet<i64>> {
        let ids: Vec<i64> = sqlx::query_scalar(
            "SELECT s.id FROM subscriptions s
             WHERE s.user_id = $1 AND s.feed_id IN (SELECT feed_id FROM hidden_feeds($1))",
        )
        .bind(user_id)
        .fetch_all(&self.pool)
        .await?;
        Ok(ids.into_iter().collect())
    }

    /// Feed ids of the user's hidden subscriptions.
    pub async fn hidden_feed_ids(&self, user_id: i64) -> StoreResult<HashSet<i64>> {
        let ids: Vec<i64> = sqlx::query_scalar("SELECT feed_id FROM hidden_feeds($1)")
            .bind(user_id)
            .fetch_all(&self.pool)
            .await?;
        Ok(ids.into_iter().collect())
    }

    /// Ids of the user's hidden folders (marked hidden, or inside one).
    pub async fn hidden_folder_ids(&self, user_id: i64) -> StoreResult<HashSet<i64>> {
        let ids: Vec<i64> = sqlx::query_scalar("SELECT id FROM hidden_folders($1)")
            .bind(user_id)
            .fetch_all(&self.pool)
            .await?;
        Ok(ids.into_iter().collect())
    }

    /// Whether an entry belongs to one of the user's hidden feeds.
    pub async fn entry_in_hidden_feed(&self, user_id: i64, entry_id: i64) -> StoreResult<bool> {
        Ok(sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM entries e
                            WHERE e.id = $2 AND e.feed_id IN (SELECT feed_id FROM hidden_feeds($1)))",
        )
        .bind(user_id)
        .bind(entry_id)
        .fetch_one(&self.pool)
        .await?)
    }

    /// Of `entry_ids`, those in the user's hidden feeds.
    pub async fn hidden_entry_ids(&self, user_id: i64, entry_ids: &[i64]) -> StoreResult<Vec<i64>> {
        Ok(sqlx::query_scalar(
            "SELECT e.id FROM entries e
             WHERE e.id = ANY($2) AND e.feed_id IN (SELECT feed_id FROM hidden_feeds($1))",
        )
        .bind(user_id)
        .bind(entry_ids)
        .fetch_all(&self.pool)
        .await?)
    }

    /// Of `user_ids` following `feed_id`, those who hid it.
    pub async fn hiding_subscribers(
        &self,
        feed_id: i64,
        user_ids: &[i64],
    ) -> StoreResult<Vec<i64>> {
        Ok(sqlx::query_scalar(
            "SELECT s.user_id FROM subscriptions s
             WHERE s.feed_id = $1 AND s.user_id = ANY($2)
               AND s.feed_id IN (SELECT feed_id FROM hidden_feeds(s.user_id))",
        )
        .bind(feed_id)
        .bind(user_ids)
        .fetch_all(&self.pool)
        .await?)
    }

    /// Unlocks hidden feeds for one session for [`HIDDEN_IDLE_SECS`];
    /// returns until when.
    pub async fn unlock_hidden(&self, session_id: i64) -> StoreResult<DateTime<Utc>> {
        Ok(sqlx::query_scalar(
            "UPDATE sessions SET hidden_until = now() + make_interval(secs => $2)
             WHERE id = $1 RETURNING hidden_until",
        )
        .bind(session_id)
        .bind(HIDDEN_IDLE_SECS)
        .fetch_one(&self.pool)
        .await?)
    }

    /// Locks hidden feeds again for one session.
    pub async fn lock_hidden(&self, session_id: i64) -> StoreResult<()> {
        expect_one(
            sqlx::query("UPDATE sessions SET hidden_until = NULL WHERE id = $1")
                .bind(session_id)
                .execute(&self.pool)
                .await?,
        )
    }

    /// Locks hidden feeds in every session of the user except `keep`.
    pub async fn lock_hidden_elsewhere(&self, user_id: i64, keep: i64) -> StoreResult<()> {
        sqlx::query(
            "UPDATE sessions SET hidden_until = NULL
             WHERE user_id = $1 AND id <> $2 AND hidden_until IS NOT NULL",
        )
        .bind(user_id)
        .bind(keep)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Until when the session's hidden feeds are unlocked; `None` when
    /// locked.
    pub async fn hidden_unlocked_until(
        &self,
        session_id: i64,
    ) -> StoreResult<Option<DateTime<Utc>>> {
        Ok(sqlx::query_scalar(
            "SELECT hidden_until FROM sessions WHERE id = $1 AND hidden_until > now()",
        )
        .bind(session_id)
        .fetch_optional(&self.pool)
        .await?)
    }

    /// How much longer the session's hidden feeds stay unlocked unless it
    /// is used, by the database's clock; `None` when locked.
    pub async fn hidden_unlocked_for(
        &self,
        session_id: i64,
    ) -> StoreResult<Option<std::time::Duration>> {
        let millis: Option<i64> = sqlx::query_scalar(
            "SELECT (extract(epoch FROM hidden_until - now()) * 1000)::BIGINT
             FROM sessions WHERE id = $1 AND hidden_until > now()",
        )
        .bind(session_id)
        .fetch_optional(&self.pool)
        .await?;
        Ok(millis.map(|ms| std::time::Duration::from_millis(ms.max(0).unsigned_abs())))
    }

    /// The separate password for hidden feeds (its hash), if the user set
    /// one.
    pub async fn hidden_password_hash(&self, user_id: i64) -> StoreResult<Option<String>> {
        Ok(
            sqlx::query_scalar("SELECT hidden_password_hash FROM users WHERE id = $1")
                .bind(user_id)
                .fetch_one(&self.pool)
                .await?,
        )
    }

    /// Sets (or with `None` removes) the separate password for hidden feeds.
    pub async fn set_hidden_password_hash(
        &self,
        user_id: i64,
        hash: Option<&str>,
    ) -> StoreResult<()> {
        expect_one(
            sqlx::query("UPDATE users SET hidden_password_hash = $2 WHERE id = $1")
                .bind(user_id)
                .bind(hash)
                .execute(&self.pool)
                .await?,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{FolderSettingsPatch, NewSubscription, SessionKind, test_support::user};

    #[sqlx::test(migrator = "crate::MIGRATOR")]
    async fn folders_hide_what_is_inside(pool: sqlx::PgPool) {
        let store = Store::from_pool(pool);
        let u = user(&store, "alpha").await;
        let other = user(&store, "bravo").await;
        let top = store.create_folder(u.id, None, "Top", None).await.unwrap();
        let child = store
            .create_folder(u.id, Some(top.id), "Child", None)
            .await
            .unwrap();
        let f1 = store.upsert_feed("https://one.example/feed").await.unwrap();
        let f2 = store.upsert_feed("https://two.example/feed").await.unwrap();
        let inside = store
            .subscribe(
                u.id,
                f1.id,
                &NewSubscription {
                    folder_id: Some(child.id),
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        let outside = store
            .subscribe(u.id, f2.id, &NewSubscription::default())
            .await
            .unwrap();
        let theirs = store
            .subscribe(other.id, f1.id, &NewSubscription::default())
            .await
            .unwrap();
        assert!(
            store
                .hidden_subscription_ids(u.id)
                .await
                .unwrap()
                .is_empty()
        );
        store
            .update_folder_settings(
                u.id,
                top.id,
                &FolderSettingsPatch {
                    hidden: Some(true),
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        assert_eq!(
            store.hidden_subscription_ids(u.id).await.unwrap(),
            HashSet::from([inside.id])
        );
        assert_eq!(
            store.hidden_folder_ids(u.id).await.unwrap(),
            HashSet::from([top.id, child.id])
        );
        // Someone else following the same feed isn't affected.
        assert!(
            store
                .hidden_subscription_ids(other.id)
                .await
                .unwrap()
                .is_empty()
        );
        assert_eq!(
            store
                .hiding_subscribers(f1.id, &[u.id, other.id])
                .await
                .unwrap(),
            vec![u.id]
        );
        let mine = store
            .insert_entries(
                f1.id,
                &[crate::NewEntry {
                    guid: "one".into(),
                    dedupe_hash: "one".into(),
                    ..Default::default()
                }],
            )
            .await
            .unwrap();
        let shown = store
            .insert_entries(
                f2.id,
                &[crate::NewEntry {
                    guid: "two".into(),
                    dedupe_hash: "two".into(),
                    ..Default::default()
                }],
            )
            .await
            .unwrap();
        let both = [mine[0], shown[0]];
        assert_eq!(
            store.hidden_entry_ids(u.id, &both).await.unwrap(),
            vec![mine[0]]
        );
        assert!(
            store
                .hidden_entry_ids(other.id, &both)
                .await
                .unwrap()
                .is_empty()
        );
        assert!(!theirs.hidden && !outside.hidden);
    }

    #[sqlx::test(migrator = "crate::MIGRATOR")]
    async fn unlock_is_per_session_and_slides(pool: sqlx::PgPool) {
        let store = Store::from_pool(pool);
        let u = user(&store, "alpha").await;
        let a = store
            .create_session(u.id, b"a", SessionKind::Browser, "", None, None)
            .await
            .unwrap();
        let b = store
            .create_session(u.id, b"b", SessionKind::Browser, "", None, None)
            .await
            .unwrap();
        assert!(store.hidden_unlocked_until(a.id).await.unwrap().is_none());
        assert!(store.hidden_unlocked_for(a.id).await.unwrap().is_none());
        store.unlock_hidden(a.id).await.unwrap();
        store.unlock_hidden(b.id).await.unwrap();
        let left = store.hidden_unlocked_for(a.id).await.unwrap().unwrap();
        assert!(left.as_secs() > 590 && left.as_secs() <= 600, "{left:?}");
        let auth = store.session_user(b"a").await.unwrap().unwrap();
        assert!(auth.hidden_unlocked);
        // Close to the end of the window, a request starts it again.
        sqlx::query("UPDATE sessions SET hidden_until = now() + interval '1 minute' WHERE id = $1")
            .bind(a.id)
            .execute(store.pool())
            .await
            .unwrap();
        assert!(
            store
                .session_user(b"a")
                .await
                .unwrap()
                .unwrap()
                .hidden_unlocked
        );
        let until = store.hidden_unlocked_until(a.id).await.unwrap().unwrap();
        assert!(until > Utc::now() + chrono::Duration::seconds(500));
        // Past the window: locked.
        sqlx::query("UPDATE sessions SET hidden_until = now() - interval '1 second' WHERE id = $1")
            .bind(a.id)
            .execute(store.pool())
            .await
            .unwrap();
        assert!(
            !store
                .session_user(b"a")
                .await
                .unwrap()
                .unwrap()
                .hidden_unlocked
        );
        assert!(store.hidden_unlocked_until(a.id).await.unwrap().is_none());
        // Locking elsewhere keeps this session.
        store.unlock_hidden(a.id).await.unwrap();
        store.lock_hidden_elsewhere(u.id, a.id).await.unwrap();
        assert!(store.hidden_unlocked_until(a.id).await.unwrap().is_some());
        assert!(store.hidden_unlocked_until(b.id).await.unwrap().is_none());
        store.lock_hidden(a.id).await.unwrap();
        assert!(store.hidden_unlocked_until(a.id).await.unwrap().is_none());
    }

    #[sqlx::test(migrator = "crate::MIGRATOR")]
    async fn separate_password(pool: sqlx::PgPool) {
        let store = Store::from_pool(pool);
        let u = user(&store, "alpha").await;
        assert!(store.hidden_password_hash(u.id).await.unwrap().is_none());
        store
            .set_hidden_password_hash(u.id, Some("$argon2id$x"))
            .await
            .unwrap();
        assert_eq!(
            store.hidden_password_hash(u.id).await.unwrap().as_deref(),
            Some("$argon2id$x")
        );
        store.set_hidden_password_hash(u.id, None).await.unwrap();
        assert!(store.hidden_password_hash(u.id).await.unwrap().is_none());
    }
}
