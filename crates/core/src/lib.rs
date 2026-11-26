//! Lumen engine: fetching, parsing, discovery, OPML and the refresh scheduler.
//!
//! The [`Engine`] is shared by the HTTP API (web/Docker) and, later, the Tauri
//! desktop shell, so both run exactly the same code path.

pub mod accounts;
pub mod ai;
pub mod collections;
pub mod discover;
pub mod fetch;
pub mod fulltext;
pub mod imap;
pub mod integrations;
mod jobs;
pub mod media;
pub mod net;
pub mod notify;
pub mod opml;
pub mod parse;
pub mod proxy;
pub mod rsshub;
pub mod rules;
pub mod sanitize;
pub mod schedule;
pub mod scrape;
pub mod search;
pub mod secrets;
pub mod sites;
pub mod transcript;
pub mod webpush;

use std::{
    collections::{HashMap, HashSet},
    sync::{Arc, Mutex},
    time::Duration,
};

use lumen_db::{
    Db, DbError, Feed, ViewType,
    feeds::{FeedFetchMeta, NewFeed},
    now_ms,
    settings::FetchSettings,
};
pub use lumen_types::{
    Event, FeedPreview, ImportReport, PreviewEntry, RefreshReport, SubscribeRequest,
};
use tokio::sync::{Notify, Semaphore, broadcast};

use crate::{
    fetch::{FetchOutcome, build_client, fetch},
    opml::{OpmlDoc, OpmlNode},
    parse::{ParsedFeed, parse_feed},
    schedule::{IntervalInputs, jitter, next_interval_secs},
};

#[derive(Debug, thiserror::Error)]
pub enum EngineError {
    #[error(transparent)]
    Db(#[from] DbError),
    #[error("{0}")]
    Fetch(#[from] fetch::FetchError),
    #[error("{0}")]
    Parse(#[from] parse::ParseError),
    #[error("{0}")]
    Opml(#[from] opml::OpmlError),
    #[error("{0}")]
    Proxy(#[from] proxy::ProxyError),
    #[error("{0}")]
    Invalid(String),
    /// A webhook secret didn't match, or sign-in failed.
    #[error("wrong or missing credentials")]
    Unauthorized,
    /// Signed in, but not allowed (admin only, sign-up closed…).
    #[error("{0}")]
    Forbidden(String),
    #[error(transparent)]
    Other(#[from] anyhow::Error),
}

pub type EngineResult<T> = Result<T, EngineError>;

struct Inner {
    db: Db,
    /// (settings they were built from, feed client, media client)
    client: Mutex<(FetchSettings, reqwest::Client, reqwest::Client)>,
    /// Events with the user they're for (`None`: everyone).
    events: broadcast::Sender<(Option<i64>, Event)>,
    wake: Notify,
    jobs_wake: Notify,
    in_flight: Mutex<HashSet<i64>>,
    host_limits: Mutex<HashMap<String, Arc<Semaphore>>>,
    /// Disk cache root (images…). `None` disables on-disk caching.
    cache_dir: Option<std::path::PathBuf>,
    cache_writes: std::sync::atomic::AtomicU64,
    /// Recently probed image URL → (width, height, blurhash). Feeds often reuse
    /// one image (podcast artwork, logos), so this avoids re-downloading it.
    probe_memo: Mutex<HashMap<String, jobs::Probed>>,
    probe_locks: Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
    /// Compiled enabled rules per trigger; cleared whenever rules change.
    rule_cache: Mutex<HashMap<(i64, lumen_db::rules::RuleTrigger), Arc<rules::RuleSet>>>,
    /// Recent sign-in attempts by key (see `accounts`).
    login_attempts: accounts::Attempts,
    /// RSSHub route catalogue and when it was downloaded.
    rsshub_catalogue: Mutex<Option<(std::time::Instant, Arc<Vec<lumen_types::RsshubRoute>>)>>,
    /// Encrypts stored credentials (key in `DATA_DIR/secret.key`).
    secrets: secrets::SecretBox,
}

/// Cheaply cloneable engine handle.
#[derive(Clone)]
pub struct Engine(Arc<Inner>);

impl Engine {
    /// Engine without a disk cache (tests, tools).
    pub async fn new(db: Db) -> anyhow::Result<Self> {
        Self::with_cache_dir(db, None).await
    }

    /// Engine with an on-disk cache under `cache_dir` (e.g. `DATA_DIR/cache`).
    pub async fn with_cache_dir(
        db: Db,
        cache_dir: Option<std::path::PathBuf>,
    ) -> anyhow::Result<Self> {
        let settings: FetchSettings = db.settings().await?;
        let client = build_client(&settings)?;
        let (events, _) = broadcast::channel(1024);
        // The key file sits next to the cache folder, in the data folder.
        let key_path = cache_dir
            .as_ref()
            .and_then(|c| c.parent())
            .map(|d| d.join("secret.key"));
        let secrets = secrets::SecretBox::load_or_create(key_path.as_deref())?;
        net_policy(&settings);
        net::set_multi_user(db.user_count().await? > 1);
        Ok(Self(Arc::new(Inner {
            db,
            client: Mutex::new((
                settings.clone(),
                client,
                media::build_media_client(&settings)?,
            )),
            events,
            wake: Notify::new(),
            jobs_wake: Notify::new(),
            in_flight: Mutex::new(HashSet::new()),
            host_limits: Mutex::new(HashMap::new()),
            cache_dir,
            cache_writes: std::sync::atomic::AtomicU64::new(0),
            probe_memo: Mutex::new(HashMap::new()),
            probe_locks: Mutex::new(HashMap::new()),
            rule_cache: Mutex::new(HashMap::new()),
            login_attempts: Default::default(),
            rsshub_catalogue: Mutex::new(None),
            secrets,
        })))
    }

    pub fn db(&self) -> &Db {
        &self.0.db
    }

    /// Recount accounts for the private-network policy (after one is
    /// created or deleted).
    pub async fn refresh_network_policy(&self) {
        if let Ok(n) = self.0.db.user_count().await {
            net::set_multi_user(n > 1);
        }
    }

    /// Events with the user each is for (`None`: every signed-in user).
    pub fn subscribe_events(&self) -> broadcast::Receiver<(Option<i64>, Event)> {
        self.0.events.subscribe()
    }

    /// An event for everyone (it carries nothing private).
    pub fn emit(&self, e: Event) {
        let _ = self.0.events.send((None, e));
    }

    /// An event for one user's open clients.
    pub fn emit_to(&self, uid: Option<i64>, e: Event) {
        if let Some(uid) = uid {
            let _ = self.0.events.send((Some(uid), e));
        }
    }

    /// An event for the owner of a feed.
    pub(crate) async fn emit_for_feed(&self, feed_id: i64, e: Event) {
        let owner = self.0.db.owner_of("feeds", feed_id).await.ok().flatten();
        self.emit_to(owner, e);
    }

    /// Current HTTP client, rebuilt if fetch settings changed.
    /// (The private-network allowlist follows the same settings.)
    async fn client(&self) -> EngineResult<(FetchSettings, reqwest::Client)> {
        let (settings, feed, _) = self.clients().await?;
        Ok((settings, feed))
    }

    /// Client for images (follows redirects).
    pub(crate) async fn media_client(&self) -> EngineResult<(FetchSettings, reqwest::Client)> {
        let (settings, _, media) = self.clients().await?;
        Ok((settings, media))
    }

    async fn clients(&self) -> EngineResult<(FetchSettings, reqwest::Client, reqwest::Client)> {
        let settings: FetchSettings = self.0.db.settings().await?;
        let mut guard = self.0.client.lock().unwrap();
        if guard.0 != settings {
            net_policy(&settings);
            let feed = build_client(&settings)?;
            let media = media::build_media_client(&settings)?;
            *guard = (settings, feed, media);
        }
        Ok(guard.clone())
    }

    /// Resolve user input to a fetchable URL (+ RSSHub route if any).
    /// Profile addresses on popular sites without RSS map to the site's own
    /// feed or an RSSHub route (see `sites`).
    fn resolve_input(
        input: &str,
        settings: &FetchSettings,
    ) -> EngineResult<(String, Option<String>)> {
        let mapped = match sites::map(input) {
            Some(sites::SiteFeed::Unsupported { site }) => {
                return Err(EngineError::Invalid(sites::SiteFeed::unsupported_message(
                    site,
                )));
            }
            Some(m) => m.address(),
            None => None,
        };
        let input = mapped.as_deref().unwrap_or(input);
        Ok(match rsshub::parse_shorthand(input) {
            Some(route) => (rsshub::route_url(&settings.rsshub_url, &route), Some(route)),
            None => (input.trim().to_string(), None),
        })
    }

    /// Find feeds for a page/URL.
    pub async fn discover(&self, input: &str) -> EngineResult<Vec<discover::Candidate>> {
        let (settings, client) = self.client().await?;
        if rsshub::parse_shorthand(input).is_some() {
            let (url, _) = Self::resolve_input(input, &settings)?;
            return Ok(vec![discover::Candidate {
                url: input.trim().into(),
                title: Some(url),
            }]);
        }
        match sites::map(input) {
            Some(sites::SiteFeed::Unsupported { site }) => Err(EngineError::Invalid(
                sites::SiteFeed::unsupported_message(site),
            )),
            Some(m) => Ok(vec![discover::Candidate {
                url: m.address().unwrap_or_default(),
                title: Some(m.label()),
            }]),
            None => Ok(discover::discover(&client, input).await?),
        }
    }

    async fn fetch_parsed(
        &self,
        input: &str,
        scrape_cfg: Option<&lumen_types::ScrapeConfig>,
    ) -> EngineResult<(String, Option<String>, ParsedFeed, fetch::Fetched)> {
        let (settings, client) = self.client().await?;
        let (url, route) = Self::resolve_input(input, &settings)?;
        // RSSHub routes try the primary instance, then the fallbacks.
        let candidates = match &route {
            Some(r) => rsshub::candidate_urls(&settings, r),
            None => vec![
                discover::normalize_input(&url)
                    .map_err(|e| EngineError::Invalid(e.to_string()))?
                    .to_string(),
            ],
        };
        let mut last_err = None;
        for url in candidates {
            match fetch(&client, &url, None, None).await {
                Ok(FetchOutcome::Fetched(f)) => {
                    let parsed = match scrape_cfg {
                        Some(cfg) => {
                            scrape::scrape(&f.body, f.content_type.as_deref(), &f.final_url, cfg)
                                .map_err(EngineError::Invalid)?
                        }
                        None => parse_feed(&f.body, &f.final_url)?,
                    };
                    return Ok((url, route, parsed, f));
                }
                Ok(FetchOutcome::NotModified { .. }) => {
                    return Err(EngineError::Invalid(
                        "server returned 304 to an unconditional request".into(),
                    ));
                }
                Err(e) => last_err = Some(e),
            }
        }
        Err(match (last_err, &route) {
            // Explain RSSHub refusals (X and Instagram need credentials on the
            // instance; the public one won't serve them).
            (Some(e), Some(r)) => EngineError::Invalid(sites::rsshub_failure(
                r,
                &settings.rsshub_url,
                &e.to_string(),
            )),
            (Some(e), None) => EngineError::from(e),
            (None, _) => EngineError::Invalid("nothing to fetch".into()),
        })
    }

    /// Fetch and parse a feed URL for the subscribe dialog, without saving.
    pub async fn preview(&self, uid: i64, input: &str) -> EngineResult<FeedPreview> {
        let (url, route, parsed, _) = self.fetch_parsed(input, None).await?;
        let stored_url = match &route {
            Some(r) => format!("rsshub://{r}"),
            None => url.clone(),
        };
        let already = self
            .0
            .db
            .feed_by_url(uid, &stored_url)
            .await?
            .filter(|f| f.unsubscribed_at.is_none())
            .map(|f| f.id);
        Ok(FeedPreview {
            updates_per_week: updates_per_week(&parsed),
            suggested_view: suggest_view(&parsed),
            url: stored_url,
            title: parsed.title,
            description: parsed.description,
            site_url: parsed.site_url,
            image: parsed.image,
            entry_count: parsed.entries.len(),
            recent: parsed
                .entries
                .iter()
                .take(5)
                .map(|e| PreviewEntry {
                    title: e.title.clone(),
                    url: e.url.clone(),
                    published_at: e.published_at,
                })
                .collect(),
            already_subscribed: already,
        })
    }

    /// Subscribe: fetch, store the feed and its current entries, schedule refreshes.
    pub async fn subscribe(&self, uid: i64, req: SubscribeRequest) -> EngineResult<Feed> {
        let (url, route, parsed, fetched) =
            self.fetch_parsed(&req.url, req.scrape.as_ref()).await?;
        // RSSHub feeds are stored by route so changing the instance keeps working.
        let stored_url = match &route {
            Some(r) => format!("rsshub://{r}"),
            None => url,
        };
        let view_type = match (req.view_type, req.folder_id) {
            (Some(v), _) => v,
            (None, Some(fid)) => self
                .0
                .db
                .folder({
                    self.0.db.owns("folders", fid, uid).await?;
                    fid
                })
                .await?
                .default_view
                .unwrap_or_else(|| suggest_view(&parsed)),
            (None, None) => suggest_view(&parsed),
        };
        let feed = self
            .0
            .db
            .insert_feed(NewFeed {
                user_id: uid,
                url: stored_url,
                site_url: parsed.site_url.clone(),
                title: parsed.title.clone(),
                custom_title: req.title.filter(|t| !t.trim().is_empty()),
                description: parsed.description.clone(),
                image: parsed.image.clone(),
                language: parsed.language.clone(),
                folder_id: req.folder_id,
                view_type,
                is_rsshub: route.is_some(),
                rsshub_route: route,
            })
            .await?;
        if req.hide_from_timeline || req.scrape.is_some() {
            let mut settings = feed.settings.clone();
            settings.hide_from_timeline = req.hide_from_timeline;
            settings.scrape = req.scrape.clone();
            self.0
                .db
                .update_feed(
                    feed.id,
                    lumen_db::feeds::FeedPatch {
                        settings: Some(settings),
                        ..Default::default()
                    },
                )
                .await?;
        }
        self.store_fetch(&feed, parsed, fetched).await?;
        self.emit_to(Some(uid), Event::TreeChanged);
        Ok(self.0.db.feed(feed.id).await?)
    }

    async fn store_fetch(
        &self,
        feed: &Feed,
        parsed: ParsedFeed,
        f: fetch::Fetched,
    ) -> EngineResult<usize> {
        let mut parsed = parsed;
        let src = self.feed_ctx(feed).await?;
        self.rewrite_incoming(&src, &mut parsed.entries).await?;
        ai::reading::fill_languages(&mut parsed.entries);
        let out = self
            .0
            .db
            .insert_feed_entries(feed.id, &parsed.entries)
            .await?;
        self.enqueue_media_probes(&out.inserted).await?;
        let applied = self
            .apply_rules(
                lumen_db::rules::RuleTrigger::NewEntry,
                &out.inserted,
                Some(&src),
            )
            .await?;
        let mut full_text = applied.full_text;
        if !out.inserted.is_empty() && self.full_text_enabled(feed).await? {
            full_text = out.inserted.clone();
        }
        self.enqueue_full_text(&full_text).await?;
        // Entries a rule hid don't count as new for the UI.
        let visible: Vec<i64> = out
            .inserted
            .iter()
            .copied()
            .filter(|id| !applied.hidden.contains(id))
            .collect();
        let (settings, _) = self.client().await?;
        let recent = self.0.db.recent_publish_times(feed.id, 10).await?;
        let override_secs = self.interval_override(feed).await?;
        let secs = next_interval_secs(&IntervalInputs {
            settings: &settings,
            override_secs,
            ttl_minutes: parsed.ttl,
            max_age_secs: f.max_age,
            recent_ms: &recent,
            error_count: 0,
        });
        self.0
            .db
            .record_fetch_success(
                feed.id,
                FeedFetchMeta {
                    title: parsed.title,
                    site_url: parsed.site_url,
                    description: parsed.description,
                    image: parsed.image,
                    language: parsed.language,
                    ttl: parsed.ttl,
                    websub_hub: parsed.websub_hub,
                    websub_topic: parsed.websub_self,
                    etag: f.etag,
                    last_modified: f.last_modified,
                },
                now_ms() + jitter(secs, feed.id) * 1000,
            )
            .await?;
        if !visible.is_empty() {
            self.emit_for_feed(
                feed.id,
                Event::EntriesAdded {
                    feed_id: feed.id,
                    entry_ids: visible,
                },
            )
            .await;
        }
        self.emit_for_feed(feed.id, Event::FeedUpdated { feed_id: feed.id })
            .await;
        Ok(out.inserted.len())
    }

    /// The user's interval for a feed: its own override, else the nearest folder
    /// (or ancestor folder) that sets one.
    async fn interval_override(&self, feed: &Feed) -> EngineResult<Option<i64>> {
        if feed.refresh_interval_override.is_some() {
            return Ok(feed.refresh_interval_override);
        }
        match feed.folder_id {
            Some(fid) => Ok(self
                .0
                .db
                .effective_folder_settings(fid)
                .await?
                .refresh_interval_secs),
            None => Ok(None),
        }
    }

    fn host_semaphore(&self, url: &str, per_host: usize) -> Arc<Semaphore> {
        let host = url::Url::parse(url)
            .ok()
            .and_then(|u| u.host_str().map(String::from))
            .unwrap_or_default();
        self.0
            .host_limits
            .lock()
            .unwrap()
            .entry(host)
            .or_insert_with(|| Arc::new(Semaphore::new(per_host.max(1))))
            .clone()
    }

    /// Refresh one feed now. Never returns an error for fetch problems: those
    /// are recorded on the feed and reported in the result.
    pub async fn refresh_feed(&self, feed: &Feed) -> EngineResult<RefreshReport> {
        let (settings, client) = self.client().await?;
        let candidates = match (&feed.rsshub_route, feed.is_rsshub) {
            (Some(route), true) => rsshub::candidate_urls(&settings, route),
            _ => vec![feed.url.clone()],
        };
        // RSSHub feeds move on to the next instance when one fails.
        let mut result = Err(fetch::FetchError::Request("no address to fetch".into()));
        for candidate in candidates {
            let permit = self
                .host_semaphore(&candidate, settings.per_host_concurrency)
                .acquire_owned()
                .await;
            result = fetch(
                &client,
                &candidate,
                feed.etag.as_deref(),
                feed.last_modified.as_deref(),
            )
            .await;
            drop(permit);
            if result.is_ok() {
                break;
            }
        }

        let override_secs = self.interval_override(feed).await?;
        // Err carries the message and an optional server-requested delay (Retry-After).
        let outcome: Result<(usize, bool), (String, Option<i64>)> = match result {
            Ok(FetchOutcome::NotModified { max_age }) => {
                let recent = self.0.db.recent_publish_times(feed.id, 10).await?;
                let secs = next_interval_secs(&IntervalInputs {
                    settings: &settings,
                    override_secs,
                    ttl_minutes: feed.ttl,
                    max_age_secs: max_age,
                    recent_ms: &recent,
                    error_count: 0,
                });
                self.0
                    .db
                    .record_not_modified(feed.id, now_ms() + jitter(secs, feed.id) * 1000)
                    .await?;
                Ok((0, true))
            }
            Ok(FetchOutcome::Fetched(f)) => {
                if let Some(new_url) = &f.moved_permanently_to
                    && !feed.is_rsshub
                    && new_url != &feed.url
                {
                    if self.0.db.migrate_feed_url(feed.id, new_url).await? {
                        tracing::info!(feed_id = feed.id, from = %feed.url, to = %new_url, "feed moved permanently");
                    } else {
                        tracing::warn!(feed_id = feed.id, to = %new_url, "feed moved to a URL that is already subscribed");
                    }
                }
                let body = f.body.clone();
                let final_url = f.final_url.clone();
                let content_type = f.content_type.clone();
                let scrape_cfg = feed.settings.scrape.clone();
                // Parsing is CPU-bound; keep it off the async workers.
                let parsed = tokio::task::spawn_blocking(move || match scrape_cfg {
                    Some(cfg) => scrape::scrape(&body, content_type.as_deref(), &final_url, &cfg),
                    None => parse_feed(&body, &final_url).map_err(|e| e.to_string()),
                })
                .await
                .map_err(|e| EngineError::Other(e.into()))?;
                match parsed {
                    Ok(p) => Ok((self.store_fetch(feed, p, f).await?, false)),
                    Err(e) => Err((e, None)),
                }
            }
            Err(e) => {
                let retry_after = match &e {
                    fetch::FetchError::Status { retry_after, .. } => *retry_after,
                    _ => None,
                };
                Err((e.to_string(), retry_after))
            }
        };

        match outcome {
            Ok((new_entries, not_modified)) => Ok(RefreshReport {
                feed_id: feed.id,
                new_entries,
                not_modified,
                error: None,
            }),
            Err((error, retry_after)) => {
                let backoff = next_interval_secs(&IntervalInputs {
                    settings: &settings,
                    override_secs,
                    ttl_minutes: None,
                    max_age_secs: None,
                    recent_ms: &[],
                    error_count: feed.error_count + 1,
                });
                // Honour Retry-After (429/503), bounded by the maximum interval.
                let secs = retry_after
                    .map(|ra| ra.max(backoff).min(settings.max_interval_secs.max(60)))
                    .unwrap_or(backoff);
                self.0
                    .db
                    .record_fetch_error(feed.id, &error, now_ms() + secs * 1000)
                    .await?;
                tracing::debug!(feed_id = feed.id, %error, "feed refresh failed");
                self.emit_for_feed(
                    feed.id,
                    Event::FeedError {
                        feed_id: feed.id,
                        error: error.clone(),
                    },
                )
                .await;
                Ok(RefreshReport {
                    feed_id: feed.id,
                    new_entries: 0,
                    not_modified: false,
                    error: Some(error),
                })
            }
        }
    }

    /// Queue feeds for an immediate refresh by the scheduler.
    pub async fn request_refresh(&self, feed_ids: &[i64]) -> EngineResult<()> {
        self.0.db.mark_feeds_due(feed_ids).await?;
        self.0.wake.notify_one();
        Ok(())
    }

    /// Run one scheduler pass: refresh every due feed with bounded concurrency.
    pub async fn refresh_due(&self) -> EngineResult<(usize, usize)> {
        let (settings, _) = self.client().await?;
        let due = self
            .0
            .db
            .due_feeds(now_ms(), (settings.concurrency * 8).max(32) as i64)
            .await?;
        let due: Vec<Feed> = {
            let mut inflight = self.0.in_flight.lock().unwrap();
            due.into_iter().filter(|f| inflight.insert(f.id)).collect()
        };
        if due.is_empty() {
            return Ok((0, 0));
        }
        let count = due.len();
        // Each owner hears about their own feeds.
        let mut owners: HashMap<i64, Option<i64>> = HashMap::new();
        let mut per_owner: HashMap<Option<i64>, (usize, usize)> = HashMap::new();
        for f in &due {
            let o = self.0.db.owner_of("feeds", f.id).await.unwrap_or(None);
            owners.insert(f.id, o);
            per_owner.entry(o).or_default().0 += 1;
        }
        for (o, (n, _)) in &per_owner {
            self.emit_to(*o, Event::RefreshStarted { feeds: *n });
        }
        let global = Arc::new(Semaphore::new(settings.concurrency.max(1)));
        let mut set = tokio::task::JoinSet::new();
        for feed in due {
            let engine = self.clone();
            let global = global.clone();
            set.spawn(async move {
                let _permit = global.acquire_owned().await;
                let r = engine.refresh_feed(&feed).await;
                engine.0.in_flight.lock().unwrap().remove(&feed.id);
                (feed.id, r)
            });
        }
        let mut new_entries = 0;
        while let Some(r) = set.join_next().await {
            match r {
                Ok((id, Ok(rep))) => {
                    new_entries += rep.new_entries;
                    let o = owners.get(&id).copied().flatten();
                    per_owner.entry(o).or_default().1 += rep.new_entries;
                }
                Ok((_, Err(e))) => tracing::warn!(error = %e, "refresh task failed"),
                Err(e) => tracing::error!(error = %e, "refresh task panicked"),
            }
        }
        for (o, (feeds, new_entries)) in per_owner {
            self.emit_to(o, Event::RefreshFinished { feeds, new_entries });
        }
        Ok((count, new_entries))
    }

    /// Background loop: refresh due feeds, purge per retention policy. Runs until
    /// the task is dropped.
    pub async fn run_scheduler(self) {
        let mut last_purge = 0i64;
        loop {
            if let Err(e) = self.refresh_due().await {
                tracing::error!(error = %e, "scheduler pass failed");
            }
            if now_ms() - last_purge > 3_600_000 {
                last_purge = now_ms();
                if let Err(e) = self.apply_retention().await {
                    tracing::warn!(error = %e, "retention purge failed");
                }
            }
            tokio::select! {
                _ = self.0.wake.notified() => {}
                _ = tokio::time::sleep(Duration::from_secs(15)) => {}
            }
        }
    }

    async fn apply_retention(&self) -> EngineResult<()> {
        self.0.db.purge_unsubscribed().await?;
        self.evict_image_cache().await?;
        let s: FetchSettings = self.0.db.settings().await?;
        if let Some(days) = s.retention_days.filter(|d| *d > 0) {
            let n = self
                .0
                .db
                .purge_read_entries(now_ms() - days * 86_400_000)
                .await?;
            if n > 0 {
                tracing::info!(deleted = n, "retention policy purged read entries");
                self.emit(Event::UnreadChanged);
            }
        }
        Ok(())
    }

    /// Import an OPML document, recreating its folder hierarchy. Feeds are
    /// stored immediately (no network) and fetched by the scheduler.
    pub async fn import_opml(
        &self,
        uid: i64,
        xml: &str,
        into_folder: Option<i64>,
    ) -> EngineResult<ImportReport> {
        self.import_opml_selected(uid, xml, into_folder, None).await
    }

    /// Import only the feeds whose URLs are in `include` (all when `None`).
    /// Folders that would end up empty because of the selection are skipped.
    pub async fn import_opml_selected(
        &self,
        uid: i64,
        xml: &str,
        into_folder: Option<i64>,
        include: Option<&[String]>,
    ) -> EngineResult<ImportReport> {
        let mut doc: OpmlDoc = opml::parse(xml)?;
        if let Some(inc) = include {
            let set: HashSet<&str> = inc.iter().map(String::as_str).collect();
            doc.root = opml::retain_feeds(doc.root, &|url| set.contains(url));
        }
        if let Some(f) = into_folder {
            self.0.db.owns("folders", f, uid).await?;
        }
        let mut report = ImportReport::default();
        let before = self.0.db.folders(uid).await?.len();
        let mut stack: Vec<(Option<i64>, &[OpmlNode])> = vec![(into_folder, &doc.root)];
        while let Some((parent, nodes)) = stack.pop() {
            for node in nodes {
                match node {
                    OpmlNode::Folder { name, children } => {
                        let f = self.0.db.ensure_folder(uid, parent, name).await?;
                        stack.push((Some(f.id), children));
                    }
                    OpmlNode::Feed(feed) => {
                        if self
                            .0
                            .db
                            .feed_by_url(uid, &feed.xml_url)
                            .await?
                            .is_some_and(|f| f.unsubscribed_at.is_none())
                        {
                            report.feeds_skipped += 1;
                            continue;
                        }
                        let route = rsshub::parse_shorthand(&feed.xml_url);
                        self.0
                            .db
                            .insert_feed(NewFeed {
                                user_id: uid,
                                url: feed.xml_url.clone(),
                                title: feed.title.clone(),
                                site_url: feed.html_url.clone(),
                                folder_id: parent,
                                view_type: feed.view.unwrap_or_default(),
                                is_rsshub: route.is_some(),
                                rsshub_route: route,
                                ..Default::default()
                            })
                            .await?;
                        report.feeds_added += 1;
                    }
                }
            }
        }
        report.folders_created = self.0.db.folders(uid).await?.len() - before;
        self.emit_to(Some(uid), Event::TreeChanged);
        self.0.wake.notify_one();
        Ok(report)
    }

    pub async fn export_opml(&self, uid: i64) -> EngineResult<String> {
        self.export_opml_with(uid, lumen_types::OpmlLayout::Folders, false)
            .await
    }

    /// Export with a layout (nested folders, by view, flat) and optionally
    /// with `rsshub://` routes resolved to full URLs on the configured instance.
    pub async fn export_opml_with(
        &self,
        uid: i64,
        layout: lumen_types::OpmlLayout,
        resolve_rsshub: bool,
    ) -> EngineResult<String> {
        let tree = self.0.db.tree(uid).await?;
        let rsshub = if resolve_rsshub {
            Some(self.client().await?.0.rsshub_url)
        } else {
            None
        };
        Ok(opml::export_with(
            &tree,
            "Lumen subscriptions",
            layout,
            rsshub.as_deref(),
        ))
    }

    /// Parse an OPML file and report what an import would do.
    pub async fn preview_opml(
        &self,
        uid: i64,
        xml: &str,
    ) -> EngineResult<lumen_types::OpmlPreview> {
        use lumen_types::OpmlPreviewNode as P;
        let doc = opml::parse(xml)?;
        let subscribed: HashSet<String> = self
            .0
            .db
            .feeds(uid)
            .await?
            .into_iter()
            .map(|f| f.url)
            .collect();
        fn conv(nodes: &[OpmlNode], subscribed: &HashSet<String>) -> Vec<P> {
            nodes
                .iter()
                .map(|n| match n {
                    OpmlNode::Folder { name, children } => P::Folder {
                        name: name.clone(),
                        children: conv(children, subscribed),
                    },
                    OpmlNode::Feed(f) => P::Feed {
                        url: f.xml_url.clone(),
                        title: f.title.clone(),
                        site_url: f.html_url.clone(),
                        subscribed: subscribed.contains(&f.xml_url),
                    },
                })
                .collect()
        }
        Ok(lumen_types::OpmlPreview {
            title: doc.title.clone(),
            feed_count: doc.feed_count(),
            nodes: conv(&doc.root, &subscribed),
        })
    }

    /// "Re-fetch feed": forget cache validators and refresh right away.
    pub async fn refetch_feed(&self, id: i64) -> EngineResult<RefreshReport> {
        self.0.db.reset_feed_cache(id).await?;
        let feed = self.0.db.feed(id).await?;
        self.refresh_feed(&feed).await
    }
}

/// Average posts per week across the feed's dated entries.
pub fn updates_per_week(p: &ParsedFeed) -> Option<f64> {
    let mut ts: Vec<i64> = p.entries.iter().filter_map(|e| e.published_at).collect();
    if ts.len() < 2 {
        return None;
    }
    ts.sort_unstable();
    let span_weeks = (ts[ts.len() - 1] - ts[0]) as f64 / (7.0 * 86_400_000.0);
    if span_weeks <= 0.0 {
        return None;
    }
    Some(((ts.len() - 1) as f64 / span_weeks * 10.0).round() / 10.0)
}

/// Guess the best view from feed contents.
pub fn suggest_view(p: &ParsedFeed) -> ViewType {
    use lumen_db::MediaKind;
    let n = p.entries.len().max(1);
    let with = |pred: &dyn Fn(&lumen_db::NewEntry) -> bool| {
        p.entries.iter().filter(|e| pred(e)).count() * 2 > n
    };
    let host = p.site_url.as_deref().unwrap_or("");
    if host.contains("youtube.com") || host.contains("bilibili.com") || host.contains("vimeo.com") {
        return ViewType::Videos;
    }
    if with(&|e| {
        e.attachments
            .iter()
            .any(|a| a.mime.as_deref().is_some_and(|m| m.starts_with("audio/")))
    }) {
        return ViewType::Audio;
    }
    if with(&|e| e.media.iter().any(|m| m.kind == MediaKind::Video)) {
        return ViewType::Videos;
    }
    // Picture feeds: images and almost no text.
    if with(&|e| {
        e.media.iter().any(|m| m.kind == MediaKind::Image)
            && e.description.as_deref().map_or(0, |d| d.chars().count()) < 80
    }) {
        return ViewType::Pictures;
    }
    // Social: short posts, mostly no titles.
    if with(&|e| e.title.is_none() || e.title == e.description) {
        return ViewType::Social;
    }
    ViewType::Articles
}

/// The admin's RSSHub instances may live on the private network (a
/// sidecar): keep them reachable under the private-network policy.
fn net_policy(s: &FetchSettings) {
    net::set_allowed_hosts(
        std::iter::once(s.rsshub_url.as_str())
            .chain(s.rsshub_fallbacks.iter().map(|i| i.url.as_str())),
    );
}
