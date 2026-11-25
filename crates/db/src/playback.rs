//! Playback positions and cached transcripts for audio/video entries.

pub use lumen_types::{Playback, Transcript};

use crate::{Db, DbError, DbResult, now_ms};

impl Db {
    /// Save (or clear, with `position_secs <= 0` and not completed) the
    /// playback position of an entry.
    pub async fn save_playback(&self, entry_id: i64, p: &Playback) -> DbResult<()> {
        let exists: Option<i64> = sqlx::query_scalar("SELECT id FROM entries WHERE id = ?")
            .bind(entry_id)
            .fetch_optional(&self.pool)
            .await?;
        if exists.is_none() {
            return Err(DbError::NotFound);
        }
        if p.position_secs <= 0.0 && !p.completed {
            sqlx::query("DELETE FROM playback WHERE entry_id = ?")
                .bind(entry_id)
                .execute(&self.pool)
                .await?;
            return Ok(());
        }
        let now = now_ms();
        sqlx::query(
            "INSERT INTO playback (entry_id, position_secs, duration_secs, completed_at, updated_at)
             VALUES (?1, ?2, ?3, CASE WHEN ?4 THEN ?5 END, ?5)
             ON CONFLICT(entry_id) DO UPDATE SET
                position_secs = excluded.position_secs,
                duration_secs = COALESCE(excluded.duration_secs, playback.duration_secs),
                completed_at = CASE WHEN ?4 THEN COALESCE(playback.completed_at, ?5) END,
                updated_at = excluded.updated_at",
        )
        .bind(entry_id)
        .bind(p.position_secs.max(0.0))
        .bind(p.duration_secs)
        .bind(p.completed)
        .bind(now)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn playback(&self, entry_id: i64) -> DbResult<Option<Playback>> {
        let row: Option<(f64, Option<f64>, Option<i64>)> = sqlx::query_as(
            "SELECT position_secs, duration_secs, completed_at FROM playback WHERE entry_id = ?",
        )
        .bind(entry_id)
        .fetch_optional(&self.pool)
        .await?;
        Ok(row.map(|(position_secs, duration_secs, done)| Playback {
            position_secs,
            duration_secs,
            completed: done.is_some(),
        }))
    }

    /// A transcript made by speech-to-text (stored with an `ai:` url).
    pub async fn generated_transcript(&self, entry_id: i64) -> DbResult<Option<Transcript>> {
        let body: Option<String> = sqlx::query_scalar(
            "SELECT body_json FROM transcripts WHERE entry_id = ? AND url LIKE 'ai:%'",
        )
        .bind(entry_id)
        .fetch_optional(&self.pool)
        .await?;
        Ok(body.and_then(|b| serde_json::from_str(&b).ok()))
    }

    /// A cached transcript, if it was fetched from `url`.
    pub async fn cached_transcript(
        &self,
        entry_id: i64,
        url: &str,
    ) -> DbResult<Option<Transcript>> {
        let raw: Option<String> =
            sqlx::query_scalar("SELECT body_json FROM transcripts WHERE entry_id = ? AND url = ?")
                .bind(entry_id)
                .bind(url)
                .fetch_optional(&self.pool)
                .await?;
        Ok(raw.and_then(|s| serde_json::from_str(&s).ok()))
    }

    pub async fn save_transcript(&self, entry_id: i64, t: &Transcript) -> DbResult<()> {
        sqlx::query(
            "INSERT INTO transcripts (entry_id, url, body_json, fetched_at) VALUES (?, ?, ?, ?)
             ON CONFLICT(entry_id) DO UPDATE SET url = excluded.url,
                body_json = excluded.body_json, fetched_at = excluded.fetched_at",
        )
        .bind(entry_id)
        .bind(&t.url)
        .bind(serde_json::to_string(t).unwrap_or_default())
        .bind(now_ms())
        .execute(&self.pool)
        .await?;
        Ok(())
    }
}
