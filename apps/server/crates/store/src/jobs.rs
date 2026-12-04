//! A Postgres-backed job queue. Workers claim due jobs with
//! `FOR UPDATE SKIP LOCKED`, so several server processes can share it without
//! taking the same job twice. A claimed job stays in the table, locked, until
//! the worker completes or fails it; a lock older than the stale timeout is
//! treated as a dead worker and the job becomes claimable again.

use std::time::Duration;

use chrono::{DateTime, Utc};

use crate::{Store, StoreResult};

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct Job {
    pub id: i64,
    pub kind: String,
    pub payload: serde_json::Value,
    pub dedupe_key: Option<String>,
    /// Attempts so far, including the current one.
    pub attempts: i32,
    pub max_attempts: i32,
    pub created_at: DateTime<Utc>,
}

impl Store {
    /// Queues a job. With a `dedupe_key`, a job whose key is already queued
    /// is not added again; returns `None` in that case.
    pub async fn enqueue_job(
        &self,
        kind: &str,
        payload: &serde_json::Value,
        dedupe_key: Option<&str>,
        run_at: Option<DateTime<Utc>>,
    ) -> StoreResult<Option<i64>> {
        enqueue_job(&self.pool, kind, payload, dedupe_key, run_at).await
    }

    /// Queues several jobs of one kind, due now, in one statement: each a
    /// payload and its `dedupe_key`. A job whose key is already queued is
    /// not added again. Returns how many were added.
    pub async fn enqueue_jobs(
        &self,
        kind: &str,
        jobs: &[(serde_json::Value, String)],
    ) -> StoreResult<u64> {
        let (payloads, keys): (Vec<_>, Vec<_>) = jobs.iter().cloned().unzip();
        Ok(sqlx::query(
            "INSERT INTO jobs (kind, payload, dedupe_key)
             SELECT $1, t.payload, t.dedupe_key
             FROM unnest($2::JSONB[], $3::TEXT[]) AS t(payload, dedupe_key)
             ON CONFLICT (dedupe_key) DO NOTHING",
        )
        .bind(kind)
        .bind(payloads)
        .bind(keys)
        .execute(&self.pool)
        .await?
        .rows_affected())
    }

    /// Claims up to `limit` due jobs for `worker`. Jobs locked longer than
    /// `stale_after` are reclaimed, unless they used all their attempts (a
    /// worker that keeps dying on a job, e.g. out of memory, shouldn't get it
    /// again forever): those are dropped.
    pub async fn claim_jobs(
        &self,
        worker: &str,
        limit: i64,
        stale_after: Duration,
    ) -> StoreResult<Vec<Job>> {
        let stale_secs = stale_after.as_secs_f64();
        sqlx::query(
            "DELETE FROM jobs WHERE attempts >= max_attempts AND locked_at IS NOT NULL
               AND locked_at < now() - make_interval(secs => $1)",
        )
        .bind(stale_secs)
        .execute(&self.pool)
        .await?;
        Ok(sqlx::query_as(
            "UPDATE jobs SET locked_at = now(), locked_by = $1, attempts = attempts + 1
             WHERE id IN (
                 SELECT id FROM jobs
                 WHERE run_at <= now()
                   AND (locked_at IS NULL OR locked_at < now() - make_interval(secs => $3))
                 ORDER BY run_at
                 LIMIT $2
                 FOR UPDATE SKIP LOCKED)
             RETURNING id, kind, payload, dedupe_key, attempts, max_attempts, created_at",
        )
        .bind(worker)
        .bind(limit)
        .bind(stale_secs)
        .fetch_all(&self.pool)
        .await?)
    }

    /// Removes a finished job `worker` holds. Returns `false`, changing
    /// nothing, when it no longer holds it: its lock went stale and another
    /// worker took the job over, and that one's run counts.
    pub async fn complete_job(&self, id: i64, worker: &str) -> StoreResult<bool> {
        let done = sqlx::query("DELETE FROM jobs WHERE id = $1 AND locked_by = $2")
            .bind(id)
            .bind(worker)
            .execute(&self.pool)
            .await?;
        Ok(done.rows_affected() > 0)
    }

    /// Records a failure of a job `worker` holds. The job is retried at
    /// `retry_at` unless it used all its attempts, in which case it is
    /// dropped. Returns whether it will be retried, or `None`, changing
    /// nothing, when `worker` no longer holds it (see
    /// [`Store::complete_job`]).
    pub async fn fail_job(
        &self,
        id: i64,
        worker: &str,
        error: &str,
        retry_at: DateTime<Utc>,
    ) -> StoreResult<Option<bool>> {
        let dropped = sqlx::query(
            "DELETE FROM jobs WHERE id = $1 AND locked_by = $2 AND attempts >= max_attempts",
        )
        .bind(id)
        .bind(worker)
        .execute(&self.pool)
        .await?;
        if dropped.rows_affected() > 0 {
            return Ok(Some(false));
        }
        let retried = sqlx::query(
            "UPDATE jobs SET locked_at = NULL, locked_by = NULL, last_error = $3, run_at = $4
             WHERE id = $1 AND locked_by = $2",
        )
        .bind(id)
        .bind(worker)
        .bind(error)
        .bind(retry_at)
        .execute(&self.pool)
        .await?;
        Ok((retried.rows_affected() > 0).then_some(true))
    }

    /// Hands a job `worker` claimed back to the queue without counting the
    /// attempt (it didn't run), to be claimed again from `run_at`. A no-op
    /// when the job is gone or someone else holds it.
    pub async fn release_job(
        &self,
        id: i64,
        worker: &str,
        run_at: DateTime<Utc>,
    ) -> StoreResult<()> {
        sqlx::query(
            "UPDATE jobs SET locked_at = NULL, locked_by = NULL,
                attempts = GREATEST(attempts - 1, 0), run_at = $3
             WHERE id = $1 AND locked_by = $2",
        )
        .bind(id)
        .bind(worker)
        .bind(run_at)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Jobs waiting or running (health and admin views).
    pub async fn job_count(&self) -> StoreResult<i64> {
        Ok(sqlx::query_scalar("SELECT count(*) FROM jobs")
            .fetch_one(&self.pool)
            .await?)
    }
}

/// [`Store::enqueue_job`] on any connection (a transaction, for jobs that
/// must be queued together with what they act on).
pub(crate) async fn enqueue_job<'e>(
    db: impl sqlx::PgExecutor<'e>,
    kind: &str,
    payload: &serde_json::Value,
    dedupe_key: Option<&str>,
    run_at: Option<DateTime<Utc>>,
) -> StoreResult<Option<i64>> {
    Ok(sqlx::query_scalar(
        "INSERT INTO jobs (kind, payload, dedupe_key, run_at)
         VALUES ($1, $2, $3, COALESCE($4, now()))
         ON CONFLICT (dedupe_key) DO NOTHING
         RETURNING id",
    )
    .bind(kind)
    .bind(payload)
    .bind(dedupe_key)
    .bind(run_at)
    .fetch_optional(db)
    .await?)
}

#[cfg(test)]
mod tests {
    use chrono::Duration as ChronoDuration;
    use serde_json::json;

    use super::*;

    const STALE: Duration = Duration::from_secs(300);

    #[sqlx::test(migrator = "crate::MIGRATOR")]
    async fn dedupe_claim_complete(pool: sqlx::PgPool) {
        let store = Store::from_pool(pool);
        let first = store
            .enqueue_job("refresh", &json!({"feed": 1}), Some("refresh:1"), None)
            .await
            .unwrap();
        assert!(first.is_some());
        let dup = store
            .enqueue_job("refresh", &json!({"feed": 1}), Some("refresh:1"), None)
            .await
            .unwrap();
        assert!(dup.is_none());

        let claimed = store.claim_jobs("w1", 10, STALE).await.unwrap();
        assert_eq!(claimed.len(), 1);
        assert_eq!(claimed[0].attempts, 1);
        // Already locked: a second worker gets nothing.
        assert!(store.claim_jobs("w2", 10, STALE).await.unwrap().is_empty());
        assert!(store.complete_job(claimed[0].id, "w1").await.unwrap());
        assert_eq!(store.job_count().await.unwrap(), 0);
    }

    #[sqlx::test(migrator = "crate::MIGRATOR")]
    async fn retry_then_give_up(pool: sqlx::PgPool) {
        let store = Store::from_pool(pool);
        store
            .enqueue_job("x", &json!({}), None, None)
            .await
            .unwrap();
        sqlx::query("UPDATE jobs SET max_attempts = 2")
            .execute(store.pool())
            .await
            .unwrap();
        let now = Utc::now();
        let job = store.claim_jobs("w", 1, STALE).await.unwrap().remove(0);
        assert_eq!(
            store.fail_job(job.id, "w", "e1", now).await.unwrap(),
            Some(true)
        );
        let job = store.claim_jobs("w", 1, STALE).await.unwrap().remove(0);
        assert_eq!(job.attempts, 2);
        assert_eq!(
            store.fail_job(job.id, "w", "e2", now).await.unwrap(),
            Some(false)
        );
        assert_eq!(store.job_count().await.unwrap(), 0);
    }

    #[sqlx::test(migrator = "crate::MIGRATOR")]
    async fn released_jobs_wait_without_using_an_attempt(pool: sqlx::PgPool) {
        let store = Store::from_pool(pool);
        store
            .enqueue_job("refresh", &json!({}), Some("refresh:1"), None)
            .await
            .unwrap();
        let job = store.claim_jobs("w1", 1, STALE).await.unwrap().remove(0);
        // Only the worker holding it can hand it back.
        store.release_job(job.id, "w2", Utc::now()).await.unwrap();
        assert!(store.claim_jobs("w2", 1, STALE).await.unwrap().is_empty());
        store
            .release_job(job.id, "w1", Utc::now() + ChronoDuration::seconds(30))
            .await
            .unwrap();
        // Waiting, still queued under its key, and its attempt given back.
        assert!(store.claim_jobs("w2", 1, STALE).await.unwrap().is_empty());
        assert!(
            store
                .enqueue_job("refresh", &json!({}), Some("refresh:1"), None)
                .await
                .unwrap()
                .is_none()
        );
        sqlx::query("UPDATE jobs SET run_at = now()")
            .execute(store.pool())
            .await
            .unwrap();
        let again = store.claim_jobs("w2", 1, STALE).await.unwrap().remove(0);
        assert_eq!((again.id, again.attempts), (job.id, 1));
    }

    #[sqlx::test(migrator = "crate::MIGRATOR")]
    async fn future_jobs_wait_and_stale_locks_are_reclaimed(pool: sqlx::PgPool) {
        let store = Store::from_pool(pool);
        let later = Utc::now() + ChronoDuration::hours(1);
        store
            .enqueue_job("later", &json!({}), None, Some(later))
            .await
            .unwrap();
        assert!(store.claim_jobs("w", 10, STALE).await.unwrap().is_empty());

        store
            .enqueue_job("now", &json!({}), None, None)
            .await
            .unwrap();
        assert_eq!(store.claim_jobs("dead", 10, STALE).await.unwrap().len(), 1);
        sqlx::query("UPDATE jobs SET locked_at = now() - interval '1 hour' WHERE kind = 'now'")
            .execute(store.pool())
            .await
            .unwrap();
        let reclaimed = store.claim_jobs("alive", 10, STALE).await.unwrap();
        assert_eq!(reclaimed.len(), 1);
        assert_eq!(reclaimed[0].attempts, 2);
    }

    #[sqlx::test(migrator = "crate::MIGRATOR")]
    async fn a_superseded_worker_leaves_the_new_holders_job_alone(pool: sqlx::PgPool) {
        let store = Store::from_pool(pool);
        store
            .enqueue_job("slow", &json!({}), Some("slow:1"), None)
            .await
            .unwrap();
        let job = store.claim_jobs("old", 1, STALE).await.unwrap().remove(0);
        // The old worker went quiet past the stale timeout; another took over.
        sqlx::query("UPDATE jobs SET locked_at = now() - interval '1 hour'")
            .execute(store.pool())
            .await
            .unwrap();
        let taken = store.claim_jobs("new", 1, STALE).await.unwrap().remove(0);
        assert_eq!(taken.id, job.id);
        let holder = || async {
            sqlx::query_scalar::<_, Option<String>>("SELECT locked_by FROM jobs WHERE id = $1")
                .bind(job.id)
                .fetch_optional(store.pool())
                .await
                .unwrap()
        };

        // The old worker finishing neither deletes nor unlocks it...
        assert!(!store.complete_job(job.id, "old").await.unwrap());
        assert_eq!(holder().await, Some(Some("new".into())));
        assert_eq!(
            store
                .fail_job(job.id, "old", "boom", Utc::now())
                .await
                .unwrap(),
            None
        );
        assert_eq!(holder().await, Some(Some("new".into())));
        // ...so nobody else can claim it while the new holder runs it.
        assert!(
            store
                .claim_jobs("third", 1, STALE)
                .await
                .unwrap()
                .is_empty()
        );
        assert!(
            store
                .enqueue_job("slow", &json!({}), Some("slow:1"), None)
                .await
                .unwrap()
                .is_none()
        );
        // The new holder's result counts.
        assert!(store.complete_job(job.id, "new").await.unwrap());
        assert_eq!(holder().await, None);
    }
}
