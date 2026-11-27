//! Discovery tools: a feed's preview before following it, the RSSHub route
//! catalogue (cached in memory per instance), and page to feed (scraping a
//! web page with CSS selectors, ADR 0016).
//!
//! Everything here fetches through the SSRF guard, is rate limited per
//! person ([`crate::limits::RateLimits::take_fetch`]) and stores nothing,
//! except following a page, which stores its shared feed row.

use std::{
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use axum::{
    Json,
    extract::{Query, State},
    http::StatusCode,
};
use chrono::{DateTime, Utc};
use lumen_core::{
    FetchOutcome, ParsedEntry, RsshubSettings, Validators, fetch_feed,
    parse::updates_per_week,
    rsshub::{self, RouteSearch, RsshubRoute},
    scrape::{self, ScrapeConfig},
    suggest_view,
};
use lumen_store::{NewSubscription, Subscription};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use utoipa::{IntoParams, ToSchema};

use crate::{
    AppState,
    auth::CurrentUser,
    error::{ApiError, ApiResult, ErrorBody},
    feeds::{feed_address, rsshub_settings, source_error},
    hidden::ensure_folder_visible,
    library::{check_feed_cap, check_view, follow_feed, normalize_feed_url},
};

/// Recent entries shown in a preview.
const PREVIEW_ENTRIES: usize = 8;
/// Items shown in a page-to-feed preview.
const SCRAPE_PREVIEW_ITEMS: usize = 30;
/// How long a downloaded route catalogue is used.
const CATALOGUE_TTL: Duration = Duration::from_secs(6 * 60 * 60);
/// How long a failed download is remembered (so a broken instance isn't
/// asked again on every keystroke).
const CATALOGUE_RETRY: Duration = Duration::from_secs(60);
/// The prefix of page-to-feed feed addresses.
pub const SCRAPE_SCHEME: &str = "scrape://";

#[derive(Debug, Deserialize, ToSchema)]
pub struct PreviewRequest {
    /// A feed address: a `url` from `POST /api/v1/discover`, an
    /// `rsshub://` route or a feed URL.
    pub url: String,
}

/// An entry in a preview.
#[derive(Debug, Serialize, ToSchema)]
pub struct PreviewEntry {
    pub title: Option<String>,
    pub url: Option<String>,
    pub published_at: Option<DateTime<Utc>>,
}

impl PreviewEntry {
    fn from_parsed(e: &ParsedEntry) -> Self {
        Self {
            title: e.title.clone(),
            url: e.url.clone(),
            published_at: e.published_at.and_then(DateTime::from_timestamp_millis),
        }
    }
}

/// What a feed looks like before you follow it. Nothing is stored.
#[derive(Debug, Serialize, ToSchema)]
pub struct FeedPreview {
    /// The address to follow: pass it as `url` to `POST /api/v1/subscriptions`.
    pub url: String,
    pub title: Option<String>,
    pub site_url: Option<String>,
    pub description: Option<String>,
    pub image: Option<String>,
    /// Entries in the feed document now.
    pub entry_count: usize,
    /// Average posts per week, from the entries' dates.
    pub updates_per_week: Option<f64>,
    /// The view that suits the feed (0 to 5, as `view_type`).
    pub suggested_view: i16,
    /// The newest entries, in feed order.
    pub recent: Vec<PreviewEntry>,
    /// Set when you already follow this feed: its id (open `/feed/{id}`).
    pub subscribed_feed_id: Option<i64>,
}

/// Preview a feed before following it.
///
/// Fetches the feed now (through the SSRF guard; RSSHub routes try the
/// fallback instances) and stores nothing. At most 30 previews and downloads
/// a minute per account.
#[utoipa::path(post, path = "/api/v1/discover/preview", tag = "library",
    request_body = PreviewRequest,
    responses((status = 200, body = FeedPreview), (status = 422, body = ErrorBody),
        (status = 429, body = ErrorBody)))]
pub async fn preview(
    State(s): State<AppState>,
    me: CurrentUser,
    Json(body): Json<PreviewRequest>,
) -> ApiResult<Json<FeedPreview>> {
    let input = body.url.trim();
    if input.is_empty() || input.len() > 2048 {
        return Err(ApiError::invalid("enter a feed address"));
    }
    let url = feed_address(&s, input)?;
    s.limits.take_fetch(me.id)?;
    let fetched = fetch_feed(&s.fetcher, &url, &s.rsshub())
        .await
        .map_err(source_error)?;
    let parsed = fetched.parsed;
    // A hidden feed counts as followed only while hidden feeds are unlocked.
    let subscribed_feed_id = match s.store.feed_by_url(&url).await? {
        Some(feed) => match s.store.subscription_for_feed(me.id, feed.id).await? {
            Some(sub)
                if me.hidden_unlocked
                    || !s
                        .store
                        .hidden_subscription_ids(me.id)
                        .await?
                        .contains(&sub.id) =>
            {
                Some(feed.id)
            }
            _ => None,
        },
        None => None,
    };
    Ok(Json(FeedPreview {
        updates_per_week: updates_per_week(&parsed),
        suggested_view: i16::try_from(suggest_view(&parsed).as_i64()).unwrap_or(0),
        entry_count: parsed.entries.len(),
        recent: parsed
            .entries
            .iter()
            .take(PREVIEW_ENTRIES)
            .map(PreviewEntry::from_parsed)
            .collect(),
        title: parsed.title,
        site_url: parsed.site_url,
        description: parsed.description,
        image: parsed.image,
        url,
        subscribed_feed_id,
    }))
}

/// The route catalogue of the RSSHub instance, downloaded on first use and
/// kept for six hours. One download runs at a time; a failure is
/// remembered for a minute.
#[derive(Default)]
pub struct RouteCatalogue {
    cached: Mutex<Option<CachedCatalogue>>,
    loading: tokio::sync::Mutex<()>,
}

struct CachedCatalogue {
    instance: String,
    at: Instant,
    routes: Result<Arc<Vec<RsshubRoute>>, String>,
}

impl RouteCatalogue {
    fn fresh(&self, instance: &str) -> Option<Result<Arc<Vec<RsshubRoute>>, String>> {
        let cached = self.cached.lock().expect("not poisoned");
        let c = cached.as_ref().filter(|c| c.instance == instance)?;
        let ttl = if c.routes.is_ok() {
            CATALOGUE_TTL
        } else {
            CATALOGUE_RETRY
        };
        (c.at.elapsed() < ttl).then(|| c.routes.clone())
    }

    /// The catalogue of `settings`' primary instance, from the cache when
    /// it is fresh.
    pub async fn get(
        &self,
        fetcher: &lumen_core::Fetcher,
        settings: &RsshubSettings,
    ) -> Result<Arc<Vec<RsshubRoute>>, String> {
        if let Some(hit) = self.fresh(&settings.url) {
            return hit;
        }
        let _one_at_a_time = self.loading.lock().await;
        if let Some(hit) = self.fresh(&settings.url) {
            return hit;
        }
        let routes = rsshub::fetch_catalogue(fetcher, settings)
            .await
            .map(Arc::new)
            .map_err(|e| e.to_string());
        *self.cached.lock().expect("not poisoned") = Some(CachedCatalogue {
            instance: settings.url.clone(),
            at: Instant::now(),
            routes: routes.clone(),
        });
        routes
    }
}

#[derive(Debug, Default, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct RouteQuery {
    /// Words that must all appear in the site, route name, path or address.
    #[serde(default)]
    pub q: String,
    /// Only routes in this category.
    pub category: Option<String>,
    /// Only routes in this language (`en` also matches `en-US`); `all` or
    /// absent: every language.
    pub lang: Option<String>,
    /// Routes returned (1 to 200, default 50).
    pub limit: Option<usize>,
}

/// Search the RSSHub route catalogue.
///
/// The catalogue comes from the server's RSSHub instance (`/api/namespace`)
/// and is cached for six hours. Fill a route's parameters into its `path`
/// and follow it as `rsshub://…`.
#[utoipa::path(get, path = "/api/v1/rsshub/routes", tag = "library", params(RouteQuery),
    responses((status = 200, body = RouteSearch),
        (status = 422, body = ErrorBody, description = "The server has no RSSHub instance"),
        (status = 502, body = ErrorBody, description = "The instance's route list couldn't be read")))]
pub async fn rsshub_routes(
    State(s): State<AppState>,
    _: CurrentUser,
    Query(q): Query<RouteQuery>,
) -> ApiResult<Json<RouteSearch>> {
    let settings = rsshub_settings(&s)?;
    if q.q.len() > 200 {
        return Err(ApiError::invalid("that search is too long"));
    }
    let all = s
        .rsshub_catalogue
        .get(&s.fetcher, &settings)
        .await
        .map_err(|e| ApiError::new(StatusCode::BAD_GATEWAY, "catalogue_failed", e))?;
    Ok(Json(rsshub::search(
        &all,
        &q.q,
        q.category.as_deref(),
        q.lang.as_deref(),
        q.limit.unwrap_or(50).clamp(1, 200),
    )))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct ScrapeRequest {
    /// The page (`http(s)://`).
    pub url: String,
    pub config: ScrapeConfig,
}

/// What a page-to-feed configuration finds on the page now.
#[derive(Debug, Serialize, ToSchema)]
pub struct ScrapePreview {
    /// The page's `<title>`.
    pub title: Option<String>,
    /// Items found (at most 100 are read from a page).
    pub total: usize,
    /// The first 30 items.
    pub items: Vec<PreviewEntry>,
}

/// Checks a page address: `http(s)` only, no credentials.
fn page_address(raw: &str) -> ApiResult<String> {
    let url = normalize_feed_url(raw)?;
    if !(url.starts_with("http://") || url.starts_with("https://")) {
        return Err(ApiError::invalid(
            "enter a web page address (http or https)",
        ));
    }
    Ok(url)
}

fn check_config(config: &ScrapeConfig) -> ApiResult<ScrapeConfig> {
    let config = config.trimmed();
    scrape::validate(&config).map_err(|e| ApiError::invalid(e.0))?;
    Ok(config)
}

/// Preview page to feed: fetch the page and show what the selectors find.
///
/// Nothing is stored. At most 30 previews and downloads a minute per account.
#[utoipa::path(post, path = "/api/v1/scrape/preview", tag = "library",
    request_body = ScrapeRequest,
    responses((status = 200, body = ScrapePreview), (status = 422, body = ErrorBody),
        (status = 429, body = ErrorBody)))]
pub async fn scrape_preview(
    State(s): State<AppState>,
    me: CurrentUser,
    Json(body): Json<ScrapeRequest>,
) -> ApiResult<Json<ScrapePreview>> {
    let page = page_address(&body.url)?;
    let config = check_config(&body.config)?;
    s.limits.take_fetch(me.id)?;
    let fetched = match s
        .fetcher
        .fetch_page(&page, &Validators::default(), scrape::MAX_PAGE_BYTES)
        .await
    {
        Ok(FetchOutcome::Fetched(f)) => f,
        Ok(FetchOutcome::NotModified { .. }) => {
            return Err(ApiError::invalid(
                "the page answered 304 to a plain request",
            ));
        }
        Err(e) => {
            return Err(ApiError::new(
                StatusCode::UNPROCESSABLE_ENTITY,
                "fetch_failed",
                format!("couldn't fetch it: {e}"),
            ));
        }
    };
    let parsed = tokio::task::spawn_blocking(move || {
        scrape::scrape(
            &fetched.body,
            fetched.content_type.as_deref(),
            &fetched.final_url,
            &config,
        )
    })
    .await
    .map_err(ApiError::internal)?
    .map_err(|e| ApiError::new(StatusCode::UNPROCESSABLE_ENTITY, "no_items", e.0))?;
    Ok(Json(ScrapePreview {
        title: parsed.title,
        total: parsed.entries.len(),
        items: parsed
            .entries
            .iter()
            .take(SCRAPE_PREVIEW_ITEMS)
            .map(PreviewEntry::from_parsed)
            .collect(),
    }))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct ScrapeSubscribeBody {
    /// The page (`http(s)://`).
    pub url: String,
    pub config: ScrapeConfig,
    pub folder_id: Option<i64>,
    /// Your name for the feed; absent: the page's title.
    pub title: Option<String>,
    /// The category, 0 to 5; absent: the folder's, else articles.
    pub view_type: Option<i16>,
    /// Hide the feed (shown again only while hidden feeds are unlocked).
    #[serde(default)]
    pub hidden: bool,
}

/// The feed address for a page and configuration: the same page scraped
/// the same way is one shared feed.
pub fn scrape_feed_url(page: &str, config: &ScrapeConfig) -> String {
    let mut h = Sha256::new();
    h.update(page.as_bytes());
    h.update([0u8]);
    h.update(serde_json::to_vec(config).unwrap_or_default());
    let hex: String = h.finalize()[..20]
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    format!("{SCRAPE_SCHEME}{hex}")
}

/// Follow a web page as a feed (page to feed).
///
/// The server fetches the page on the feed's schedule and turns each item
/// the selectors find into an entry. Preview with `POST /api/v1/scrape/preview`
/// first. The selectors belong to the feed: to change them, follow the page
/// again with the new ones.
#[utoipa::path(post, path = "/api/v1/scrape/subscribe", tag = "library",
    request_body = ScrapeSubscribeBody,
    responses(
        (status = 201, body = Subscription),
        (status = 403, body = ErrorBody, description = "The account reached the server's feed limit"),
        (status = 409, body = ErrorBody, description = "Already subscribed"),
        (status = 422, body = ErrorBody)))]
pub async fn scrape_subscribe(
    State(s): State<AppState>,
    me: CurrentUser,
    Json(body): Json<ScrapeSubscribeBody>,
) -> ApiResult<(StatusCode, Json<Subscription>)> {
    let page = page_address(&body.url)?;
    let config = check_config(&body.config)?;
    ensure_folder_visible(&s, &me, body.folder_id).await?;
    let view_type = match body.view_type {
        Some(view) => view,
        None => s
            .store
            .folder_category(me.id, body.folder_id)
            .await?
            .unwrap_or(0),
    };
    check_view(view_type)?;
    check_feed_cap(&s, me.id, 1).await?;
    let url = scrape_feed_url(&page, &config);
    let host = url::Url::parse(&page)
        .ok()
        .and_then(|u| u.host_str().map(str::to_owned))
        .unwrap_or_else(|| page.clone());
    let config_json = serde_json::to_value(&config).map_err(ApiError::internal)?;
    let feed = s
        .store
        .upsert_scrape_feed(&url, &page, &config_json, &host)
        .await?;
    let subscription = follow_feed(
        &s,
        me.id,
        &feed,
        &NewSubscription {
            folder_id: body.folder_id,
            custom_title: body
                .title
                .map(|t| t.trim().chars().take(300).collect::<String>())
                .filter(|t| !t.is_empty()),
            view_type,
        },
        body.hidden,
    )
    .await?;
    Ok((StatusCode::CREATED, Json(subscription)))
}

/// The address to follow again on undo: a page-to-feed feed by its
/// `scrape://` address while its feed row (with its configuration) still
/// exists, anything else as [`feed_address`] takes it.
pub(crate) async fn restorable_address(s: &AppState, url: &str) -> ApiResult<String> {
    if url.starts_with(SCRAPE_SCHEME) {
        return match s.store.feed_by_url(url).await? {
            Some(feed) if s.store.feed_scrape(feed.id).await?.is_some() => Ok(url.to_owned()),
            _ => Err(ApiError::invalid(
                "that page-to-feed feed no longer exists; follow the page again",
            )),
        };
    }
    feed_address(s, url)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scrape_urls_depend_on_page_and_selectors() {
        let a = ScrapeConfig {
            item: "li".into(),
            ..Default::default()
        };
        let b = ScrapeConfig {
            item: "article".into(),
            ..Default::default()
        };
        let url = scrape_feed_url("https://x.example/", &a);
        assert!(url.starts_with("scrape://") && url.len() == "scrape://".len() + 40);
        assert_eq!(url, scrape_feed_url("https://x.example/", &a.trimmed()));
        assert_ne!(url, scrape_feed_url("https://x.example/", &b));
        assert_ne!(url, scrape_feed_url("https://y.example/", &a));
    }

    #[test]
    fn pages_are_web_addresses() {
        assert!(page_address("rsshub://a/b").is_err());
        assert!(page_address("file:///etc/passwd").is_err());
        assert_eq!(
            page_address("example.com/news").unwrap(),
            "https://example.com/news"
        );
    }
}
