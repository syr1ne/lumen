//! Where each user stopped playing an entry's audio or video, and whether
//! they played it to the end. Rows exist only for entries the user could see
//! when they saved; every method is scoped to one user.

use chrono::{DateTime, Utc};

use crate::{Store, StoreError, StoreResult, entries::VISIBLE_TO_USER_1};

/// One entry's playback for one user. An entry never played has position 0,
/// no duration and no times.
#[derive(Debug, Clone, PartialEq)]
pub struct Playback {
    pub entry_id: i64,
    pub position_secs: f64,
    pub duration_secs: Option<f64>,
    /// When it was first played to the end; `None` while unfinished.
    pub completed_at: Option<DateTime<Utc>>,
    /// When it was last saved; `None` when never.
    pub updated_at: Option<DateTime<Utc>>,
}

impl Playback {
    fn unplayed(entry_id: i64) -> Self {
        Self {
            entry_id,
            position_secs: 0.0,
            duration_secs: None,
            completed_at: None,
            updated_at: None,
        }
    }
}

/// What a player saves. The API checks the numbers are finite and in range.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlaybackSave {
    pub position_secs: f64,
    /// Kept from before when `None` (the length isn't known yet).
    pub duration_secs: Option<f64>,
    /// Played to the end: keeps the first completion time. `false` clears
    /// it (the episode is being played again).
    pub completed: bool,
}

type Row = (
    i64,
    f64,
    Option<f64>,
    Option<DateTime<Utc>>,
    Option<DateTime<Utc>>,
);

fn from_row((entry_id, position_secs, duration_secs, completed_at, updated_at): Row) -> Playback {
    Playback {
        entry_id,
        position_secs,
        duration_secs,
        completed_at,
        updated_at,
    }
}

const COLUMNS: &str = "entry_id, position_secs, duration_secs, completed_at, updated_at";

impl Store {
    /// Fails with [`StoreError::NotFound`] unless the user can see the entry.
    pub(crate) async fn ensure_visible(&self, user_id: i64, entry_id: i64) -> StoreResult<()> {
        let visible: bool = sqlx::query_scalar(sql!(
            "SELECT EXISTS (SELECT 1 FROM entries e WHERE e.id = $2 AND {VISIBLE_TO_USER_1})"
        ))
        .bind(user_id)
        .bind(entry_id)
        .fetch_one(&self.pool)
        .await?;
        if visible {
            Ok(())
        } else {
            Err(StoreError::NotFound)
        }
    }

    /// The user's playback of an entry they can see (unplayed when none was
    /// saved).
    pub async fn playback(&self, user_id: i64, entry_id: i64) -> StoreResult<Playback> {
        self.ensure_visible(user_id, entry_id).await?;
        let row: Option<Row> = sqlx::query_as(sql!(
            "SELECT {COLUMNS} FROM entry_playback WHERE user_id = $1 AND entry_id = $2"
        ))
        .bind(user_id)
        .bind(entry_id)
        .fetch_optional(&self.pool)
        .await?;
        Ok(row.map_or_else(|| Playback::unplayed(entry_id), from_row))
    }

    /// Saves where the user is in an entry they can see. Position 0 without
    /// completing forgets the entry (back to unplayed).
    pub async fn save_playback(
        &self,
        user_id: i64,
        entry_id: i64,
        save: &PlaybackSave,
    ) -> StoreResult<Playback> {
        self.ensure_visible(user_id, entry_id).await?;
        if save.position_secs <= 0.0 && !save.completed {
            sqlx::query("DELETE FROM entry_playback WHERE user_id = $1 AND entry_id = $2")
                .bind(user_id)
                .bind(entry_id)
                .execute(&self.pool)
                .await?;
            return Ok(Playback::unplayed(entry_id));
        }
        let row: Row = sqlx::query_as(sql!(
            "INSERT INTO entry_playback AS p
                 (user_id, entry_id, position_secs, duration_secs, completed_at)
             VALUES ($1, $2, $3, $4, CASE WHEN $5 THEN now() END)
             ON CONFLICT (user_id, entry_id) DO UPDATE SET
                 position_secs = EXCLUDED.position_secs,
                 duration_secs = COALESCE(EXCLUDED.duration_secs, p.duration_secs),
                 completed_at = CASE WHEN $5 THEN COALESCE(p.completed_at, now()) END,
                 updated_at = now()
             RETURNING {COLUMNS}"
        ))
        .bind(user_id)
        .bind(entry_id)
        .bind(save.position_secs.max(0.0))
        .bind(save.duration_secs)
        .bind(save.completed)
        .fetch_one(&self.pool)
        .await?;
        Ok(from_row(row))
    }

    /// The user's most recently saved playback, newest first; hidden
    /// feeds' entries only with `include_hidden`.
    pub async fn recent_playback(
        &self,
        user_id: i64,
        limit: i64,
        include_hidden: bool,
    ) -> StoreResult<Vec<Playback>> {
        let rows: Vec<Row> = sqlx::query_as(sql!(
            "SELECT {COLUMNS} FROM entry_playback WHERE user_id = $1
               AND ($3 OR entry_id NOT IN (
                   SELECT e.id FROM entries e
                   WHERE e.feed_id IN (SELECT feed_id FROM hidden_feeds($1))))
             ORDER BY updated_at DESC, entry_id DESC LIMIT $2"
        ))
        .bind(user_id)
        .bind(limit)
        .bind(include_hidden)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows.into_iter().map(from_row).collect())
    }

    /// Adds positions saved before playback reached the server (entry id,
    /// seconds). Entries that already have playback, that the user can't
    /// see, or at position 0 are skipped, and so are the user's hidden
    /// feeds' unless `include_hidden`. Returns how many were added.
    pub async fn import_playback(
        &self,
        user_id: i64,
        items: &[(i64, f64)],
        include_hidden: bool,
    ) -> StoreResult<u64> {
        let (ids, positions): (Vec<i64>, Vec<f64>) = items.iter().copied().unzip();
        Ok(sqlx::query(sql!(
            "INSERT INTO entry_playback (user_id, entry_id, position_secs)
             SELECT $1, e.id, x.pos
             FROM UNNEST($2::BIGINT[], $3::FLOAT8[]) AS x(id, pos)
             JOIN entries e ON e.id = x.id
             WHERE x.pos > 0 AND {VISIBLE_TO_USER_1}
               AND ($4 OR e.feed_id NOT IN (SELECT feed_id FROM hidden_feeds($1)))
             ON CONFLICT (user_id, entry_id) DO NOTHING"
        ))
        .bind(user_id)
        .bind(&ids)
        .bind(&positions)
        .bind(include_hidden)
        .execute(&self.pool)
        .await?
        .rows_affected())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{NewEntry, NewSubscription, test_support::user};

    async fn setup(store: &Store) -> (i64, i64, Vec<i64>) {
        let a = user(store, "a@example.com").await.id;
        let b = user(store, "b@example.com").await.id;
        let feed = store.upsert_feed("https://example.com/pod").await.unwrap();
        store
            .subscribe(a, feed.id, &NewSubscription::default())
            .await
            .unwrap();
        let items: Vec<NewEntry> = (1..=2)
            .map(|n| NewEntry {
                guid: format!("ep-{n}"),
                dedupe_hash: format!("ep-{n}"),
                title: Some(format!("Episode {n}")),
                published_at: Some(Utc::now()),
                ..Default::default()
            })
            .collect();
        let ids = store.insert_entries(feed.id, &items).await.unwrap();
        (a, b, ids)
    }

    fn at(position_secs: f64, duration_secs: Option<f64>, completed: bool) -> PlaybackSave {
        PlaybackSave {
            position_secs,
            duration_secs,
            completed,
        }
    }

    #[sqlx::test(migrator = "crate::MIGRATOR")]
    async fn saves_resumes_and_completes(pool: sqlx::PgPool) {
        let store = Store::from_pool(pool);
        let (a, _, ids) = setup(&store).await;
        let id = ids[0];

        let none = store.playback(a, id).await.unwrap();
        assert_eq!((none.position_secs, none.updated_at), (0.0, None));

        let saved = store
            .save_playback(a, id, &at(42.5, Some(600.0), false))
            .await
            .unwrap();
        assert_eq!(saved.position_secs, 42.5);
        assert_eq!(saved.duration_secs, Some(600.0));
        assert!(saved.completed_at.is_none() && saved.updated_at.is_some());

        // An unknown length keeps the one saved before.
        let later = store
            .save_playback(a, id, &at(100.0, None, false))
            .await
            .unwrap();
        assert_eq!(later.duration_secs, Some(600.0));

        // Completing keeps the first completion time.
        let done = store
            .save_playback(a, id, &at(600.0, None, true))
            .await
            .unwrap();
        let first = done.completed_at.expect("completed");
        let again = store
            .save_playback(a, id, &at(600.0, None, true))
            .await
            .unwrap();
        assert_eq!(again.completed_at, Some(first));

        // Playing again clears it; position 0 forgets the entry.
        let replay = store
            .save_playback(a, id, &at(3.0, None, false))
            .await
            .unwrap();
        assert!(replay.completed_at.is_none());
        store
            .save_playback(a, id, &at(0.0, None, false))
            .await
            .unwrap();
        assert!(store.playback(a, id).await.unwrap().updated_at.is_none());
        assert!(
            store
                .recent_playback(a, 10, false)
                .await
                .unwrap()
                .is_empty()
        );
    }

    #[sqlx::test(migrator = "crate::MIGRATOR")]
    async fn scoped_to_the_user(pool: sqlx::PgPool) {
        let store = Store::from_pool(pool);
        let (a, b, ids) = setup(&store).await;

        // b doesn't follow the feed: can't read or save its entries.
        assert!(matches!(
            store.playback(b, ids[0]).await,
            Err(StoreError::NotFound)
        ));
        assert!(matches!(
            store.save_playback(b, ids[0], &at(5.0, None, false)).await,
            Err(StoreError::NotFound)
        ));
        assert!(matches!(
            store.save_playback(a, 999_999, &at(5.0, None, false)).await,
            Err(StoreError::NotFound)
        ));

        store
            .save_playback(a, ids[0], &at(5.0, None, false))
            .await
            .unwrap();
        store
            .save_playback(a, ids[1], &at(9.0, None, true))
            .await
            .unwrap();
        let recent = store.recent_playback(a, 10, false).await.unwrap();
        assert_eq!(
            recent.iter().map(|p| p.entry_id).collect::<Vec<_>>(),
            vec![ids[1], ids[0]]
        );
        assert_eq!(store.recent_playback(a, 1, false).await.unwrap().len(), 1);
        assert!(
            store
                .recent_playback(b, 10, false)
                .await
                .unwrap()
                .is_empty()
        );
    }

    #[sqlx::test(migrator = "crate::MIGRATOR")]
    async fn import_keeps_what_the_server_has(pool: sqlx::PgPool) {
        let store = Store::from_pool(pool);
        let (a, b, ids) = setup(&store).await;
        store
            .save_playback(a, ids[0], &at(50.0, None, false))
            .await
            .unwrap();
        let added = store
            .import_playback(a, &[(ids[0], 10.0), (ids[1], 20.0), (999_999, 5.0)], true)
            .await
            .unwrap();
        assert_eq!(added, 1);
        assert_eq!(store.playback(a, ids[0]).await.unwrap().position_secs, 50.0);
        assert_eq!(store.playback(a, ids[1]).await.unwrap().position_secs, 20.0);
        // Not someone else's entries, and nothing at 0.
        assert_eq!(
            store
                .import_playback(b, &[(ids[1], 20.0)], true)
                .await
                .unwrap(),
            0
        );
        assert_eq!(
            store
                .import_playback(a, &[(ids[1], 0.0)], true)
                .await
                .unwrap(),
            0
        );
    }
}
