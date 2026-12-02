//! Retention: deleting old entries nobody needs any more (an admin setting,
//! off by default).
//!
//! Entries are shared per feed, so an entry goes only when it is older than
//! the cutoff, every subscriber has read it (or a rule hid it from them),
//! nobody starred it or saved it for later, it is not among the newest
//! [`KEEP_PER_FEED`] of its feed, and no other table points at it (a
//! highlight, a note: any foreign key to `entries` protects the row).
//!
//! An entry deleted while the feed still lists it would come back as new on
//! the next refresh, and feeds can list far more than the newest
//! [`KEEP_PER_FEED`] (a podcast with every episode). So each deleted entry
//! leaves a tombstone (`entry_tombstones`: feed, guid, dedupe hash), and
//! [`Store::insert_entries`] skips an item whose guid or hash has one. A
//! tombstone lasts while the feed lists its item: full fetches that list it
//! refresh its `seen_at` (at most daily), and once the feed's full fetches
//! haven't listed it for [`TOMBSTONE_UNSEEN_DAYS`] it goes. Pausing, failing
//! and `304 Not Modified` don't age it (they list nothing new).

use chrono::{DateTime, Utc};

use crate::{NewEntry, Store, StoreResult};

/// The newest entries of each feed are always kept.
pub const KEEP_PER_FEED: i64 = 200;
/// A tombstone goes once the feed's full fetches haven't listed its item for
/// this many days: long enough for feeds that rotate what they list, short
/// enough that a feed's tombstones are about what it lists now.
pub const TOMBSTONE_UNSEEN_DAYS: i64 = 30;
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
                 LIMIT $4),
             gone AS (
                 DELETE FROM entries WHERE id IN (SELECT id FROM doomed)
                 RETURNING feed_id, guid, dedupe_hash)
             INSERT INTO entry_tombstones (feed_id, guid, dedupe_hash)
             SELECT feed_id, guid, dedupe_hash FROM gone
             ON CONFLICT (feed_id, guid) DO UPDATE SET
                 dedupe_hash = EXCLUDED.dedupe_hash, retired_at = now(), seen_at = now()"
        ))
        .bind(feed_id)
        .bind(cutoff)
        .bind(KEEP_PER_FEED)
        .bind(BATCH)
        .execute(&self.pool)
        .await?;
        Ok(done.rows_affected())
    }

    /// Tombstone upkeep after a full fetch of `feed_id` listing `listed`:
    /// the listed items' tombstones are marked seen (when last marked over
    /// a day ago), then the feed's tombstones unseen for
    /// [`TOMBSTONE_UNSEEN_DAYS`] go. An empty fetch tells nothing and
    /// changes nothing.
    pub(crate) async fn keep_listed_tombstones(
        &self,
        feed_id: i64,
        listed: &[NewEntry],
    ) -> StoreResult<()> {
        if listed.is_empty() {
            return Ok(());
        }
        let guids: Vec<&str> = listed.iter().map(|e| e.guid.as_str()).collect();
        let hashes: Vec<&str> = listed.iter().map(|e| e.dedupe_hash.as_str()).collect();
        sqlx::query(
            "UPDATE entry_tombstones SET seen_at = now()
             WHERE feed_id = $1 AND (guid = ANY($2) OR dedupe_hash = ANY($3))
               AND seen_at < now() - interval '1 day'",
        )
        .bind(feed_id)
        .bind(&guids)
        .bind(&hashes)
        .execute(&self.pool)
        .await?;
        sqlx::query(
            "DELETE FROM entry_tombstones
             WHERE feed_id = $1 AND seen_at < now() - make_interval(days => $2)",
        )
        .bind(feed_id)
        .bind(i32::try_from(TOMBSTONE_UNSEEN_DAYS).unwrap_or(i32::MAX))
        .execute(&self.pool)
        .await?;
        Ok(())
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

    /// `n` items published `days_old` days ago, newest first.
    fn items(n: usize, days_old: i64) -> Vec<NewEntry> {
        (0..n)
            .map(|i| NewEntry {
                guid: format!("g{days_old}-{i}"),
                dedupe_hash: format!("h{days_old}-{i}"),
                title: Some(format!("t{i}")),
                published_at: Some(
                    Utc::now() - Duration::days(days_old) - Duration::minutes(i as i64),
                ),
                ..Default::default()
            })
            .collect()
    }

    async fn entries(store: &Store, feed: i64, n: usize, days_old: i64) -> Vec<i64> {
        let ids = store
            .insert_entries(feed, &items(n, days_old))
            .await
            .unwrap();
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
        let a = user(&store, "alpha").await;
        let b = user(&store, "bravo").await;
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
        let a = user(&store, "alpha").await;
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

    #[sqlx::test(migrator = "crate::MIGRATOR")]
    async fn purged_entries_dont_come_back_while_the_feed_lists_them(pool: sqlx::PgPool) {
        let store = Store::from_pool(pool);
        let a = user(&store, "alpha").await;
        let feed = store.upsert_feed("https://example.com/feed").await.unwrap();
        store
            .subscribe(a.id, feed.id, &NewSubscription::default())
            .await
            .unwrap();
        // A podcast listing every episode it ever made: more than are kept.
        let listed = items(KEEP_PER_FEED as usize + 5, 400);
        let ids = entries(&store, feed.id, listed.len(), 400).await;
        store
            .set_entry_state(
                a.id,
                &ids,
                EntryStatePatch {
                    read: Some(true),
                    ..Default::default()
                },
                true,
            )
            .await
            .unwrap();
        let cutoff = Utc::now() - Duration::days(30);
        assert_eq!(store.purge_read_entries(cutoff, 10_000).await.unwrap(), 5);

        // The next fetch lists them all again: nothing is new.
        assert!(
            store
                .insert_entries(feed.id, &listed)
                .await
                .unwrap()
                .is_empty()
        );
        // Nor under a new guid (same URL and title).
        let mut moved = listed.last().unwrap().clone();
        moved.guid = "moved".into();
        assert!(
            store
                .insert_entries(feed.id, &[moved])
                .await
                .unwrap()
                .is_empty()
        );
        assert_eq!(count(&store).await, KEEP_PER_FEED);
        // Another feed with the same guids is another matter.
        let other = store
            .upsert_feed("https://other.example/feed")
            .await
            .unwrap();
        assert_eq!(
            store
                .insert_entries(other.id, &listed[KEEP_PER_FEED as usize..])
                .await
                .unwrap()
                .len(),
            5
        );
    }

    async fn tombstones(store: &Store) -> Vec<String> {
        sqlx::query_scalar("SELECT guid FROM entry_tombstones ORDER BY guid")
            .fetch_all(store.pool())
            .await
            .unwrap()
    }

    #[sqlx::test(migrator = "crate::MIGRATOR")]
    async fn tombstones_go_once_the_feed_stops_listing_them(pool: sqlx::PgPool) {
        let store = Store::from_pool(pool);
        let a = user(&store, "alpha").await;
        let feed = store.upsert_feed("https://example.com/feed").await.unwrap();
        store
            .subscribe(a.id, feed.id, &NewSubscription::default())
            .await
            .unwrap();
        let keep = KEEP_PER_FEED as usize;
        let listed = items(keep + 4, 400);
        let ids = entries(&store, feed.id, listed.len(), 400).await;
        store
            .set_entry_state(
                a.id,
                &ids,
                EntryStatePatch {
                    read: Some(true),
                    ..Default::default()
                },
                true,
            )
            .await
            .unwrap();
        let cutoff = Utc::now() - Duration::days(30);
        assert_eq!(store.purge_read_entries(cutoff, 10_000).await.unwrap(), 4);
        let retired: Vec<String> = listed[keep..].iter().map(|e| e.guid.clone()).collect();
        assert_eq!(tombstones(&store).await, retired);

        // A fetch that no longer lists them keeps recent tombstones.
        store
            .insert_entries(feed.id, &listed[..keep])
            .await
            .unwrap();
        assert_eq!(tombstones(&store).await, retired);
        // A month on, the fetch lists two of them: those stay, the others go.
        sqlx::query("UPDATE entry_tombstones SET seen_at = now() - interval '31 days'")
            .execute(store.pool())
            .await
            .unwrap();
        assert!(
            store
                .insert_entries(feed.id, &listed[..keep + 2])
                .await
                .unwrap()
                .is_empty()
        );
        assert_eq!(tombstones(&store).await, retired[..2]);
        // An empty fetch tells nothing.
        sqlx::query("UPDATE entry_tombstones SET seen_at = now() - interval '31 days'")
            .execute(store.pool())
            .await
            .unwrap();
        store.insert_entries(feed.id, &[]).await.unwrap();
        assert_eq!(tombstones(&store).await, retired[..2]);
        // Deleting the feed deletes its tombstones.
        sqlx::query("DELETE FROM feeds")
            .execute(store.pool())
            .await
            .unwrap();
        assert!(tombstones(&store).await.is_empty());
    }
}
