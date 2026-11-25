//! Background job worker. Job kinds:
//!
//! * `probe_media`: compute image dimensions (and a blurhash for the first
//!   image) of a newly inserted entry.
//!
//! Later milestones add AI summaries, actions, digests… on the same queue.

use std::time::Duration;

use lumen_db::{MediaKind, jobs::Job, now_ms, settings::MediaSettings};
use serde::{Deserialize, Serialize};

use crate::{
    Engine, EngineResult,
    media::{MAX_IMAGE_BYTES, blurhash_of, fetch_image, probe_dimensions},
};

pub const PROBE_MEDIA: &str = "probe_media";
/// Probe at most this many images per entry.
const MAX_IMAGES_PER_ENTRY: usize = 8;
/// Jobs processed in parallel.
const JOB_CONCURRENCY: i64 = 8;

/// Memoised probe result for one image URL.
#[derive(Debug, Clone)]
pub(crate) struct Probed {
    size: Option<(u32, u32)>,
    blurhash: Option<String>,
    /// Fetching or decoding failed: don't try this URL again for now.
    failed: bool,
}

/// The memo is simply cleared when it grows past this many URLs.
const PROBE_MEMO_MAX: usize = 4096;

#[derive(Debug, Serialize, Deserialize)]
struct ProbeMedia {
    entry_id: i64,
}

impl Engine {
    pub(crate) async fn enqueue_media_probes(&self, entry_ids: &[i64]) -> EngineResult<()> {
        if entry_ids.is_empty() {
            return Ok(());
        }
        let s: MediaSettings = self.db().settings().await?;
        if !s.probe_dimensions && !s.blurhash {
            return Ok(());
        }
        let now = now_ms();
        for id in entry_ids {
            self.db()
                .enqueue_job(
                    PROBE_MEDIA,
                    Some(&id.to_string()),
                    &ProbeMedia { entry_id: *id },
                    now,
                )
                .await?;
        }
        self.0.jobs_wake.notify_one();
        Ok(())
    }

    /// Process queued jobs until the task is dropped.
    pub async fn run_jobs(self) {
        match self.db().requeue_stale_jobs().await {
            Ok(n) if n > 0 => {
                tracing::info!(jobs = n, "re-queued jobs interrupted by the last shutdown")
            }
            Err(e) => tracing::warn!(error = %e, "could not re-queue stale jobs"),
            _ => {}
        }
        loop {
            match self.run_jobs_once().await {
                Ok(0) => {
                    tokio::select! {
                        _ = self.0.jobs_wake.notified() => {}
                        _ = tokio::time::sleep(Duration::from_secs(10)) => {}
                    }
                }
                Ok(_) => {}
                Err(e) => {
                    tracing::error!(error = %e, "job worker error");
                    tokio::time::sleep(Duration::from_secs(5)).await;
                }
            }
        }
    }

    /// Claim and run one batch of due jobs. Returns how many ran.
    pub async fn run_jobs_once(&self) -> EngineResult<usize> {
        let jobs = self.db().claim_jobs(JOB_CONCURRENCY).await?;
        let n = jobs.len();
        let mut set = tokio::task::JoinSet::new();
        for job in jobs {
            let engine = self.clone();
            set.spawn(async move {
                let result = engine.run_job(&job).await;
                match result {
                    Ok(()) => engine.db().complete_job(job.id).await,
                    Err(e) => {
                        tracing::debug!(job = job.id, kind = %job.kind, error = %e, "job failed");
                        engine.db().fail_job(&job, &e.to_string()).await
                    }
                }
            });
        }
        while let Some(r) = set.join_next().await {
            if let Ok(Err(e)) = r {
                tracing::warn!(error = %e, "could not record job result");
            }
        }
        Ok(n)
    }

    fn remember_probe(&self, url: &str, p: Probed) {
        let mut memo = self.0.probe_memo.lock().unwrap();
        if memo.len() >= PROBE_MEMO_MAX {
            memo.clear();
        }
        memo.insert(url.to_string(), p);
    }

    fn probe_lock(&self, url: &str) -> std::sync::Arc<tokio::sync::Mutex<()>> {
        let mut locks = self.0.probe_locks.lock().unwrap();
        if locks.len() >= PROBE_MEMO_MAX {
            // Drop locks nobody holds any more.
            locks.retain(|_, l| std::sync::Arc::strong_count(l) > 1);
        }
        locks.entry(url.to_string()).or_default().clone()
    }

    async fn run_job(&self, job: &Job) -> EngineResult<()> {
        match job.kind.as_str() {
            PROBE_MEDIA => {
                let p: ProbeMedia = job
                    .payload()
                    .map_err(|e| crate::EngineError::Invalid(e.to_string()))?;
                self.probe_entry_media(p.entry_id).await
            }
            crate::fulltext::FULL_TEXT => {
                let p: crate::fulltext::FullTextJob = job
                    .payload()
                    .map_err(|e| crate::EngineError::Invalid(e.to_string()))?;
                // Pages that can't be extracted aren't retried; the entry keeps its feed content.
                if let Err(e) = self.extract_full_text(p.entry_id).await {
                    tracing::debug!(entry = p.entry_id, error = %e, "full-text extraction failed");
                }
                Ok(())
            }
            crate::ai::reading::SUMMARY_JOB | crate::ai::reading::TRANSLATE_JOB => {
                let p: crate::ai::reading::AiJob = job
                    .payload()
                    .map_err(|e| crate::EngineError::Invalid(e.to_string()))?;
                self.run_ai_job(&job.kind, p).await
            }
            crate::rules::WEBHOOK => {
                let p: crate::rules::WebhookJob = job
                    .payload()
                    .map_err(|e| crate::EngineError::Invalid(e.to_string()))?;
                self.send_webhook(&p).await
            }
            other => Err(crate::EngineError::Invalid(format!(
                "unknown job kind {other}"
            ))),
        }
    }

    /// Fill in width/height (and the first image's blurhash) for an entry.
    /// Individual image failures are ignored: the entry simply keeps no size.
    pub async fn probe_entry_media(&self, entry_id: i64) -> EngineResult<()> {
        let entry = match self.db().entry(entry_id).await {
            Ok(e) => e,
            Err(lumen_db::DbError::NotFound) => return Ok(()),
            Err(e) => return Err(e.into()),
        };
        let s: MediaSettings = self.db().settings().await?;
        let (fetch_settings, client) = self.media_client().await?;
        let mut media = entry.media.clone();
        let mut first_image_done = false;
        for m in media.iter_mut().take(MAX_IMAGES_PER_ENTRY) {
            // Videos: size their preview image so grids can reserve space.
            let target = match m.kind {
                MediaKind::Image => Some(m.url.clone()),
                MediaKind::Video => m.preview_url.clone(),
                MediaKind::Audio => None,
            };
            let Some(url) = target else { continue };
            let want_hash_here = s.blurhash && !first_image_done && m.blurhash.is_none();
            // Single-flight per URL: parallel jobs for the same image wait for the
            // first fetch and then reuse its memoised result.
            let url_lock = self.probe_lock(&url);
            let _flight = url_lock.lock().await;
            let memo = self.0.probe_memo.lock().unwrap().get(&url).cloned();
            if let Some(p) = memo
                && (p.failed || p.blurhash.is_some() || !want_hash_here)
            {
                if let Some((w, h)) = p.size {
                    m.width = m.width.or(Some(w));
                    m.height = m.height.or(Some(h));
                }
                if want_hash_here {
                    first_image_done = true;
                    m.blurhash = p.blurhash;
                }
                continue;
            }
            let _permit = self
                .host_semaphore(&url, fetch_settings.per_host_concurrency)
                .acquire_owned()
                .await;

            if want_hash_here {
                first_image_done = true;
                if let Some((bytes, _)) = fetch_image(&client, &url, MAX_IMAGE_BYTES).await
                    && let Ok(Some((hash, w, h))) =
                        tokio::task::spawn_blocking(move || blurhash_of(&bytes)).await
                {
                    m.blurhash = Some(hash.clone());
                    m.width = m.width.or(Some(w));
                    m.height = m.height.or(Some(h));
                    self.remember_probe(
                        &url,
                        Probed {
                            size: Some((w, h)),
                            blurhash: Some(hash),
                            failed: false,
                        },
                    );
                    continue;
                }
            }
            if s.probe_dimensions && m.width.is_none() {
                match probe_dimensions(&client, &url).await {
                    Some((w, h)) => {
                        m.width = Some(w);
                        m.height = Some(h);
                        self.remember_probe(
                            &url,
                            Probed {
                                size: Some((w, h)),
                                blurhash: None,
                                failed: false,
                            },
                        );
                    }
                    None => self.remember_probe(
                        &url,
                        Probed {
                            size: None,
                            blurhash: None,
                            failed: true,
                        },
                    ),
                }
            }
        }
        // Always record the attempt (media_probed_at) so it isn't retried.
        self.db().set_probed_media(entry_id, &media).await?;
        Ok(())
    }
}
