//! Refreshing one feed: fetch (conditional GET, through the SSRF guard),
//! parse and sanitise (lumen-core; a page-to-feed feed's page is scraped
//! with its selectors instead), store new entries in one transaction with
//! what subscribers' rules and full-text settings make of them, schedule
//! the next check, and tell subscribers. New
//! entries of feeds shown in picture views get their first picture's
//! thumbnail made in the background.

use std::{
    collections::{HashMap, HashSet},
    sync::{Arc, Mutex},
    time::Duration,
};

use chrono::{DateTime, Utc};
use lumen_api::jobs::enqueue_full_text_job;
use lumen_api::{
    events::{Event, Events},
    fetch_settings::LiveSettings,
    push::{PushSlot, push_notice},
    rules::{RuleCache, UserRules, evaluate_new, new_entry_ctx, rewritten_title, source_ctx},
    thumbnail::{ImageLoader, MAX_WARM_PER_REFRESH, first_picture},
};
use lumen_core::{
    FetchError, FetchOutcome, Fetched, Fetcher, ParsedEntry, ParsedFeed, Validators, fulltext,
    parse_feed, rsshub,
    rules::SourceCtx,
    scrape::{self, ScrapeConfig},
};
use lumen_store::{EntryBatch, FetchSuccess, NewEntry, Store, StoreError};
use sha2::{Digest, Sha256};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};

use crate::schedule::{self, Bounds, Inputs};

/// How a refresh ended (for logs and tests).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// New entries were stored (possibly zero).
    Updated {
        new_entries: usize,
    },
    NotModified,
    /// The fetch or parse failed; the feed backs off.
    Failed {
        error_count: i32,
    },
    /// The feed no longer exists.
    Gone,
    /// Its host already has its share of jobs fetching and waiting:
    /// nothing was fetched; try again shortly.
    HostBusy,
}

/// Limits concurrent fetches per host, so one site with many feeds isn't
/// hammered, and how many jobs wait for one host, so a slow host can't
/// take every worker slot: past `per_host` waiting, a job is turned away
/// at once and goes back to the queue.
#[derive(Debug)]
pub struct HostLimits {
    per_host: usize,
    hosts: Mutex<HashMap<String, Host>>,
}

#[derive(Debug, Clone)]
struct Host {
    /// Fetches at once.
    fetching: Arc<Semaphore>,
    /// Jobs fetching or waiting to (twice the fetches: the next ones are
    /// ready the moment a fetch ends).
    admitted: Arc<Semaphore>,
}

/// A fetch's turn at its host; dropping it ends the turn.
#[derive(Debug)]
pub struct HostPermit {
    _fetching: OwnedSemaphorePermit,
    _admitted: OwnedSemaphorePermit,
}

impl HostLimits {
    pub fn new(per_host: usize) -> Self {
        Self {
            per_host,
            hosts: Mutex::new(HashMap::new()),
        }
    }

    /// Waits for a turn to fetch from `url`'s host, unless as many jobs as
    /// may fetch from it are already waiting: then `None` at once.
    pub async fn acquire(&self, url: &str) -> Option<HostPermit> {
        let host = url::Url::parse(url)
            .ok()
            .and_then(|u| u.host_str().map(str::to_ascii_lowercase))
            .unwrap_or_default();
        let host = {
            let mut hosts = self.hosts.lock().expect("not poisoned");
            // Forget idle hosts now and then so the map stays small.
            if hosts.len() > 10_000 {
                hosts.retain(|_, h| Arc::strong_count(&h.admitted) > 1);
            }
            hosts
                .entry(host)
                .or_insert_with(|| Host {
                    fetching: Arc::new(Semaphore::new(self.per_host)),
                    admitted: Arc::new(Semaphore::new(self.per_host * 2)),
                })
                .clone()
        };
        let admitted = host.admitted.try_acquire_owned().ok()?;
        let fetching = host.fetching.acquire_owned().await.expect("never closed");
        Some(HostPermit {
            _fetching: fetching,
            _admitted: admitted,
        })
    }
}

/// Everything a refresh needs. Cheap to share behind an `Arc`.
pub struct Refresher {
    pub store: Store,
    pub fetcher: Fetcher,
    /// RSSHub instances and refresh interval bounds, as an admin last set
    /// them (shared with the API, read on every refresh).
    pub settings: LiveSettings,
    pub events: Events,
    pub hosts: HostLimits,
    /// Compiled rules per user, shared with the API (which invalidates it).
    pub rules: RuleCache,
    /// Web Push for rules' "notify me" (empty: push off).
    pub push: PushSlot,
    /// Warms the image proxy's thumbnails of new entries (`None`: never).
    pub images: Option<ImageLoader>,
}

/// Most notify events one refresh sends one user (a feed's first fetch can
/// bring dozens of entries).
pub const MAX_NOTIFY_PER_REFRESH: usize = 10;
/// Most new entries per refresh whose full text is fetched on arrival (the
/// newest ones; a feed's first fetch can bring dozens).
pub const MAX_FULL_TEXT_PER_REFRESH: usize = 20;
/// Pages larger than this aren't read for full text.
const MAX_PAGE_BYTES: usize = 5 * 1024 * 1024;
const PAGE_TIMEOUT: Duration = Duration::from_secs(20);

/// What acting on a feed's new entries needs, loaded before they are
/// stored.
#[derive(Default)]
struct Arrival {
    /// Everyone who follows the feed.
    subscribers: Vec<i64>,
    /// A subscriber asked for every new entry's full text.
    full_text: bool,
    /// Subscribers whose rules act on new entries, with their rules and the
    /// feed as they see it.
    rules: Vec<(i64, Arc<UserRules>, SourceCtx)>,
    /// Subscribers who muted or hid the feed: no notifications.
    quiet: HashSet<i64>,
}

/// What subscribers' rules did to a batch of new entries.
#[derive(Debug, Default)]
struct RulesApplied {
    /// Entries hidden, per user.
    hidden: HashMap<i64, usize>,
    /// Notify events to send, per user, in entry order.
    notify: Vec<(i64, Event)>,
    /// Entries a rule asked to fetch the full text of.
    full_text: Vec<i64>,
}

enum Failure {
    Fetch(FetchError),
    Other(String),
}

impl Failure {
    fn message(&self) -> String {
        match self {
            Failure::Fetch(e) => e.to_string(),
            Failure::Other(m) => m.clone(),
        }
    }

    fn retry_after(&self) -> Option<Duration> {
        match self {
            Failure::Fetch(FetchError::Status {
                retry_after: Some(secs),
                ..
            }) => Some(Duration::from_secs(secs.clamp(&0, &86_400).unsigned_abs())),
            _ => None,
        }
    }
}

impl Refresher {
    /// The refresh interval bounds in effect.
    pub fn bounds(&self) -> Bounds {
        let r = self.settings.get().refresh;
        let secs = |s: i64| Duration::from_secs(s.unsigned_abs());
        Bounds {
            min: secs(r.min_secs),
            default: secs(r.default_secs),
            max: secs(r.max_secs),
        }
    }

    pub async fn refresh(&self, feed_id: i64) -> Result<Outcome, StoreError> {
        self.refresh_with(feed_id, false).await
    }

    /// A re-fetch someone asked for: ignores HTTP caches, then tells `user`
    /// how it went ([`Event::FeedRefreshed`]).
    pub async fn refetch_for(&self, feed_id: i64, user: i64) -> Result<Outcome, StoreError> {
        let outcome = self.refresh_with(feed_id, true).await?;
        let (new_entries, error) = match &outcome {
            Outcome::HostBusy => return Ok(outcome),
            Outcome::Updated { new_entries } => (Some(*new_entries), None),
            Outcome::NotModified => (Some(0), None),
            Outcome::Failed { .. } => (
                None,
                Some(
                    self.store
                        .feed(feed_id)
                        .await?
                        .last_error
                        .unwrap_or_else(|| "the fetch failed".into()),
                ),
            ),
            Outcome::Gone => (None, Some("the feed no longer exists".into())),
        };
        self.events.send(
            user,
            Event::FeedRefreshed {
                feed_id,
                new_entries,
                error,
            },
        );
        Ok(outcome)
    }

    /// Fetches, parses and stores one feed. `force` ignores the validators
    /// (ETag, Last-Modified) so the server sends the whole feed again.
    pub async fn refresh_with(&self, feed_id: i64, force: bool) -> Result<Outcome, StoreError> {
        let feed = match self.store.feed(feed_id).await {
            Ok(feed) => feed,
            Err(StoreError::NotFound) => return Ok(Outcome::Gone),
            Err(e) => return Err(e),
        };
        // Page to feed (ADR 0016): the page is fetched, the selectors make
        // the entries.
        let scrape = if feed.url.starts_with("scrape://") {
            match self.scrape_config(feed_id).await? {
                Ok(found) => Some(found),
                Err(message) => {
                    return self
                        .fail(feed_id, feed.error_count, Failure::Other(message))
                        .await;
                }
            }
        } else {
            None
        };
        let urls = match rsshub::parse_shorthand(&feed.url) {
            _ if let Some((page, _)) = &scrape => vec![page.clone()],
            Some(route) => match &self.settings.get().rsshub {
                Some(settings) => rsshub::candidate_urls(settings, &route),
                None => {
                    return self
                        .fail(
                            feed_id,
                            feed.error_count,
                            Failure::Other("this server has no RSSHub instance".into()),
                        )
                        .await;
                }
            },
            None => vec![feed.url.clone()],
        };
        let validators = if force {
            Validators::default()
        } else {
            Validators {
                etag: feed.etag.clone(),
                last_modified: feed.last_modified.clone(),
            }
        };
        let Some(_permit) = self.hosts.acquire(&urls[0]).await else {
            return Ok(Outcome::HostBusy);
        };

        let mut last_failure = None;
        for (n, url) in urls.iter().enumerate() {
            // Validators belong to the primary URL only.
            let v = if n == 0 {
                validators.clone()
            } else {
                Validators::default()
            };
            let outcome = match &scrape {
                Some(_) => {
                    self.fetcher
                        .fetch_page(url, &v, scrape::MAX_PAGE_BYTES)
                        .await
                }
                None => self.fetcher.fetch(url, &v).await,
            };
            match outcome {
                Ok(FetchOutcome::NotModified { max_age }) => {
                    let next = self
                        .next_check(feed_id, feed.ttl_minutes.map(i64::from), max_age)
                        .await?;
                    self.store.record_not_modified(feed_id, next).await?;
                    if feed.error_count > 0 {
                        self.notify_feed(feed_id).await?;
                    }
                    return Ok(Outcome::NotModified);
                }
                Ok(FetchOutcome::Fetched(fetched)) => {
                    let body = fetched.body.clone();
                    let base = fetched.final_url.clone();
                    let content_type = fetched.content_type.clone();
                    let config = scrape.as_ref().map(|(_, c)| c.clone());
                    let parsed = tokio::task::spawn_blocking(move || match config {
                        Some(c) => scrape::scrape(&body, content_type.as_deref(), &base, &c)
                            .map_err(|e| e.0),
                        None => parse_feed(&body, &base).map_err(|e| format!("not a feed: {e}")),
                    })
                    .await;
                    let parsed = match parsed {
                        Ok(Ok(p)) => p,
                        Ok(Err(e)) => {
                            last_failure = Some(Failure::Other(e));
                            continue;
                        }
                        Err(e) => {
                            last_failure = Some(Failure::Other(format!("parser crashed: {e}")));
                            continue;
                        }
                    };
                    let entries: Vec<NewEntry> = parsed.entries.iter().map(to_new_entry).collect();
                    // Rules see the feed as this fetch describes it.
                    let title = clean_opt(parsed.title.as_ref());
                    let site_url = clean_opt(parsed.site_url.as_ref());
                    let renamed = (title.is_some() && title != feed.title)
                        || (site_url.is_some() && site_url != feed.site_url);
                    if renamed {
                        self.store
                            .record_feed_title(feed_id, title.as_deref(), site_url.as_deref())
                            .await?;
                    }
                    // Loaded before the entries' transaction, so it waits for
                    // nothing else.
                    let arrival = self.arrival(feed_id).await?;
                    // Data the database refuses (it shouldn't, after
                    // `to_new_entry`) is a failed fetch, so the feed backs off
                    // and shows the error, instead of being retried every
                    // minute.
                    let mut batch = match self.store.begin_insert_entries(feed_id, &entries).await {
                        Ok(batch) => batch,
                        Err(StoreError::Db(e)) => {
                            tracing::warn!(feed_id, error = %e, "couldn't store the feed's entries");
                            return self
                                .fail(
                                    feed_id,
                                    feed.error_count,
                                    Failure::Other("the feed has entries Lumen can't store".into()),
                                )
                                .await;
                        }
                        Err(e) => return Err(e),
                    };
                    // Subscribers' rule actions and full-text jobs commit with
                    // the entries: a refresh that fails or stops before the
                    // commit stores nothing, so the next one sees the same
                    // entries as new and does it all again.
                    let applied = self.apply_rules(&mut batch, feed_id, &arrival).await?;
                    self.queue_full_text(&mut batch, &arrival, &applied.full_text)
                        .await?;
                    let (inserted, stored_seq) = batch.commit().await?;

                    // Stored. Nothing from here on fails the refresh: a retry
                    // wouldn't see these entries as new again.
                    if let Some(stored_seq) = stored_seq {
                        // Entries a user's rule hid aren't new to them.
                        for &user in &arrival.subscribers {
                            let hidden = applied.hidden.get(&user).copied().unwrap_or(0);
                            let count = inserted.len().saturating_sub(hidden);
                            if count > 0 {
                                self.events.send(
                                    user,
                                    Event::EntriesAdded {
                                        feed_id,
                                        count,
                                        stored_seq,
                                    },
                                );
                            }
                        }
                    }
                    for (user, event) in applied.notify {
                        if let Some(notice) = push_notice(&event) {
                            self.push.notify(user, notice);
                        }
                        self.events.send(user, event);
                    }
                    let recovered = match self
                        .record_success(feed_id, &parsed, &fetched, n == 0)
                        .await
                    {
                        Ok(()) => feed.error_count > 0,
                        // The feed stays due, so it is fetched again soon.
                        Err(e) => {
                            tracing::warn!(feed_id, error = %e, "recording the feed's fetch failed");
                            false
                        }
                    };
                    if renamed || recovered {
                        self.events
                            .send_many(&arrival.subscribers, &Event::FeedUpdated { feed_id });
                    }
                    self.warm_thumbnails(feed_id, &inserted).await;
                    return Ok(Outcome::Updated {
                        new_entries: inserted.len(),
                    });
                }
                Err(e) => last_failure = Some(Failure::Fetch(e)),
            }
        }
        let failure = last_failure.unwrap_or_else(|| Failure::Other("nothing to fetch".into()));
        self.fail(feed_id, feed.error_count, failure).await
    }

    /// The page and selectors of a page-to-feed feed; `Err` with the
    /// message to show when they are missing or no longer valid.
    async fn scrape_config(
        &self,
        feed_id: i64,
    ) -> Result<Result<(String, ScrapeConfig), String>, StoreError> {
        let Some((page, config)) = self.store.feed_scrape(feed_id).await? else {
            return Ok(Err("the page-to-feed settings are missing".into()));
        };
        let config: ScrapeConfig = match serde_json::from_value(config) {
            Ok(c) => c,
            Err(e) => {
                return Ok(Err(format!(
                    "the page-to-feed settings are unreadable: {e}"
                )));
            }
        };
        Ok(scrape::validate(&config)
            .map(|()| (page, config))
            .map_err(|e| e.0))
    }

    /// Stores a successful fetch: the feed's details, validators and next
    /// check.
    async fn record_success(
        &self,
        feed_id: i64,
        parsed: &ParsedFeed,
        fetched: &Fetched,
        primary: bool,
    ) -> Result<(), StoreError> {
        let next = self
            .next_check(feed_id, parsed.ttl, fetched.max_age)
            .await?;
        self.store
            .record_fetch_success(
                feed_id,
                &FetchSuccess {
                    title: clean_opt(parsed.title.as_ref()),
                    site_url: clean_opt(parsed.site_url.as_ref()),
                    description: clean_opt(parsed.description.as_ref()),
                    image: clean_opt(parsed.image.as_ref()),
                    language: clean_opt(parsed.language.as_ref()),
                    ttl_minutes: parsed.ttl.and_then(|t| i32::try_from(t).ok()),
                    // A fallback instance's validators don't apply to the
                    // primary URL next time.
                    etag: fetched.etag.clone().filter(|_| primary),
                    last_modified: fetched.last_modified.clone().filter(|_| primary),
                    next_check_at: next,
                },
            )
            .await
    }

    /// Who follows the feed and what their rules and settings want of new
    /// entries. Each user's compiled rules come from the cache; only
    /// subscribers with rules that act on arrival are kept.
    async fn arrival(&self, feed_id: i64) -> Result<Arrival, StoreError> {
        let mut arrival = Arrival {
            subscribers: self.store.feed_subscribers(feed_id).await?,
            full_text: self.store.feed_wants_full_text(feed_id).await?,
            ..Arrival::default()
        };
        let mut sets: Vec<(i64, Arc<UserRules>)> = Vec::new();
        for user in self.store.rule_users_for_feed(feed_id).await? {
            let rules = self.rules.get(&self.store, user).await?;
            if rules.acts_on_arrival() {
                sets.push((user, rules));
            }
        }
        if sets.is_empty() {
            return Ok(arrival);
        }
        let users: Vec<i64> = sets.iter().map(|(u, _)| *u).collect();
        // Subscribers who muted or hid this feed get no notifications from
        // it (neither live nor push: a notification would show a hidden
        // feed's entry whether or not hidden feeds are unlocked).
        arrival.quiet = self
            .store
            .muted_subscribers(feed_id, &users)
            .await?
            .into_iter()
            .collect();
        arrival
            .quiet
            .extend(self.store.hiding_subscribers(feed_id, &users).await?);
        let mut sources: HashMap<i64, SourceCtx> = self
            .store
            .rule_sources_for_feed(feed_id, &users)
            .await?
            .iter()
            .map(|s| (s.user_id, source_ctx(s)))
            .collect();
        arrival.rules = sets
            .into_iter()
            .filter_map(|(user, rules)| sources.remove(&user).map(|src| (user, rules, src)))
            .collect();
        Ok(arrival)
    }

    /// Runs the rules of the feed's subscribers on its new entries, in their
    /// batch: state actions are written in one statement per user, notify
    /// actions become events (sent once the batch is committed). The
    /// entries are loaded once.
    async fn apply_rules(
        &self,
        batch: &mut EntryBatch,
        feed_id: i64,
        arrival: &Arrival,
    ) -> Result<RulesApplied, StoreError> {
        let mut applied = RulesApplied::default();
        if batch.ids().is_empty() || arrival.rules.is_empty() {
            return Ok(applied);
        }
        let entries = batch.rule_entries().await?;
        let with_content = arrival.rules.iter().any(|(_, r, _)| r.needs_content());
        let ctxs: Vec<_> = entries
            .iter()
            .map(|e| new_entry_ctx(e, with_content))
            .collect();
        for (user, rules, src) in &arrival.rules {
            let user = *user;
            let actions = evaluate_new(rules, src, &entries, &ctxs);
            applied.full_text.extend(actions.full_text);
            let (effects, notify) = (actions.effects, actions.notify);
            batch.apply_rule_effects(user, &effects).await?;
            let hidden = effects.iter().filter(|f| f.hide).count();
            if hidden > 0 {
                applied.hidden.insert(user, hidden);
            }
            if arrival.quiet.contains(&user) {
                continue;
            }
            for n in notify.into_iter().take(MAX_NOTIFY_PER_REFRESH) {
                let e = &entries[n];
                applied.notify.push((
                    user,
                    Event::Notify {
                        entry_id: e.id,
                        feed_id,
                        title: rewritten_title(rules, src, &ctxs[n], e.title.clone()),
                        feed_title: src.title.clone(),
                    },
                ));
            }
        }
        Ok(applied)
    }

    /// Queues fetching the full text of new entries, in their batch: all of
    /// them when a subscriber asked for it on the feed or its folder, else
    /// those a rule asked for (`by_rules`).
    async fn queue_full_text(
        &self,
        batch: &mut EntryBatch,
        arrival: &Arrival,
        by_rules: &[i64],
    ) -> Result<(), StoreError> {
        // Inserted in feed order, newest first for most feeds.
        let queue: Vec<i64> = batch
            .ids()
            .iter()
            .copied()
            .filter(|id| arrival.full_text || by_rules.contains(id))
            .take(MAX_FULL_TEXT_PER_REFRESH)
            .collect();
        for id in queue {
            enqueue_full_text_job(batch, id).await?;
        }
        Ok(())
    }

    /// Starts making grid thumbnails of the newest new entries' first
    /// pictures when someone shows the feed in a view of pictures, so the
    /// grid has them at once. Only while the image cache is on; never holds
    /// up or fails the refresh (failures are logged).
    async fn warm_thumbnails(&self, feed_id: i64, ids: &[i64]) {
        let Some(images) = self.images.as_ref().filter(|i| i.warms()) else {
            return;
        };
        if ids.is_empty() {
            return;
        }
        match self.store.feed_in_picture_views(feed_id).await {
            Ok(true) => {}
            Ok(false) => return,
            Err(e) => {
                tracing::debug!(feed_id, error = %e, "checking the feed's views failed");
                return;
            }
        }
        // Inserted in feed order: newest first for most feeds.
        let newest = &ids[..ids.len().min(MAX_WARM_PER_REFRESH)];
        match self.store.rule_entries(newest).await {
            Ok(entries) => {
                images.warm(
                    entries
                        .iter()
                        .filter_map(|e| first_picture(&e.media))
                        .collect(),
                );
            }
            Err(e) => tracing::debug!(feed_id, error = %e, "loading new entries' pictures failed"),
        }
    }

    /// Fetches an entry's article from its website (through the SSRF guard
    /// and the per-host limit) and stores it. A page that can't be fetched
    /// or has no article is logged and left: the reader can still try.
    /// `Ok(false)`: the site's host is busy ([`Outcome::HostBusy`]); try
    /// again shortly.
    pub async fn full_text(&self, entry_id: i64) -> Result<bool, StoreError> {
        let Some((Some(url), false)) = self.store.entry_link(entry_id).await? else {
            return Ok(true);
        };
        let Some(_permit) = self.hosts.acquire(&url).await else {
            return Ok(false);
        };
        match fulltext::fetch_article(&self.fetcher, &url, MAX_PAGE_BYTES, PAGE_TIMEOUT).await {
            Ok(Some(article)) => self.store.set_full_content(entry_id, &article).await?,
            Ok(None) => tracing::debug!(entry_id, "no article found for full text"),
            Err(e) => tracing::debug!(entry_id, error = %e, "fetching full text failed"),
        }
        Ok(true)
    }

    async fn fail(
        &self,
        feed_id: i64,
        previous_errors: i32,
        failure: Failure,
    ) -> Result<Outcome, StoreError> {
        let errors = i64::from(previous_errors) + 1;
        let mut wait = schedule::next_interval(
            self.bounds(),
            &Inputs {
                error_count: errors,
                ..Default::default()
            },
            Utc::now(),
        );
        if let Some(asked) = failure.retry_after() {
            wait = wait.max(asked);
        }
        let error_count = self
            .store
            .record_fetch_error(
                feed_id,
                &lumen_store::FetchError {
                    message: failure.message(),
                    next_check_at: Utc::now() + wait,
                },
            )
            .await?;
        tracing::info!(feed_id, error_count, error = %failure.message(), "feed refresh failed");
        if previous_errors == 0 {
            self.notify_feed(feed_id).await?;
        }
        Ok(Outcome::Failed { error_count })
    }

    async fn next_check(
        &self,
        feed_id: i64,
        ttl_minutes: Option<i64>,
        max_age_secs: Option<i64>,
    ) -> Result<DateTime<Utc>, StoreError> {
        let recent = self.store.recent_entry_times(feed_id, 10).await?;
        let automatic = schedule::next_interval(
            self.bounds(),
            &Inputs {
                ttl_minutes,
                max_age_secs,
                recent: &recent,
                error_count: 0,
            },
            Utc::now(),
        );
        let asked = self.store.feed_refresh_override(feed_id).await?;
        let interval =
            schedule::with_override(self.bounds(), automatic, asked.shortest_secs, asked.all_set);
        Ok(Utc::now() + schedule::jitter(interval, feed_id))
    }

    async fn notify_feed(&self, feed_id: i64) -> Result<(), StoreError> {
        let subscribers = self.store.feed_subscribers(feed_id).await?;
        self.events
            .send_many(&subscribers, &Event::FeedUpdated { feed_id });
        Ok(())
    }
}

/// A hash of the URL and title, used to skip items whose guid changed.
/// Items without a link fall back to their guid (lu-i8c): a title alone
/// doesn't tell posts apart ("Status update", "Daily note"), and two
/// link-less posts with the same title are different posts. So a link-less
/// item whose feed rewrites its guid is stored again, as any item would be
/// without the hash. Items the parser gave no guid get one from their
/// title (feed-rs) or text (`parse.rs`), so those still match as before.
///
/// Entries stored with the older hash keep it until their text changes:
/// they are still found by guid, and a new link-less item never matches
/// an old title-only hash.
pub fn dedupe_hash(e: &ParsedEntry) -> String {
    let mut h = Sha256::new();
    if e.url.is_none() {
        h.update(b"guid\0");
        h.update(e.guid.as_bytes());
    } else {
        h.update(e.url.as_deref().unwrap_or("").trim().as_bytes());
        h.update([0u8]);
        h.update(e.title.as_deref().unwrap_or("").trim().as_bytes());
    }
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

/// Guids longer than this are stored as their hash (the unique index on
/// `(feed_id, guid)` can't hold very long values).
const MAX_GUID_BYTES: usize = 512;

/// Text without NUL characters, which PostgreSQL refuses in `TEXT` and
/// `JSONB`; feeds (especially JSON Feeds) can contain them.
fn clean(s: &str) -> String {
    s.replace('\0', "")
}

fn clean_opt(s: Option<&String>) -> Option<String> {
    s.map(|s| clean(s))
}

/// Removes NUL characters from every string inside a JSON value.
fn clean_json(mut v: serde_json::Value) -> serde_json::Value {
    fn walk(v: &mut serde_json::Value) {
        match v {
            serde_json::Value::String(s) if s.contains('\0') => *s = clean(s),
            serde_json::Value::Array(items) => items.iter_mut().for_each(walk),
            serde_json::Value::Object(map) => map.values_mut().for_each(walk),
            _ => {}
        }
    }
    walk(&mut v);
    v
}

/// The guid to store: as given, or a stable hash when it is too long.
fn stored_guid(guid: &str) -> String {
    let guid = clean(guid);
    if guid.len() <= MAX_GUID_BYTES {
        return guid;
    }
    let digest = Sha256::digest(guid.as_bytes());
    let hex: String = digest.iter().map(|b| format!("{b:02x}")).collect();
    format!("sha256:{hex}")
}

fn to_new_entry(e: &ParsedEntry) -> NewEntry {
    let json = |v: serde_json::Result<serde_json::Value>| clean_json(v.unwrap_or_default());
    NewEntry {
        guid: stored_guid(&e.guid),
        dedupe_hash: dedupe_hash(e),
        url: clean_opt(e.url.as_ref()),
        title: clean_opt(e.title.as_ref()),
        author: clean_opt(e.author.as_ref()),
        summary: clean_opt(e.description.as_ref()),
        content_html: clean_opt(e.content_html.as_ref()),
        published_at: e.published_at.and_then(DateTime::from_timestamp_millis),
        media: json(serde_json::to_value(&e.media)),
        attachments: json(serde_json::to_value(&e.attachments)),
        categories: e.categories.iter().map(|c| clean(c)).collect(),
        author_url: clean_opt(e.author_url.as_ref()),
        author_avatar: clean_opt(e.author_avatar.as_ref()),
        language: clean_opt(e.language.as_ref()),
        extra_links: json(serde_json::to_value(&e.extra_links)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(guid: &str, url: Option<&str>, title: Option<&str>) -> ParsedEntry {
        ParsedEntry {
            guid: guid.into(),
            url: url.map(Into::into),
            title: title.map(Into::into),
            ..Default::default()
        }
    }

    #[tokio::test]
    async fn a_host_admits_twice_its_fetches_then_turns_jobs_away() {
        let hosts = Arc::new(HostLimits::new(1));
        let url = "https://Example.com/feed";
        let first = hosts.acquire(url).await.expect("a free host");
        // The next job waits for the fetch to end...
        let waiter = tokio::spawn({
            let hosts = hosts.clone();
            async move { hosts.acquire(url).await.is_some() }
        });
        tokio::task::yield_now().await;
        tokio::time::sleep(Duration::from_millis(20)).await;
        // ...the one after is turned away at once (hosts compare by name).
        assert!(hosts.acquire("https://example.com/other").await.is_none());
        assert!(hosts.acquire("https://elsewhere.com/").await.is_some());
        drop(first);
        assert!(waiter.await.unwrap());
        assert!(hosts.acquire(url).await.is_some());
    }

    #[test]
    fn database_safe_entries() {
        let mut e = entry("g\0uid", Some("https://x/\0a"), Some("T\0itle"));
        e.categories = vec!["c\0at".into()];
        e.attachments = vec![lumen_core::Attachment {
            url: "https://x/a\0.mp3".into(),
            mime: None,
            size: None,
            title: Some("t\0".into()),
            duration_secs: None,
            rel: None,
        }];
        let n = to_new_entry(&e);
        assert_eq!(n.guid, "guid");
        assert_eq!(n.title.as_deref(), Some("Title"));
        assert_eq!(n.categories, ["cat"]);
        assert!(!n.attachments.to_string().contains("\\u0000"));
        let long = "x".repeat(5000);
        let g = stored_guid(&long);
        assert!(g.starts_with("sha256:") && g.len() < 80);
        assert_eq!(g, stored_guid(&long), "stable across refreshes");
    }

    #[test]
    fn dedupe_hash_rules() {
        assert_eq!(
            dedupe_hash(&entry("a", Some("https://x/1"), Some("T"))),
            dedupe_hash(&entry("b", Some("https://x/1"), Some("T")))
        );
        assert_ne!(
            dedupe_hash(&entry("a", None, None)),
            dedupe_hash(&entry("b", None, None))
        );
        assert_eq!(dedupe_hash(&entry("a", None, None)).len(), 64);
        // Link-less posts with the same title are different posts (lu-i8c).
        assert_ne!(
            dedupe_hash(&entry("a", None, Some("Status update"))),
            dedupe_hash(&entry("b", None, Some("Status update")))
        );
        assert_eq!(
            dedupe_hash(&entry("a", None, Some("Status update"))),
            dedupe_hash(&entry("a", None, Some("Renamed"))),
            "the same post keeps its hash"
        );
        // With a link, a new guid on the same link and title is still caught.
        assert_ne!(
            dedupe_hash(&entry("a", Some("https://x/1"), None)),
            dedupe_hash(&entry("a", None, None))
        );
    }
}
