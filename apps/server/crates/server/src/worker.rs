//! Background work, in-process: the job runner, the refresh scheduler and
//! housekeeping. Jobs live in Postgres (`lumen-store::jobs`), so several
//! server processes can share them.

use std::{collections::HashMap, sync::Arc, time::Duration};

use chrono::Utc;
use lumen_api::jobs::{FULL_TEXT, FullText, REFRESH_FEED, RefreshFeed, enqueue_refresh_job};
use lumen_store::{Job, Store};
use tokio::{
    sync::{Notify, Semaphore, watch},
    task::{self, JoinError, JoinSet},
};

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
/// The first housekeeping runs this long after startup: not on the way to
/// serving, but before an hour has passed, so a server restarted more often
/// than hourly still sweeps.
const HOUSEKEEPING_FIRST: Duration = Duration::from_secs(2 * 60);
/// A job that failed for an internal reason (database trouble) retries after this.
const RETRY_AFTER: chrono::Duration = chrono::Duration::minutes(1);
/// A job whose host is busy goes back to the queue for this long (plus up
/// to 3 s).
const HOST_BUSY_WAIT: chrono::Duration = chrono::Duration::seconds(2);
/// How long jobs running at shutdown may take to finish (within Docker's
/// 10 s stop timeout, which the HTTP server's drain shares).
pub const SHUTDOWN_GRACE: Duration = Duration::from_secs(5);

pub struct Worker {
    pub store: Store,
    pub refresher: Arc<Refresher>,
    pub wakeup: Arc<Notify>,
    pub concurrency: usize,
    /// Identifies this process in `jobs.locked_by`.
    pub id: String,
    /// How long running jobs may take to finish at shutdown
    /// ([`SHUTDOWN_GRACE`]).
    pub shutdown_grace: Duration,
}

impl Worker {
    /// Runs the job loop, the scheduler and housekeeping until `shutdown`
    /// turns true. No job is claimed after that; jobs running then get
    /// `shutdown_grace` to finish, and the rest are stopped and handed back
    /// to the queue.
    pub async fn run(self: Arc<Self>, shutdown: watch::Receiver<bool>) {
        let jobs = tokio::spawn(self.clone().run_jobs(shutdown.clone()));
        let schedule = tokio::spawn(self.clone().run_scheduler(shutdown.clone()));
        let housekeeping = tokio::spawn(self.clone().run_housekeeping(shutdown));
        let _ = tokio::join!(jobs, schedule, housekeeping);
    }

    async fn run_jobs(self: Arc<Self>, mut shutdown: watch::Receiver<bool>) {
        let slots = Arc::new(Semaphore::new(self.concurrency));
        // Running jobs, and the id of each one's job (to hand back the
        // ones stopped at shutdown).
        let mut running = JoinSet::new();
        let mut claimed: HashMap<task::Id, i64> = HashMap::new();
        loop {
            while let Some(done) = running.try_join_next_with_id() {
                claimed.remove(&task_id(&done));
            }
            if *shutdown.borrow() {
                break;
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
                            let job_id = job.id;
                            let task = running.spawn(async move {
                                me.run_job(job).await;
                                drop(permit);
                            });
                            claimed.insert(task.id(), job_id);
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
                // A job ended: its slot is free for the next one now, not
                // at the next poll.
                Some(done) = running.join_next_with_id() => {
                    claimed.remove(&task_id(&done));
                }
            }
        }
        self.drain(running, claimed).await;
    }

    /// At shutdown: lets running jobs finish for `shutdown_grace`, then
    /// stops the rest and hands their jobs back to the queue (unlocked,
    /// the attempt given back), so the next process can run them at once
    /// instead of after [`STALE_AFTER`].
    async fn drain(&self, mut running: JoinSet<()>, mut claimed: HashMap<task::Id, i64>) {
        let deadline = tokio::time::sleep(self.shutdown_grace);
        tokio::pin!(deadline);
        loop {
            tokio::select! {
                done = running.join_next_with_id() => match done {
                    Some(done) => {
                        claimed.remove(&task_id(&done));
                    }
                    None => break,
                },
                () = &mut deadline => break,
            }
        }
        running.abort_all();
        while let Some(done) = running.join_next_with_id().await {
            // Finished (or panicked) before it could be stopped.
            if !matches!(&done, Err(e) if e.is_cancelled()) {
                claimed.remove(&task_id(&done));
            }
        }
        for job in claimed.into_values() {
            tracing::info!(job, "handing a job back to the queue at shutdown");
            if let Err(e) = self.store.release_job(job, &self.id, Utc::now()).await {
                tracing::warn!(job, error = %e, "couldn't hand a job back to the queue");
            }
        }
    }

    /// Runs one job and records how it went.
    async fn run_job(&self, job: Job) {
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
        let done = match result {
            Ok(true) => self.store.complete_job(job.id, &self.id).await.map(Some),
            // Back to the queue for a few seconds (spread out, so a busy
            // host's jobs come back a few at a time), attempt not counted.
            Ok(false) => {
                let wait = HOST_BUSY_WAIT + chrono::Duration::milliseconds(job.id.rem_euclid(3000));
                self.store
                    .release_job(job.id, &self.id, Utc::now() + wait)
                    .await
                    .map(|()| None)
            }
            Err(error) => {
                tracing::warn!(job = job.id, kind = %job.kind, %error, "job failed");
                self.store
                    .fail_job(job.id, &self.id, &error, Utc::now() + RETRY_AFTER)
                    .await
                    .map(|retried| Some(retried.is_some()))
            }
        };
        match done {
            // Its lock went stale and another worker took it over: that
            // run's result counts, not this one's.
            Ok(Some(false)) => {
                tracing::info!(job = job.id, kind = %job.kind,
                    "a job ran past its lock and another worker took it over; result dropped");
            }
            Ok(_) => {}
            Err(e) => tracing::warn!(job = job.id, error = %e, "couldn't record the job's result"),
        }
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

    async fn run_housekeeping(self: Arc<Self>, shutdown: watch::Receiver<bool>) {
        self.housekeeping_every(HOUSEKEEPING_FIRST, HOUSEKEEPING_EVERY, shutdown)
            .await;
    }

    /// Runs [`Worker::housekeeping`] `first` after it is called, then every
    /// `every`, until `shutdown` turns true.
    pub async fn housekeeping_every(
        &self,
        first: Duration,
        every: Duration,
        mut shutdown: watch::Receiver<bool>,
    ) {
        let mut wait = first;
        loop {
            tokio::select! {
                () = tokio::time::sleep(wait) => {}
                _ = shutdown.changed() => {}
            }
            if *shutdown.borrow() {
                return;
            }
            self.housekeeping().await;
            wait = every;
        }
    }

    /// Removes expired sessions, long-unused known devices and feeds nobody
    /// follows. Failures are logged.
    pub async fn housekeeping(&self) {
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

/// The task a [`JoinSet`] result is from.
fn task_id(done: &Result<(task::Id, ()), JoinError>) -> task::Id {
    match done {
        Ok((id, ())) => *id,
        Err(e) => e.id(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn housekeeping_first_runs_well_within_its_first_hour() {
        // A server restarted more often than hourly still sweeps.
        assert!(HOUSEKEEPING_FIRST <= Duration::from_secs(5 * 60));
        assert!(HOUSEKEEPING_FIRST < HOUSEKEEPING_EVERY);
    }
}
