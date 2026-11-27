//! Refreshing one feed: fetch (conditional GET, through the SSRF guard),
//! parse and sanitise (lumen-core), store new entries, run subscribers'
//! rules on them, schedule the next check, and tell subscribers.

use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
    time::Duration,
};

use chrono::{DateTime, Utc};
use lumen_api::{
    events::{Event, Events},
    rules::{RuleCache, UserRules, evaluate_new, new_entry_ctx, source_ctx},
};
use lumen_core::{
    FetchError, FetchOutcome, Fetcher, ParsedEntry, RsshubSettings, Validators, parse_feed, rsshub,
};
use lumen_store::{FetchSuccess, NewEntry, Store, StoreError};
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
}

/// Limits concurrent fetches per host, so one site with many feeds isn't
/// hammered.
#[derive(Debug)]
pub struct HostLimits {
    per_host: usize,
    hosts: Mutex<HashMap<String, Arc<Semaphore>>>,
}

impl HostLimits {
    pub fn new(per_host: usize) -> Self {
        Self {
            per_host,
            hosts: Mutex::new(HashMap::new()),
        }
    }

    pub async fn acquire(&self, url: &str) -> OwnedSemaphorePermit {
        let host = url::Url::parse(url)
            .ok()
            .and_then(|u| u.host_str().map(str::to_ascii_lowercase))
            .unwrap_or_default();
        let semaphore = {
            let mut hosts = self.hosts.lock().expect("not poisoned");
            // Forget idle hosts now and then so the map stays small.
            if hosts.len() > 10_000 {
                hosts.retain(|_, s| Arc::strong_count(s) > 1);
            }
            hosts
                .entry(host)
                .or_insert_with(|| Arc::new(Semaphore::new(self.per_host)))
                .clone()
        };
        semaphore.acquire_owned().await.expect("never closed")
    }
}

/// Everything a refresh needs. Cheap to share behind an `Arc`.
pub struct Refresher {
    pub store: Store,
    pub fetcher: Fetcher,
    pub rsshub: Option<RsshubSettings>,
    pub bounds: Bounds,
    pub events: Events,
    pub hosts: HostLimits,
    /// Compiled rules per user, shared with the API (which invalidates it).
    pub rules: RuleCache,
}

/// Most notify events one refresh sends one user (a feed's first fetch can
/// bring dozens of entries).
pub const MAX_NOTIFY_PER_REFRESH: usize = 10;

/// What subscribers' rules did to a batch of new entries.
#[derive(Debug, Default)]
struct RulesApplied {
    /// Entries hidden, per user.
    hidden: HashMap<i64, usize>,
    /// Notify events to send, per user, in entry order.
    notify: Vec<(i64, Event)>,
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
    pub async fn refresh(&self, feed_id: i64) -> Result<Outcome, StoreError> {
        let feed = match self.store.feed(feed_id).await {
            Ok(feed) => feed,
            Err(StoreError::NotFound) => return Ok(Outcome::Gone),
            Err(e) => return Err(e),
        };
        let urls = match rsshub::parse_shorthand(&feed.url) {
            Some(route) => match &self.rsshub {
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
        let validators = Validators {
            etag: feed.etag.clone(),
            last_modified: feed.last_modified.clone(),
        };
        let _permit = self.hosts.acquire(&urls[0]).await;

        let mut last_failure = None;
        for (n, url) in urls.iter().enumerate() {
            // Validators belong to the primary URL only.
            let v = if n == 0 {
                validators.clone()
            } else {
                Validators::default()
            };
            match self.fetcher.fetch(url, &v).await {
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
                    let parsed =
                        tokio::task::spawn_blocking(move || parse_feed(&body, &base)).await;
                    let parsed = match parsed {
                        Ok(Ok(p)) => p,
                        Ok(Err(e)) => {
                            last_failure = Some(Failure::Other(format!("not a feed: {e}")));
                            continue;
                        }
                        Err(e) => {
                            last_failure = Some(Failure::Other(format!("parser crashed: {e}")));
                            continue;
                        }
                    };
                    let entries: Vec<NewEntry> = parsed.entries.iter().map(to_new_entry).collect();
                    let inserted = self.store.insert_entries(feed_id, &entries).await?;
                    let next = self
                        .next_check(feed_id, parsed.ttl, fetched.max_age)
                        .await?;
                    let primary = n == 0;
                    self.store
                        .record_fetch_success(
                            feed_id,
                            &FetchSuccess {
                                title: parsed.title.clone(),
                                site_url: parsed.site_url.clone(),
                                description: parsed.description.clone(),
                                image: parsed.image.clone(),
                                language: parsed.language.clone(),
                                ttl_minutes: parsed.ttl.and_then(|t| i32::try_from(t).ok()),
                                // A fallback instance's validators don't apply
                                // to the primary URL next time.
                                etag: fetched.etag.clone().filter(|_| primary),
                                last_modified: fetched.last_modified.clone().filter(|_| primary),
                                next_check_at: next,
                            },
                        )
                        .await?;
                    let applied = self.apply_rules(feed_id, &inserted).await;
                    let subscribers = self.store.feed_subscribers(feed_id).await?;
                    if !inserted.is_empty() {
                        // Entries a user's rule hid aren't new to them.
                        for &user in &subscribers {
                            let hidden = applied.hidden.get(&user).copied().unwrap_or(0);
                            let count = inserted.len().saturating_sub(hidden);
                            if count > 0 {
                                self.events
                                    .send(user, Event::EntriesAdded { feed_id, count });
                            }
                        }
                    }
                    for (user, event) in applied.notify {
                        self.events.send(user, event);
                    }
                    if feed.error_count > 0 || feed.title != parsed.title {
                        self.events
                            .send_many(&subscribers, &Event::FeedUpdated { feed_id });
                    }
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

    /// Runs the rules of the feed's subscribers on its new entries: state
    /// actions are written in one statement per user, notify actions become
    /// events. The entries are loaded once; each user's compiled rules come
    /// from the cache; only subscribers with enabled rules are looked at.
    ///
    /// Failures are logged, not returned: the entries are already stored,
    /// and retrying the refresh wouldn't see them as new again.
    async fn apply_rules(&self, feed_id: i64, ids: &[i64]) -> RulesApplied {
        match self.try_apply_rules(feed_id, ids).await {
            Ok(applied) => applied,
            Err(e) => {
                tracing::warn!(feed_id, error = %e, "applying rules to new entries failed");
                RulesApplied::default()
            }
        }
    }

    async fn try_apply_rules(&self, feed_id: i64, ids: &[i64]) -> Result<RulesApplied, StoreError> {
        let mut applied = RulesApplied::default();
        if ids.is_empty() {
            return Ok(applied);
        }
        let mut sets: Vec<(i64, Arc<UserRules>)> = Vec::new();
        for user in self.store.rule_users_for_feed(feed_id).await? {
            let rules = self.rules.get(&self.store, user).await?;
            if rules.acts_on_arrival() {
                sets.push((user, rules));
            }
        }
        if sets.is_empty() {
            return Ok(applied);
        }
        let users: Vec<i64> = sets.iter().map(|(u, _)| *u).collect();
        let sources: HashMap<i64, _> = self
            .store
            .rule_sources_for_feed(feed_id, &users)
            .await?
            .iter()
            .map(|s| (s.user_id, source_ctx(s)))
            .collect();
        let entries = self.store.rule_entries(ids).await?;
        let with_content = sets.iter().any(|(_, r)| r.needs_content());
        let ctxs: Vec<_> = entries
            .iter()
            .map(|e| new_entry_ctx(e, with_content))
            .collect();
        for (user, rules) in sets {
            let Some(src) = sources.get(&user) else {
                continue;
            };
            let (effects, notify) = evaluate_new(&rules, src, &entries, &ctxs);
            if let Err(e) = self.store.apply_rule_effects(user, &effects).await {
                tracing::warn!(feed_id, user, error = %e, "storing rule actions failed");
                continue;
            }
            let hidden = effects.iter().filter(|f| f.hide).count();
            if hidden > 0 {
                applied.hidden.insert(user, hidden);
            }
            for n in notify.into_iter().take(MAX_NOTIFY_PER_REFRESH) {
                let e = &entries[n];
                applied.notify.push((
                    user,
                    Event::Notify {
                        entry_id: e.id,
                        feed_id,
                        title: e.title.clone(),
                        feed_title: src.title.clone(),
                    },
                ));
            }
        }
        Ok(applied)
    }

    async fn fail(
        &self,
        feed_id: i64,
        previous_errors: i32,
        failure: Failure,
    ) -> Result<Outcome, StoreError> {
        let errors = i64::from(previous_errors) + 1;
        let mut wait = schedule::next_interval(
            self.bounds,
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
        let interval = schedule::next_interval(
            self.bounds,
            &Inputs {
                ttl_minutes,
                max_age_secs,
                recent: &recent,
                error_count: 0,
            },
            Utc::now(),
        );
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
/// Items with neither fall back to their guid, so untitled link-less items
/// don't all collapse into one.
pub fn dedupe_hash(e: &ParsedEntry) -> String {
    let mut h = Sha256::new();
    if e.url.is_none() && e.title.is_none() {
        h.update(b"guid\0");
        h.update(e.guid.as_bytes());
    } else {
        h.update(e.url.as_deref().unwrap_or("").trim().as_bytes());
        h.update([0u8]);
        h.update(e.title.as_deref().unwrap_or("").trim().as_bytes());
    }
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

fn to_new_entry(e: &ParsedEntry) -> NewEntry {
    NewEntry {
        guid: e.guid.clone(),
        dedupe_hash: dedupe_hash(e),
        url: e.url.clone(),
        title: e.title.clone(),
        author: e.author.clone(),
        summary: e.description.clone(),
        content_html: e.content_html.clone(),
        published_at: e.published_at.and_then(DateTime::from_timestamp_millis),
        media: serde_json::to_value(&e.media).unwrap_or_default(),
        attachments: serde_json::to_value(&e.attachments).unwrap_or_default(),
        categories: e.categories.clone(),
        author_url: e.author_url.clone(),
        author_avatar: e.author_avatar.clone(),
        language: e.language.clone(),
        extra_links: serde_json::to_value(&e.extra_links).unwrap_or_default(),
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
    }
}
