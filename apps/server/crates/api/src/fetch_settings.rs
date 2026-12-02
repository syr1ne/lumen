//! The server's fetch settings, changed by an admin at runtime: refresh
//! interval bounds, the outbound user agent and timeout, RSSHub instances
//! (with fallbacks), retention and the image cache.
//!
//! The environment gives the defaults ([`ServerDefaults`]); what an admin
//! saves is stored per section in `server_settings` (key `fetch`) and wins.
//! Saving applies at once: [`LiveSettings`] is read by the refresher, the
//! retention job and the image proxy; the fetcher is rebuilt and the SSRF
//! guard's RSSHub allowance replaced. Other server processes pick changes up
//! within a minute ([`AppState::load_settings`]).
//!
//! RSSHub access keys are secrets: they are never sent back, only whether
//! one is set. On save, a missing key keeps the stored one, but only for the
//! same instance address (a key never moves to another host).

use std::sync::{Arc, PoisonError, RwLock};

use axum::{Json, extract::State};
use lumen_core::{FetchSettings, RsshubInstance, RsshubSettings, rsshub};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::{
    AppState,
    auth::Admin,
    error::{ApiError, ApiResult, ErrorBody},
};

const KEY: &str = "fetch";
/// Longest refresh interval accepted (a week, as for subscriptions).
pub const MAX_INTERVAL_SECS: i64 = 7 * 86_400;
/// Most RSSHub fallback instances.
pub const MAX_FALLBACKS: usize = 10;
/// Longest retention accepted (a hundred years).
pub const MAX_RETENTION_DAYS: u32 = 36_500;
const MAX_IMAGE_CACHE_MB: u32 = 1_000_000;

/// How often feeds are checked: the automatic schedule stays within these,
/// and new feeds start at the default.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct RefreshIntervals {
    pub min_secs: i64,
    pub default_secs: i64,
    pub max_secs: i64,
}

impl Default for RefreshIntervals {
    fn default() -> Self {
        Self {
            min_secs: 600,
            default_secs: 1800,
            max_secs: 86_400,
        }
    }
}

/// How outbound requests look.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct Outbound {
    /// The `User-Agent` header; none sends Lumen's own.
    pub user_agent: Option<String>,
    /// Whole-request timeout, in seconds (5 to 300).
    pub timeout_secs: u64,
}

impl Default for Outbound {
    fn default() -> Self {
        Self {
            user_agent: None,
            timeout_secs: 30,
        }
    }
}

/// Deleting old entries nobody needs (see `lumen_store::retention`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct Retention {
    /// Delete read entries older than this many days; 0 keeps everything.
    /// Starred and read-later entries, and anything else that refers to an
    /// entry, are always kept.
    pub days: u32,
}

/// The image proxy's disk cache.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct ImageCacheSize {
    /// Most space it may use, in MB; 0 turns it off.
    pub max_mb: u32,
}

/// A part of the settings that can be reset to the environment's values.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum FetchSection {
    Refresh,
    Outbound,
    Rsshub,
    Retention,
    ImageCache,
}

/// The environment's values (the defaults), plus what only the operator
/// sets.
#[derive(Debug, Clone, Default)]
pub struct ServerDefaults {
    pub refresh: RefreshIntervals,
    pub outbound: Outbound,
    /// `FETCH_PROXY`: an outbound proxy resolves names itself, so the SSRF
    /// guard can only check IP literals through it. It stays an operator
    /// setting and is shown read-only.
    pub proxy: Option<String>,
    pub retention: Retention,
    pub image_cache: ImageCacheSize,
    pub fetch_workers: usize,
    pub fetch_per_host: usize,
}

/// The settings in effect.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Effective {
    pub refresh: RefreshIntervals,
    pub outbound: Outbound,
    /// `None`: `rsshub://` feeds are off.
    pub rsshub: Option<RsshubSettings>,
    pub retention: Retention,
    pub image_cache: ImageCacheSize,
}

/// The settings in effect, shared by the API, the refresher and the
/// background jobs. Cheap to clone; clones share the value.
#[derive(Debug, Clone, Default)]
pub struct LiveSettings(Arc<RwLock<Arc<Effective>>>);

impl LiveSettings {
    pub fn new(effective: Effective) -> Self {
        Self(Arc::new(RwLock::new(Arc::new(effective))))
    }

    pub fn get(&self) -> Arc<Effective> {
        self.0
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    pub fn set(&self, effective: Effective) {
        *self.0.write().unwrap_or_else(PoisonError::into_inner) = Arc::new(effective);
    }
}

/// What the admin saved, per section; a missing section follows the
/// environment.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Stored {
    refresh: Option<RefreshIntervals>,
    outbound: Option<Outbound>,
    rsshub: Option<StoredRsshub>,
    retention: Option<Retention>,
    image_cache: Option<ImageCacheSize>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct StoredRsshub {
    /// `None`: RSSHub is off.
    url: Option<String>,
    key: Option<String>,
    fallbacks: Vec<RsshubInstance>,
}

impl StoredRsshub {
    fn settings(&self) -> Option<RsshubSettings> {
        self.url.as_ref().map(|url| RsshubSettings {
            url: url.clone(),
            key: self.key.clone(),
            fallbacks: self.fallbacks.clone(),
        })
    }
}

impl Stored {
    fn customized(&self) -> Vec<FetchSection> {
        [
            (self.refresh.is_some(), FetchSection::Refresh),
            (self.outbound.is_some(), FetchSection::Outbound),
            (self.rsshub.is_some(), FetchSection::Rsshub),
            (self.retention.is_some(), FetchSection::Retention),
            (self.image_cache.is_some(), FetchSection::ImageCache),
        ]
        .into_iter()
        .filter_map(|(set, section)| set.then_some(section))
        .collect()
    }

    fn reset(&mut self, section: FetchSection) {
        match section {
            FetchSection::Refresh => self.refresh = None,
            FetchSection::Outbound => self.outbound = None,
            FetchSection::Rsshub => self.rsshub = None,
            FetchSection::Retention => self.retention = None,
            FetchSection::ImageCache => self.image_cache = None,
        }
    }
}

fn effective(d: &ServerDefaults, rsshub: Option<&RsshubSettings>, s: &Stored) -> Effective {
    Effective {
        refresh: s.refresh.unwrap_or(d.refresh),
        outbound: s.outbound.clone().unwrap_or_else(|| d.outbound.clone()),
        rsshub: match &s.rsshub {
            Some(stored) => stored.settings(),
            None => rsshub.cloned(),
        },
        retention: s.retention.unwrap_or(d.retention),
        image_cache: s.image_cache.unwrap_or(d.image_cache),
    }
}

/// An RSSHub instance as shown: its address and whether it has a key.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct RsshubInstanceView {
    pub url: String,
    pub has_key: bool,
}

/// RSSHub as shown (keys are never sent back).
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct RsshubView {
    /// The primary instance; none means `rsshub://` feeds are off.
    pub url: Option<String>,
    pub has_key: bool,
    /// Tried in order when the primary instance fails.
    pub fallbacks: Vec<RsshubInstanceView>,
}

impl RsshubView {
    fn of(s: Option<&RsshubSettings>) -> Self {
        let has = |k: &Option<String>| k.as_deref().is_some_and(|k| !k.is_empty());
        Self {
            url: s.map(|s| s.url.clone()),
            has_key: s.is_some_and(|s| has(&s.key)),
            fallbacks: s
                .map(|s| {
                    s.fallbacks
                        .iter()
                        .map(|i| RsshubInstanceView {
                            url: i.url.clone(),
                            has_key: has(&i.key),
                        })
                        .collect()
                })
                .unwrap_or_default(),
        }
    }
}

/// The settings of one source (in effect, or the environment's).
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct FetchValues {
    pub refresh: RefreshIntervals,
    pub outbound: Outbound,
    pub rsshub: RsshubView,
    pub retention: Retention,
    pub image_cache: ImageCacheSize,
}

impl FetchValues {
    fn of(e: &Effective) -> Self {
        Self {
            refresh: e.refresh,
            outbound: e.outbound.clone(),
            rsshub: RsshubView::of(e.rsshub.as_ref()),
            retention: e.retention,
            image_cache: e.image_cache,
        }
    }
}

/// The fetch settings for Settings → Server.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct FetchSettingsView {
    /// In effect now.
    #[serde(flatten)]
    pub current: FetchValues,
    /// Sections saved here; the others follow the environment.
    pub customized: Vec<FetchSection>,
    /// The environment's values, which a reset goes back to.
    pub defaults: FetchValues,
    /// The outbound proxy from `FETCH_PROXY`, as `scheme://host:port`
    /// (credentials left out); only the operator can change it.
    pub proxy: Option<String>,
    /// Feeds fetched at once (`FETCH_WORKERS`; an operator setting).
    pub fetch_workers: usize,
    /// Feeds fetched at once from one website (`FETCH_PER_HOST`; an
    /// operator setting).
    pub fetch_per_host: usize,
    /// Space the image cache uses now, in bytes.
    pub image_cache_used_bytes: u64,
}

/// An RSSHub instance to save. A missing `key` keeps the stored one when
/// the address is unchanged; an empty one removes it.
#[derive(Debug, Clone, Deserialize, ToSchema)]
pub struct RsshubInstanceInput {
    pub url: String,
    pub key: Option<String>,
}

/// RSSHub to save.
#[derive(Debug, Clone, Deserialize, ToSchema)]
pub struct RsshubInput {
    /// The primary instance; empty or none turns `rsshub://` feeds off.
    pub url: Option<String>,
    /// As in [`RsshubInstanceInput::key`].
    pub key: Option<String>,
    #[serde(default)]
    pub fallbacks: Vec<RsshubInstanceInput>,
}

/// Changes to the fetch settings. A section that is present is saved (and
/// no longer follows the environment); sections named in `reset` go back to
/// the environment's values.
#[derive(Debug, Clone, Default, Deserialize, ToSchema)]
pub struct FetchSettingsUpdate {
    pub refresh: Option<RefreshIntervals>,
    pub outbound: Option<Outbound>,
    pub rsshub: Option<RsshubInput>,
    pub retention: Option<Retention>,
    pub image_cache: Option<ImageCacheSize>,
    #[serde(default)]
    pub reset: Vec<FetchSection>,
}

fn check_refresh(r: RefreshIntervals) -> ApiResult<RefreshIntervals> {
    if !(60 <= r.min_secs
        && r.min_secs <= r.default_secs
        && r.default_secs <= r.max_secs
        && r.max_secs <= MAX_INTERVAL_SECS)
    {
        return Err(ApiError::invalid(
            "refresh intervals need 1 minute ≤ shortest ≤ default ≤ longest ≤ 7 days",
        ));
    }
    Ok(r)
}

/// Printable text without control characters, at most `max` characters.
fn check_text(value: &str, max: usize, what: &str) -> ApiResult<String> {
    let v = value.trim();
    if v.chars().count() > max || v.chars().any(char::is_control) {
        return Err(ApiError::invalid(format!(
            "{what} must be at most {max} printable characters"
        )));
    }
    Ok(v.to_owned())
}

fn check_outbound(o: Outbound) -> ApiResult<Outbound> {
    if !(5..=300).contains(&o.timeout_secs) {
        return Err(ApiError::invalid(
            "the request timeout must be 5 to 300 seconds",
        ));
    }
    let user_agent = match o.user_agent.as_deref() {
        Some(ua) => {
            let ua = check_text(ua, 300, "the user agent")?;
            if !ua.is_empty() && axum::http::HeaderValue::from_str(&ua).is_err() {
                return Err(ApiError::invalid("that user agent can't be sent"));
            }
            Some(ua).filter(|ua| !ua.is_empty())
        }
        None => None,
    };
    Ok(Outbound {
        user_agent,
        timeout_secs: o.timeout_secs,
    })
}

fn instance_url(url: &str) -> ApiResult<String> {
    rsshub::validate_instance(url).map_err(ApiError::invalid)?;
    Ok(url.trim().trim_end_matches('/').to_owned())
}

/// The key to store: the new one, none when emptied, or the current one
/// when not given and the address is the same.
fn merge_key(
    input: Option<&str>,
    url: &str,
    current: Option<(&str, Option<&str>)>,
) -> ApiResult<Option<String>> {
    match input {
        Some(k) => {
            let k = check_text(k, 500, "an access key")?;
            Ok(Some(k).filter(|k| !k.is_empty()))
        }
        None => Ok(current
            .filter(|(u, _)| u.trim_end_matches('/') == url)
            .and_then(|(_, k)| k.map(str::to_owned))),
    }
}

fn check_rsshub(input: &RsshubInput, current: Option<&RsshubSettings>) -> ApiResult<StoredRsshub> {
    let url = input
        .url
        .as_deref()
        .map(str::trim)
        .filter(|u| !u.is_empty());
    let Some(url) = url else {
        if !input.fallbacks.is_empty() {
            return Err(ApiError::invalid(
                "fallback instances need a primary RSSHub instance",
            ));
        }
        return Ok(StoredRsshub::default());
    };
    let url = instance_url(url)?;
    let key = merge_key(
        input.key.as_deref(),
        &url,
        current.map(|c| (c.url.as_str(), c.key.as_deref())),
    )?;
    if input.fallbacks.len() > MAX_FALLBACKS {
        return Err(ApiError::invalid(format!(
            "at most {MAX_FALLBACKS} fallback instances"
        )));
    }
    let mut seen = vec![url.clone()];
    let mut fallbacks = Vec::new();
    for f in &input.fallbacks {
        let furl = instance_url(&f.url)?;
        if seen.contains(&furl) {
            return Err(ApiError::invalid(format!("{furl} is listed twice")));
        }
        seen.push(furl.clone());
        let old = current.and_then(|c| {
            c.fallbacks
                .iter()
                .find(|i| i.url.trim_end_matches('/') == furl)
                .map(|i| (i.url.as_str(), i.key.as_deref()))
        });
        let key = merge_key(f.key.as_deref(), &furl, old)?;
        fallbacks.push(RsshubInstance { url: furl, key });
    }
    Ok(StoredRsshub {
        url: Some(url),
        key,
        fallbacks,
    })
}

/// `scheme://host:port` of a proxy URL, without credentials or path.
fn redact_proxy(proxy: &str) -> String {
    match url::Url::parse(proxy) {
        Ok(u) => {
            let host = u.host_str().unwrap_or_default();
            match u.port() {
                Some(p) => format!("{}://{host}:{p}", u.scheme()),
                None => format!("{}://{host}", u.scheme()),
            }
        }
        Err(_) => "(set)".to_owned(),
    }
}

impl AppState {
    async fn stored_fetch(&self) -> ApiResult<Stored> {
        Ok(self.store.server_setting(KEY).await?.unwrap_or_default())
    }

    /// The environment's settings, as if nothing were saved.
    fn env_settings(&self) -> Effective {
        effective(
            &self.config.defaults,
            self.config.rsshub.as_ref(),
            &Stored::default(),
        )
    }

    /// Puts settings into effect: the live copy, the fetcher, the SSRF
    /// guard's RSSHub hosts and the image cache size.
    fn apply(&self, e: Effective) -> ApiResult<()> {
        self.fetcher
            .reconfigure(&FetchSettings {
                request_timeout_secs: e.outbound.timeout_secs,
                user_agent: e.outbound.user_agent.clone(),
                proxy: self.config.defaults.proxy.clone(),
            })
            .map_err(|err| {
                ApiError::invalid(format!("the HTTP client can't use these settings: {err}"))
            })?;
        match &e.rsshub {
            Some(r) => self.guard.set_rsshub_instances(r.instance_urls()),
            None => self.guard.set_rsshub_instances([]),
        }
        self.image_cache
            .set_max_bytes(u64::from(e.image_cache.max_mb) * 1024 * 1024);
        self.live.set(e);
        Ok(())
    }

    /// Loads the saved settings and puts them into effect when they changed.
    /// Called at startup and every minute, so several server processes stay
    /// in step.
    pub async fn load_settings(&self) -> ApiResult<()> {
        let stored = self.stored_fetch().await?;
        let e = effective(&self.config.defaults, self.config.rsshub.as_ref(), &stored);
        if *self.live.get() != e {
            self.apply(e)?;
        }
        Ok(())
    }

    async fn fetch_view(&self, stored: &Stored) -> FetchSettingsView {
        FetchSettingsView {
            current: FetchValues::of(&self.live.get()),
            customized: stored.customized(),
            defaults: FetchValues::of(&self.env_settings()),
            proxy: self.config.defaults.proxy.as_deref().map(redact_proxy),
            fetch_workers: self.config.defaults.fetch_workers,
            fetch_per_host: self.config.defaults.fetch_per_host,
            image_cache_used_bytes: self.image_cache.used_bytes().await,
        }
    }
}

/// The server's fetch settings: refresh, outbound requests, RSSHub,
/// retention and the image cache.
///
/// Values in effect, the environment's defaults, and which sections were
/// changed here. RSSHub access keys are never returned.
#[utoipa::path(get, path = "/api/v1/admin/settings/fetch", tag = "admin",
    responses((status = 200, body = FetchSettingsView), (status = 403, body = ErrorBody)))]
pub async fn get_fetch_settings(
    State(s): State<AppState>,
    _: Admin,
) -> ApiResult<Json<FetchSettingsView>> {
    let stored = s.stored_fetch().await?;
    Ok(Json(s.fetch_view(&stored).await))
}

/// Change the fetch settings; they apply at once.
///
/// Present sections are saved; sections in `reset` go back to the
/// environment's values. RSSHub addresses must be plain http(s) base URLs;
/// a missing access key keeps the stored one for the same address.
#[utoipa::path(put, path = "/api/v1/admin/settings/fetch", tag = "admin",
    request_body = FetchSettingsUpdate,
    responses((status = 200, body = FetchSettingsView), (status = 403, body = ErrorBody),
        (status = 422, body = ErrorBody)))]
pub async fn put_fetch_settings(
    State(s): State<AppState>,
    Admin(me): Admin,
    Json(update): Json<FetchSettingsUpdate>,
) -> ApiResult<Json<FetchSettingsView>> {
    let mut stored = s.stored_fetch().await?;
    let current = s.live.get();
    if let Some(r) = update.refresh {
        stored.refresh = Some(check_refresh(r)?);
    }
    if let Some(o) = update.outbound {
        stored.outbound = Some(check_outbound(o)?);
    }
    if let Some(r) = &update.rsshub {
        stored.rsshub = Some(check_rsshub(r, current.rsshub.as_ref())?);
    }
    if let Some(r) = update.retention {
        if r.days > MAX_RETENTION_DAYS {
            return Err(ApiError::invalid("retention is at most 36500 days"));
        }
        stored.retention = Some(r);
    }
    if let Some(c) = update.image_cache {
        if c.max_mb > MAX_IMAGE_CACHE_MB {
            return Err(ApiError::invalid("the image cache is at most 1000000 MB"));
        }
        stored.image_cache = Some(c);
    }
    for section in &update.reset {
        stored.reset(*section);
    }
    let e = effective(&s.config.defaults, s.config.rsshub.as_ref(), &stored);
    // Apply first: settings the HTTP client refuses are never saved.
    s.apply(e)?;
    s.store.set_server_setting(KEY, &stored).await?;
    tracing::info!(admin = me.id, sections = ?stored.customized(), "fetch settings changed");
    Ok(Json(s.fetch_view(&stored).await))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rss(url: &str, key: Option<&str>, fallbacks: &[(&str, Option<&str>)]) -> RsshubSettings {
        RsshubSettings {
            url: url.into(),
            key: key.map(Into::into),
            fallbacks: fallbacks
                .iter()
                .map(|(u, k)| RsshubInstance {
                    url: (*u).into(),
                    key: k.map(Into::into),
                })
                .collect(),
        }
    }

    fn input(
        url: Option<&str>,
        key: Option<&str>,
        fallbacks: &[(&str, Option<&str>)],
    ) -> RsshubInput {
        RsshubInput {
            url: url.map(Into::into),
            key: key.map(Into::into),
            fallbacks: fallbacks
                .iter()
                .map(|(u, k)| RsshubInstanceInput {
                    url: (*u).into(),
                    key: k.map(Into::into),
                })
                .collect(),
        }
    }

    #[test]
    fn refresh_bounds_are_ordered() {
        let r = |min, default, max| RefreshIntervals {
            min_secs: min,
            default_secs: default,
            max_secs: max,
        };
        assert!(check_refresh(r(60, 60, 60)).is_ok());
        assert!(check_refresh(r(600, 1800, MAX_INTERVAL_SECS)).is_ok());
        assert!(check_refresh(r(59, 600, 900)).is_err());
        assert!(check_refresh(r(900, 600, 1200)).is_err());
        assert!(check_refresh(r(600, 1800, 1200)).is_err());
        assert!(check_refresh(r(600, 1800, MAX_INTERVAL_SECS + 1)).is_err());
    }

    #[test]
    fn outbound_is_checked() {
        let o = |ua: Option<&str>, t| Outbound {
            user_agent: ua.map(Into::into),
            timeout_secs: t,
        };
        assert_eq!(
            check_outbound(o(Some("  Reader/1 "), 30))
                .unwrap()
                .user_agent
                .as_deref(),
            Some("Reader/1")
        );
        assert_eq!(check_outbound(o(Some("  "), 30)).unwrap().user_agent, None);
        assert!(check_outbound(o(None, 4)).is_err());
        assert!(check_outbound(o(None, 301)).is_err());
        assert!(check_outbound(o(Some("bad\nagent"), 30)).is_err());
        assert!(check_outbound(o(Some("ünïcode"), 30)).is_ok());
        assert!(check_outbound(o(Some(&"x".repeat(301)), 30)).is_err());
    }

    #[test]
    fn rsshub_keys_stay_with_their_address() {
        let current = rss(
            "https://one.test",
            Some("k1"),
            &[("https://two.test", Some("k2"))],
        );
        // Unchanged addresses keep their keys.
        let s = check_rsshub(
            &input(
                Some("https://one.test/"),
                None,
                &[("https://two.test", None)],
            ),
            Some(&current),
        )
        .unwrap();
        assert_eq!(s.url.as_deref(), Some("https://one.test"));
        assert_eq!(s.key.as_deref(), Some("k1"));
        assert_eq!(s.fallbacks[0].key.as_deref(), Some("k2"));
        // A new address never inherits a key.
        let s = check_rsshub(
            &input(
                Some("https://three.test"),
                None,
                &[("https://one.test", None)],
            ),
            Some(&current),
        )
        .unwrap();
        assert_eq!(s.key, None);
        assert_eq!(s.fallbacks[0].key, None, "one.test's key was the primary's");
        // An empty key removes it; a given key replaces it.
        let s = check_rsshub(
            &input(
                Some("https://one.test"),
                Some(""),
                &[("https://two.test", Some("new"))],
            ),
            Some(&current),
        )
        .unwrap();
        assert_eq!(s.key, None);
        assert_eq!(s.fallbacks[0].key.as_deref(), Some("new"));
        // Off.
        assert_eq!(
            check_rsshub(&input(Some(" "), None, &[]), Some(&current))
                .unwrap()
                .settings(),
            None
        );
    }

    #[test]
    fn rsshub_input_is_validated() {
        for bad in [
            input(Some("ftp://x.test"), None, &[]),
            input(Some("https://u:p@x.test"), None, &[]),
            input(Some("https://x.test/?key=1"), None, &[]),
            input(None, None, &[("https://x.test", None)]),
            input(Some("https://x.test"), None, &[("https://x.test/", None)]),
            input(Some("https://x.test"), None, &[("not a url", None)]),
            input(Some("https://x.test"), Some("bad\u{0}key"), &[]),
        ] {
            assert!(check_rsshub(&bad, None).is_err(), "{bad:?}");
        }
        let many: Vec<(String, Option<&str>)> = (0..=MAX_FALLBACKS)
            .map(|i| (format!("https://f{i}.test"), None))
            .collect();
        let many: Vec<(&str, Option<&str>)> = many.iter().map(|(u, k)| (u.as_str(), *k)).collect();
        assert!(check_rsshub(&input(Some("https://x.test"), None, &many), None).is_err());
    }

    #[test]
    fn sections_follow_the_environment_until_saved() {
        let d = ServerDefaults {
            refresh: RefreshIntervals {
                min_secs: 300,
                default_secs: 900,
                max_secs: 3600,
            },
            retention: Retention { days: 90 },
            ..Default::default()
        };
        let env_hub = rss("https://env.test", Some("envkey"), &[]);
        let mut stored = Stored::default();
        let e = effective(&d, Some(&env_hub), &stored);
        assert_eq!(e.refresh.min_secs, 300);
        assert_eq!(e.rsshub.as_ref().unwrap().url, "https://env.test");
        assert!(stored.customized().is_empty());

        stored.retention = Some(Retention { days: 0 });
        stored.rsshub = Some(StoredRsshub::default());
        let e = effective(&d, Some(&env_hub), &stored);
        assert_eq!(e.retention.days, 0);
        assert_eq!(e.rsshub, None, "saved as off");
        assert_eq!(e.refresh.min_secs, 300);
        assert_eq!(
            stored.customized(),
            [FetchSection::Rsshub, FetchSection::Retention]
        );
        stored.reset(FetchSection::Rsshub);
        assert!(effective(&d, Some(&env_hub), &stored).rsshub.is_some());
    }

    #[test]
    fn proxies_are_shown_without_credentials() {
        assert_eq!(
            redact_proxy("http://user:secret@proxy.lan:3128/path"),
            "http://proxy.lan:3128"
        );
        assert_eq!(redact_proxy("socks5://p.lan"), "socks5://p.lan");
        assert_eq!(redact_proxy("::"), "(set)");
    }
}
