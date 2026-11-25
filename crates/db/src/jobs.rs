//! Persistent background job queue (survives restarts).
//!
//! Jobs are claimed atomically, retried with backoff, and deduplicated per
//! `(kind, dedupe_key)` while queued or running.

use serde::{Serialize, de::DeserializeOwned};

use crate::{Db, DbResult, now_ms};

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct Job {
    pub id: i64,
    pub kind: String,
    pub payload_json: String,
    pub attempts: i64,
}

impl Job {
    pub fn payload<T: DeserializeOwned>(&self) -> serde_json::Result<T> {
        serde_json::from_str(&self.payload_json)
    }
}

/// After this many failed attempts a job is marked `failed` and left for inspection.
pub const MAX_ATTEMPTS: i64 = 5;

impl Db {
    /// Queue a job. Returns false if an identical job is already queued/running.
    pub async fn enqueue_job<T: Serialize>(
        &self,
        kind: &str,
        dedupe_key: Option<&str>,
        payload: &T,
        run_after: i64,
    ) -> DbResult<bool> {
        let now = now_ms();
        let n = sqlx::query(
            "INSERT OR IGNORE INTO jobs (kind, dedupe_key, payload_json, status, run_after, created_at, updated_at)
             VALUES (?, ?, ?, 'queued', ?, ?, ?)",
        )
        .bind(kind)
        .bind(dedupe_key)
        .bind(serde_json::to_string(payload)?)
        .bind(run_after)
        .bind(now)
        .bind(now)
        .execute(&self.pool)
        .await?
        .rows_affected();
        Ok(n == 1)
    }

    /// Atomically claim up to `limit` due jobs, marking them running.
    pub async fn claim_jobs(&self, limit: i64) -> DbResult<Vec<Job>> {
        let now = now_ms();
        Ok(sqlx::query_as::<_, Job>(
            "UPDATE jobs SET status = 'running', attempts = attempts + 1, updated_at = ?1
             WHERE id IN (SELECT id FROM jobs WHERE status = 'queued' AND run_after <= ?1
                          ORDER BY run_after, id LIMIT ?2)
             RETURNING id, kind, payload_json, attempts",
        )
        .bind(now)
        .bind(limit)
        .fetch_all(&self.pool)
        .await?)
    }

    /// A finished job is deleted to keep the table small.
    pub async fn complete_job(&self, id: i64) -> DbResult<()> {
        sqlx::query("DELETE FROM jobs WHERE id = ?")
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// Record a failure: retry with exponential backoff, or give up after
    /// [`MAX_ATTEMPTS`].
    pub async fn fail_job(&self, job: &Job, error: &str) -> DbResult<()> {
        let now = now_ms();
        if job.attempts >= MAX_ATTEMPTS {
            sqlx::query(
                "UPDATE jobs SET status = 'failed', last_error = ?, updated_at = ? WHERE id = ?",
            )
            .bind(error)
            .bind(now)
            .bind(job.id)
            .execute(&self.pool)
            .await?;
        } else {
            let delay = 30_000 * 4_i64.pow(job.attempts.clamp(0, 6) as u32);
            sqlx::query(
                "UPDATE jobs SET status = 'queued', last_error = ?, run_after = ?, updated_at = ? WHERE id = ?",
            )
            .bind(error)
            .bind(now + delay)
            .bind(now)
            .bind(job.id)
            .execute(&self.pool)
            .await?;
        }
        Ok(())
    }

    /// Crash recovery: jobs left `running` by a previous process go back to the queue.
    pub async fn requeue_stale_jobs(&self) -> DbResult<u64> {
        Ok(
            sqlx::query("UPDATE jobs SET status = 'queued' WHERE status = 'running'")
                .execute(&self.pool)
                .await?
                .rows_affected(),
        )
    }

    /// Counts by status, for diagnostics.
    pub async fn job_counts(&self) -> DbResult<Vec<(String, String, i64)>> {
        Ok(sqlx::query_as(
            "SELECT kind, status, COUNT(*) FROM jobs GROUP BY kind, status ORDER BY kind, status",
        )
        .fetch_all(&self.pool)
        .await?)
    }
}
