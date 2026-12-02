//! Background work, in-process: the job runner, the refresh scheduler and
//! housekeeping. Jobs live in Postgres (`lumen-store::jobs`), so several
//! server processes can share them.

use std::{sync::Arc, time::Duration};

use chrono::Utc;
use lumen_api::jobs::{FULL_TEXT, FullText, REFRESH_FEED, RefreshFeed, enqueue_refresh_job};
use lumen_store::{Job, Store};
use tokio::sync::{Notify, Semaphore, watch};

use crate::refresh::{Outcome, Refresher};

/// A claimed job whose worker went quiet this long is given to another.
const STALE_AFTER: Duration = Duration::from_secs(10 * 60);
/// How often the runner looks for jobs when nobody wakes it.
const POLL: Duration = Duration::from_secs(5);
/// How often due feeds are queued.
const SCHEDULE_EVERY: Duration = Duration::from_secs(30);
/// Most feeds queued per scheduler pass.
const SCHEDULE_BATCH: i64 = 1000;
const HOUSEKEEPING_EVERY: Duration = Duration::from_secs(60 * 60);
/// A job that failed for an internal reason (database trouble) retries after this.
const RETRY_AFTER: chrono::Duration = chrono::Duration::minutes(1);
/// A job whose host is busy goes back to the queue for this long (plus up
/// to 3 s).
const HOST_BUSY_WAIT: chrono::Duration = chrono::Duration::seconds(2);

pub struct Worker {
    pub store: Store,
    pub refresher: Arc<Refresher>,
    pub wakeup: Arc<Notify>,
    pub concurrency: usize,
    /// Identifies this process in `jobs.locked_by`.
    pub id: String,
}

impl Worker {
    /// Runs the job loop, the scheduler and housekeeping until `shutdown`
    /// turns true. Jobs in flight at shutdown are reclaimed later.
    pub async fn run(self: Arc<Self>, shutdown: watch::Receiver<bool>) {
        let jobs = tokio::spawn(self.clone().run_jobs(shutdown.clone()));
        let schedule = tokio::spawn(self.clone().run_scheduler(shutdown.clone()));
        let housekeeping = tokio::spawn(self.clone().run_housekeeping(shutdown));
        let _ = tokio::join!(jobs, schedule, housekeeping);
    }

    async fn run_jobs(self: Arc<Self>, mut shutdown: watch::Receiver<bool>) {
        let slots = Arc::new(Semaphore::new(self.concurrency));
        loop {
            if *shutdown.borrow() {
                return;
            }
            let free = slots.available_permits();
            if free > 0 {
                match self
                    .store
                    .claim_jobs(&self.id, free as i64, STALE_AFTER)
                    .await
                {
                    Ok(jobs) if !jobs.is_empty() => {
                        for job in jobs {
                            let permit = slots.clone().acquire_owned().await.expect("never closed");
                            let me = self.clone();
                            tokio::spawn(async move {
                                let turned_away = me.run_job(job).await;
                                drop(permit);
                                // Its slot is free for another job now.
                                if turned_away {
                                    me.wakeup.notify_one();
                                }
                            });
                        }
                        continue;
                    }
                    Ok(_) => {}
                    Err(e) => tracing::warn!(error = %e, "claiming jobs failed"),
                }
            }
            tokio::select! {
                () = self.wakeup.notified() => {}
                () = tokio::time::sleep(POLL) => {}
                _ = shutdown.changed() => {}
            }
        }
    }

    /// Runs one job; `true` when it went back to the queue because its
    /// host is busy.
    async fn run_job(&self, job: Job) -> bool {
        // `Ok(false)`: the job's host is busy; it didn't run.
        let result = match job.kind.as_str() {
            REFRESH_FEED => match serde_json::from_value::<RefreshFeed>(job.payload.clone()) {
                Ok(p) => match p.report_to {
                    Some(user) => self.refresher.refetch_for(p.feed_id, user).await,
                    None => self.refresher.refresh_with(p.feed_id, p.force).await,
                }
                .map(|outcome| {
                    tracing::debug!(feed_id = p.feed_id, ?outcome, "refreshed");
                    outcome != Outcome::HostBusy
                })
                .map_err(|e| e.to_string()),
                Err(e) => Err(format!("bad payload: {e}")),
            },
            FULL_TEXT => match serde_json::from_value::<FullText>(job.payload.clone()) {
                Ok(p) => self
                    .refresher
                    .full_text(p.entry_id)
                    .await
                    .map_err(|e| e.to_string()),
                Err(e) => Err(format!("bad payload: {e}")),
            },
            other => Err(format!("unknown job kind {other:?}")),
        };
        let turned_away = result == Ok(false);
        let done = match result {
            Ok(true) => self.store.complete_job(job.id).await,
            // Back to the queue for a few seconds (spread out, so a busy
            // host's jobs come back a few at a time), attempt not counted.
            Ok(false) => {
                let wait = HOST_BUSY_WAIT + chrono::Duration::milliseconds(job.id.rem_euclid(3000));
                self.store
                    .release_job(job.id, &self.id, Utc::now() + wait)
                    .await
            }
            Err(error) => {
                tracing::warn!(job = job.id, kind = %job.kind, %error, "job failed");
                self.store
                    .fail_job(job.id, &error, Utc::now() + RETRY_AFTER)
                    .await
                    .map(|_| ())
            }
        };
        if let Err(e) = done {
            tracing::warn!(job = job.id, error = %e, "couldn't record the job's result");
        }
        turned_away
    }

    /// Queues a refresh for every due feed that has subscribers.
    pub async fn schedule_due(&self) -> Result<usize, lumen_store::StoreError> {
        let due = self.store.due_feed_ids(SCHEDULE_BATCH).await?;
        let mut queued = 0;
        for feed_id in due {
            if enqueue_refresh_job(&self.store, feed_id).await?.is_some() {
                queued += 1;
            }
        }
        if queued > 0 {
            self.wakeup.notify_one();
        }
        Ok(queued)
    }

    async fn run_scheduler(self: Arc<Self>, mut shutdown: watch::Receiver<bool>) {
        loop {
            if *shutdown.borrow() {
                return;
            }
            if let Err(e) = self.schedule_due().await {
                tracing::warn!(error = %e, "scheduling due feeds failed");
            }
            tokio::select! {
                () = tokio::time::sleep(SCHEDULE_EVERY) => {}
                _ = shutdown.changed() => {}
            }
        }
    }

    async fn run_housekeeping(self: Arc<Self>, mut shutdown: watch::Receiver<bool>) {
        loop {
            tokio::select! {
                () = tokio::time::sleep(HOUSEKEEPING_EVERY) => {}
                _ = shutdown.changed() => {}
            }
            if *shutdown.borrow() {
                return;
            }
            match self.store.delete_expired_sessions().await {
                Ok(n) if n > 0 => tracing::info!(sessions = n, "removed expired sessions"),
                Ok(_) => {}
                Err(e) => tracing::warn!(error = %e, "removing expired sessions failed"),
            }
            match self.store.delete_stale_known_devices().await {
                Ok(n) if n > 0 => tracing::info!(devices = n, "forgot long-unused known devices"),
                Ok(_) => {}
                Err(e) => tracing::warn!(error = %e, "forgetting unused known devices failed"),
            }
            match self.store.delete_orphan_feeds().await {
                Ok(n) if n > 0 => tracing::info!(feeds = n, "removed feeds nobody follows"),
                Ok(_) => {}
                Err(e) => tracing::warn!(error = %e, "removing unfollowed feeds failed"),
            }
        }
    }
}
