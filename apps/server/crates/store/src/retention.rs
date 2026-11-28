//! Retention: deleting old entries nobody needs any more (an admin setting,
//! off by default).
//!
//! Entries are shared per feed, so an entry goes only when it is older than
//! the cutoff, every subscriber has read it (or a rule hid it from them),
//! nobody starred it or saved it for later, it is not among the newest
//! [`KEEP_PER_FEED`] of its feed, and no other table points at it (a
//! highlight, a note: any foreign key to `entries` protects the row).
//!
//! Keeping the newest entries of each feed matters: an entry deleted while
//! the feed still lists it would come back as new on the next refresh.

use chrono::{DateTime, Utc};

use crate::{Store, StoreResult};

/// The newest entries of each feed are always kept.
pub const KEEP_PER_FEED: i64 = 200;
/// Entries deleted per statement.
pub const BATCH: i64 = 500;
/// Feeds looked at per query.
const FEED_PAGE: i64 = 500;

impl Store {
    /// Deletes old read entries (see the module docs) across all feeds, in
    /// batches, stopping after about `max_rows`. Returns how many went.
    pub async fn purge_read_entries(
        &self,
        cutoff: DateTime<Utc>,
        max_rows: u64,
    ) -> StoreResult<u64> {
        let protect = self.entry_references().await?;
        let mut deleted = 0u64;
        let mut after = 0i64;
        loop {
            let feeds: Vec<i64> =
                sqlx::query_scalar("SELECT id FROM feeds WHERE id > $1 ORDER BY id LIMIT $2")
                    .bind(after)
                    .bind(FEED_PAGE)
                    .fetch_all(&self.pool)
                    .await?;
            let Some(&last) = feeds.last() else {
                return Ok(deleted);
            };
            after = last;
            for feed_id in feeds {
                loop {
                    let n = self
                        .delete_old_read_batch(feed_id, cutoff, &protect)
                        .await?;
                    deleted += n;
                    if deleted >= max_rows {
                        return Ok(deleted);
                    }
                    if n < BATCH.unsigned_abs() {
                        break;
                    }
                }
            }
        }
    }

    /// One batch of [`Store::purge_read_entries`] for one feed.
    async fn delete_old_read_batch(
        &self,
        feed_id: i64,
        cutoff: DateTime<Utc>,
        protect: &[(String, String)],
    ) -> StoreResult<u64> {
        let referenced: String = protect
            .iter()
            .map(|(table, column)| {
                format!(" AND NOT EXISTS (SELECT 1 FROM {table} r WHERE r.{column} = e.id)")
            })
            .collect();
        let done = sqlx::query(sql!(
            "WITH kth AS (
                 SELECT sort_at, id FROM entries WHERE feed_id = $1
                 ORDER BY sort_at DESC, id DESC OFFSET $3 - 1 LIMIT 1),
             doomed AS (
                 SELECT e.id FROM entries e, kth
                 WHERE e.feed_id = $1
                   AND (e.sort_at, e.id) < (kth.sort_at, kth.id)
                   AND e.sort_at < $2 AND e.inserted_at < $2
                   AND NOT EXISTS (
                       SELECT 1 FROM entry_states st WHERE st.entry_id = e.id
                         AND (st.starred_at IS NOT NULL OR st.read_later_at IS NOT NULL))
                   AND NOT EXISTS (
                       SELECT 1 FROM subscriptions s WHERE s.feed_id = e.feed_id
                         AND NOT EXISTS (
                             SELECT 1 FROM entry_states st
                             WHERE st.user_id = s.user_id AND st.entry_id = e.id
                               AND (st.read_at IS NOT NULL OR st.hidden_at IS NOT NULL)))
                   {referenced}
                 ORDER BY e.sort_at, e.id
                 LIMIT $4)
             DELETE FROM entries WHERE id IN (SELECT id FROM doomed)"
        ))
        .bind(feed_id)
        .bind(cutoff)
        .bind(KEEP_PER_FEED)
        .bind(BATCH)
        .execute(&self.pool)
        .await?;
        Ok(done.rows_affected())
    }

    /// Every other table with a foreign key to `entries` (except the
    /// per-user state, handled above), as quoted `(table, column)` names
    /// from the catalogue: whatever points at an entry keeps it.
    async fn entry_references(&self) -> StoreResult<Vec<(String, String)>> {
        Ok(sqlx::query_as(
            "SELECT c.conrelid::regclass::text, quote_ident(a.attname::text)
             FROM pg_constraint c
             JOIN pg_attribute a ON a.attrelid = c.conrelid AND a.attnum = c.conkey[1]
             WHERE c.contype = 'f' AND c.confrelid = 'entries'::regclass
               AND cardinality(c.conkey) = 1
               AND c.conrelid <> 'entry_states'::regclass
             ORDER BY 1, 2",
        )
        .fetch_all(&self.pool)
        .await?)
    }
}

#[cfg(test)]
mod tests {
    use chrono::Duration;

    use super::*;
    use crate::{EntryStatePatch, NewEntry, NewSubscription, test_support::user};

    async fn entries(store: &Store, feed: i64, n: usize, days_old: i64) -> Vec<i64> {
        let new: Vec<NewEntry> = (0..n)
            .map(|i| NewEntry {
                guid: format!("g{days_old}-{i}"),
                dedupe_hash: format!("h{days_old}-{i}"),
                title: Some(format!("t{i}")),
                published_at: Some(
                    Utc::now() - Duration::days(days_old) - Duration::minutes(i as i64),
                ),
                ..Default::default()
            })
            .collect();
        let ids = store.insert_entries(feed, &new).await.unwrap();
        // As if they arrived long ago.
        sqlx::query("UPDATE entries SET inserted_at = sort_at WHERE id = ANY($1)")
            .bind(&ids)
            .execute(store.pool())
            .await
            .unwrap();
        ids
    }

    async fn count(store: &Store) -> i64 {
        sqlx::query_scalar("SELECT count(*) FROM entries")
            .fetch_one(store.pool())
            .await
            .unwrap()
    }

    async fn exists(store: &Store, id: i64) -> bool {
        sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM entries WHERE id = $1)")
            .bind(id)
            .fetch_one(store.pool())
            .await
            .unwrap()
    }

    #[sqlx::test(migrator = "crate::MIGRATOR")]
    async fn only_old_read_unprotected_entries_go(pool: sqlx::PgPool) {
        let store = Store::from_pool(pool);
        let a = user(&store, "a@example.com").await;
        let b = user(&store, "b@example.com").await;
        let feed = store.upsert_feed("https://example.com/feed").await.unwrap();
        for u in [a.id, b.id] {
            store
                .subscribe(u, feed.id, &NewSubscription::default())
                .await
                .unwrap();
        }
        let fresh = entries(&store, feed.id, KEEP_PER_FEED as usize, 1).await;
        let old = entries(&store, feed.id, 10, 90).await;
        let read = |_user: i64| EntryStatePatch {
            read: Some(true),
            ..Default::default()
        };
        // Everyone read the old ones except: [0] read by a only; [1] starred
        // by b; [2] saved for later by a; [3] hidden by a rule for b.
        store
            .set_entry_state(a.id, &old, read(a.id), true)
            .await
            .unwrap();
        store
            .set_entry_state(b.id, &old[2..3], read(b.id), true)
            .await
            .unwrap();
        store
            .set_entry_state(b.id, &old[4..], read(b.id), true)
            .await
            .unwrap();
        store
            .set_hidden(b.id, &old[3..4], true, true)
            .await
            .unwrap();
        store
            .set_entry_state(
                b.id,
                &old[1..2],
                EntryStatePatch {
                    starred: Some(true),
                    ..Default::default()
                },
                true,
            )
            .await
            .unwrap();
        store
            .set_entry_state(
                a.id,
                &old[2..3],
                EntryStatePatch {
                    read_later: Some(true),
                    ..Default::default()
                },
                true,
            )
            .await
            .unwrap();
        // Recent entries, all read, are kept: younger than the cutoff.
        store
            .set_entry_state(a.id, &fresh, read(a.id), true)
            .await
            .unwrap();
        store
            .set_entry_state(b.id, &fresh, read(b.id), true)
            .await
            .unwrap();

        let before = count(&store).await;
        let n = store
            .purge_read_entries(Utc::now() - Duration::days(30), 10_000)
            .await
            .unwrap();
        assert_eq!(n, 7, "old[3..] went");
        assert_eq!(count(&store).await, before - 7);
        for id in &old[..3] {
            assert!(exists(&store, *id).await, "protected entry {id} was kept");
        }
        for id in &fresh {
            assert!(exists(&store, *id).await);
        }
        // Unstarring lets the starred one go once both have read it.
        store
            .set_entry_state(
                b.id,
                &old[1..2],
                EntryStatePatch {
                    starred: Some(false),
                    read: Some(true),
                    ..Default::default()
                },
                true,
            )
            .await
            .unwrap();
        let n = store
            .purge_read_entries(Utc::now() - Duration::days(30), 10_000)
            .await
            .unwrap();
        assert_eq!(n, 1);
        assert!(!exists(&store, old[1]).await);
    }

    #[sqlx::test(migrator = "crate::MIGRATOR")]
    async fn newest_entries_and_references_are_kept(pool: sqlx::PgPool) {
        let store = Store::from_pool(pool);
        let a = user(&store, "a@example.com").await;
        let feed = store.upsert_feed("https://example.com/feed").await.unwrap();
        store
            .subscribe(a.id, feed.id, &NewSubscription::default())
            .await
            .unwrap();
        // A slow feed: everything is old, but the newest KEEP_PER_FEED stay.
        let old = entries(&store, feed.id, KEEP_PER_FEED as usize + 5, 400).await;
        store
            .set_entry_state(
                a.id,
                &old,
                EntryStatePatch {
                    read: Some(true),
                    ..Default::default()
                },
                true,
            )
            .await
            .unwrap();
        // Another table pointing at an entry (as highlights would) keeps it.
        sqlx::query(
            "CREATE TABLE notes_test (id BIGINT PRIMARY KEY,
                 entry_id BIGINT NOT NULL REFERENCES entries (id) ON DELETE CASCADE)",
        )
        .execute(store.pool())
        .await
        .unwrap();
        let oldest = *old.last().unwrap();
        sqlx::query("INSERT INTO notes_test VALUES (1, $1)")
            .bind(oldest)
            .execute(store.pool())
            .await
            .unwrap();
        let n = store
            .purge_read_entries(Utc::now() - Duration::days(30), 10_000)
            .await
            .unwrap();
        assert_eq!(n, 4);
        assert!(exists(&store, oldest).await);
        for id in &old[..KEEP_PER_FEED as usize] {
            assert!(exists(&store, *id).await, "newest entries stay");
        }
        // Nothing left to do on a second run.
        assert_eq!(
            store
                .purge_read_entries(Utc::now() - Duration::days(30), 10_000)
                .await
                .unwrap(),
            0
        );
    }
}
