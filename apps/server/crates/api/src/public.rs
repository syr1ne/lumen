//! Public list pages: read-only views of a list that its owner made public,
//! reached without signing in by the list's random share slug or by the
//! address its owner chose. Also as RSS, JSON Feed and OPML, with short
//! links (`/l/{slug}/feed.xml`, `/feed.json`, `/opml`) that redirect here.
//!
//! - Only `GET` here is public (see [`crate::auth::PUBLIC_PREFIX`]);
//!   "subscribe to all" is a `POST` and needs an account.
//! - A list that is private, unknown or has a malformed slug answers the same
//!   404, so slugs can't be probed.
//! - Nothing about the owner is exposed: no account data, no read state, no
//!   custom titles, no list or subscription ids. Feed addresses are written
//!   as other readers can use them (`rsshub://` → the instance URL, never
//!   with its key).
//! - Requests are rate-limited per address, and successful responses are
//!   cacheable (`Cache-Control: public, max-age=300`, marked with
//!   [`Cacheable`] so the binary doesn't replace it with `no-store`).

use std::collections::HashMap;

use axum::{
    Json,
    extract::{Path, Query, State},
    http::{HeaderValue, header},
    response::{IntoResponse, Redirect, Response},
};
use chrono::{DateTime, Utc};
use lumen_core::{
    ViewType,
    opml::{self, OpmlDoc, OpmlFeed, OpmlNode},
    syndication::{self, Channel, Item},
};
use lumen_store::{NewSubscription, PublicList, PublicListFeed, StoreError};
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};

use crate::{
    AppState,
    auth::CurrentUser,
    discovery::SCRAPE_SCHEME,
    entries::{decode_cursor, encode_cursor},
    error::{ApiError, ApiResult, ErrorBody},
    events::Event,
    feeds::{ImportFailure, ImportReport, export_url, message},
    jobs,
    limits::ClientAddr,
    lists::plausible_address,
    settings::ServerSettings,
};

/// Entries per page on the public page, and in the RSS feed.
pub const PUBLIC_PAGE: i64 = 50;
/// The `Cache-Control` of public list responses.
pub const PUBLIC_CACHE_CONTROL: &str = "public, max-age=300";

/// Marks a response (in its extensions) as publicly cacheable, so the
/// binary's `no-store` default leaves its `Cache-Control` alone.
#[derive(Debug, Clone, Copy)]
pub struct Cacheable;

fn cacheable(mut resp: Response) -> Response {
    resp.headers_mut().insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static(PUBLIC_CACHE_CONTROL),
    );
    resp.extensions_mut().insert(Cacheable);
    resp
}

/// A public list and a page of its newest entries.
#[derive(Debug, Serialize, ToSchema)]
pub struct PublicListPage {
    pub title: String,
    pub description: String,
    /// The view the owner reads it in: 0 articles, 1 social, 2 pictures,
    /// 3 videos, 4 audio, 5 notifications.
    pub view_type: i16,
    /// The list's picture (`https`), if it has one.
    pub image_url: Option<String>,
    /// The address its owner chose, if any: the one to link to.
    pub address: Option<String>,
    /// The list's feeds, in the owner's order.
    pub feeds: Vec<PublicFeed>,
    /// Newest first, 50 at a time.
    pub entries: Vec<PublicEntry>,
    /// Pass as `cursor` for the next (older) page; absent on the last page.
    pub next_cursor: Option<String>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct PublicFeed {
    /// The feed's own title, else its address.
    pub title: String,
    pub site_url: Option<String>,
    /// The address to follow it at in any reader; absent for a page-to-feed
    /// feed, which only works in Lumen (`site_url` is its page).
    pub feed_url: Option<String>,
}

impl PublicFeed {
    /// The feed's address, else its page (for reports and feed sources).
    fn address(&self) -> String {
        self.feed_url
            .clone()
            .or_else(|| self.site_url.clone())
            .unwrap_or_default()
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub struct PublicEntry {
    pub title: Option<String>,
    pub url: Option<String>,
    /// Plain text.
    pub summary: Option<String>,
    pub published_at: Option<DateTime<Utc>>,
    pub feed_title: String,
}

#[derive(Debug, Default, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct PublicPageQuery {
    /// `next_cursor` from the previous page.
    pub cursor: Option<String>,
}

/// Finds a public list by its random slug or chosen address; anything else
/// is the same 404.
async fn find(s: &AppState, slug: &str) -> ApiResult<PublicList> {
    if !plausible_address(slug) {
        return Err(ApiError::not_found());
    }
    s.store
        .public_list(slug)
        .await?
        .ok_or_else(ApiError::not_found)
}

/// A list's feeds as other readers see them, with their store rows.
async fn feeds(s: &AppState, list: &PublicList) -> ApiResult<Vec<(PublicListFeed, PublicFeed)>> {
    Ok(s.store
        .public_list_feeds(list.id)
        .await?
        .into_iter()
        .map(|row| {
            // Never a `scrape://` address: other readers can't use it.
            let feed_url = (!row.url.starts_with(SCRAPE_SCHEME)).then(|| export_url(s, &row.url));
            let title = row
                .title
                .as_deref()
                .map(str::trim)
                .filter(|t| !t.is_empty())
                .map(str::to_owned)
                .or_else(|| feed_url.clone())
                .or_else(|| row.site_url.clone())
                .unwrap_or_default();
            let public = PublicFeed {
                title,
                site_url: row.site_url.clone(),
                feed_url,
            };
            (row, public)
        })
        .collect())
}

/// The server's public URL without a trailing slash; empty when unknown.
fn base_url(s: &AppState) -> &str {
    s.config
        .public_url
        .as_ref()
        .map_or("", |u| u.as_str().trim_end_matches('/'))
}

/// The address to link to: the one the owner chose, else the one asked for.
fn canonical<'a>(list: &'a PublicList, slug: &'a str) -> &'a str {
    list.custom_slug.as_deref().unwrap_or(slug)
}

/// Where the web client shows the list, absolute when the server knows its
/// public URL.
fn page_url(s: &AppState, slug: &str) -> String {
    format!("{}/l/{slug}", base_url(s))
}

/// The list's newest entries as a channel, for RSS and JSON Feed. `file` is
/// the feed's own file name (`feed.xml`, `feed.json`).
async fn channel(s: &AppState, slug: &str, file: &str) -> ApiResult<Channel> {
    let list = find(s, slug).await?;
    let feeds = feeds(s, &list).await?;
    let sources: HashMap<i64, (String, String)> = feeds
        .iter()
        .map(|(row, public)| (row.feed_id, (public.title.clone(), public.address())))
        .collect();
    let rows = s
        .store
        .public_list_entries(list.id, None, PUBLIC_PAGE)
        .await?;
    let last_build = rows
        .first()
        .map(|e| e.sort_at)
        .map_or(list.updated_at, |at| at.max(list.updated_at));
    let address = canonical(&list, slug);
    let link = page_url(s, address);
    let self_url = s
        .config
        .public_url
        .as_ref()
        .map(|_| format!("{}/api/v1/public/lists/{address}/{file}", base_url(s)));
    Ok(Channel {
        description: if list.description.trim().is_empty() {
            list.title.clone()
        } else {
            list.description.clone()
        },
        title: list.title,
        self_url,
        image: list.image_url,
        last_build: Some(last_build),
        items: rows
            .into_iter()
            .map(|e| Item {
                title: e.title,
                // Entries are the feeds' own; their ids aren't anyone's data.
                id: Some(format!("{link}#{}", e.id)),
                link: e.url,
                description: e.summary,
                published: Some(e.published_at.unwrap_or(e.sort_at)),
                source: sources.get(&e.feed_id).cloned(),
            })
            .collect(),
        link,
    })
}

/// A public list, its feeds and its newest entries. No sign-in needed; the
/// list must be public.
#[utoipa::path(get, path = "/api/v1/public/lists/{slug}", tag = "public",
    params(("slug" = String, Path), PublicPageQuery), security(()),
    responses((status = 200, body = PublicListPage), (status = 404, body = ErrorBody),
        (status = 422, body = ErrorBody), (status = 429, body = ErrorBody)))]
pub async fn public_list(
    State(s): State<AppState>,
    ClientAddr(addr): ClientAddr,
    Path(slug): Path<String>,
    Query(q): Query<PublicPageQuery>,
) -> ApiResult<Response> {
    s.limits.take_public(&addr)?;
    let list = find(&s, &slug).await?;
    let before = q.cursor.as_deref().map(decode_cursor).transpose()?;
    let feeds = feeds(&s, &list).await?;
    let titles: HashMap<i64, &str> = feeds
        .iter()
        .map(|(row, public)| (row.feed_id, public.title.as_str()))
        .collect();
    let mut rows = s
        .store
        .public_list_entries(list.id, before, PUBLIC_PAGE + 1)
        .await?;
    let more = rows.len() as i64 > PUBLIC_PAGE;
    rows.truncate(PUBLIC_PAGE as usize);
    let next_cursor = more
        .then(|| rows.last().map(|e| encode_cursor(e.sort_at, e.id)))
        .flatten();
    let entries = rows
        .into_iter()
        .map(|e| PublicEntry {
            feed_title: titles
                .get(&e.feed_id)
                .copied()
                .unwrap_or_default()
                .to_owned(),
            title: e.title,
            url: e.url,
            summary: e.summary,
            published_at: e.published_at,
        })
        .collect();
    Ok(cacheable(
        Json(PublicListPage {
            title: list.title,
            description: list.description,
            view_type: list.view_type,
            image_url: list.image_url,
            address: list.custom_slug,
            feeds: feeds.into_iter().map(|(_, public)| public).collect(),
            entries,
            next_cursor,
        })
        .into_response(),
    ))
}

/// The list's newest entries as an RSS 2.0 feed, to follow in any reader.
#[utoipa::path(get, path = "/api/v1/public/lists/{slug}/feed.xml", tag = "public",
    params(("slug" = String, Path)), security(()),
    responses((status = 200, content_type = "application/rss+xml", body = String),
        (status = 404, body = ErrorBody), (status = 429, body = ErrorBody)))]
pub async fn public_list_rss(
    State(s): State<AppState>,
    ClientAddr(addr): ClientAddr,
    Path(slug): Path<String>,
) -> ApiResult<Response> {
    s.limits.take_public(&addr)?;
    let channel = channel(&s, &slug, "feed.xml").await?;
    let mut resp = syndication::rss(&channel).into_response();
    resp.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/rss+xml; charset=utf-8"),
    );
    Ok(cacheable(resp))
}

/// The list's newest entries as a JSON Feed 1.1, to follow in any reader.
#[utoipa::path(get, path = "/api/v1/public/lists/{slug}/feed.json", tag = "public",
    params(("slug" = String, Path)), security(()),
    responses((status = 200, content_type = "application/feed+json", body = Object),
        (status = 404, body = ErrorBody), (status = 429, body = ErrorBody)))]
pub async fn public_list_json(
    State(s): State<AppState>,
    ClientAddr(addr): ClientAddr,
    Path(slug): Path<String>,
) -> ApiResult<Response> {
    s.limits.take_public(&addr)?;
    let channel = channel(&s, &slug, "feed.json").await?;
    let mut resp = syndication::json_feed(&channel).into_response();
    resp.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/feed+json; charset=utf-8"),
    );
    Ok(cacheable(resp))
}

/// The files a public list has besides its page.
const LIST_FILES: [&str; 3] = ["feed.xml", "feed.json", "opml"];

/// `/l/{slug}/{file}` (outside the API, next to the web page `/l/{slug}`):
/// a permanent redirect to the API's file, so the short address works in
/// any reader. Only well-formed addresses and known files; the target does
/// the lookup, the rate limit and the caching.
pub async fn short_link(Path((slug, file)): Path<(String, String)>) -> ApiResult<Redirect> {
    if !plausible_address(&slug) || !LIST_FILES.contains(&file.as_str()) {
        return Err(ApiError::not_found());
    }
    // Both parts are plain ASCII from fixed sets: nothing to escape.
    Ok(Redirect::permanent(&format!(
        "/api/v1/public/lists/{slug}/{file}"
    )))
}

/// The list's feeds as OPML, to import into any reader.
#[utoipa::path(get, path = "/api/v1/public/lists/{slug}/opml", tag = "public",
    params(("slug" = String, Path)), security(()),
    responses((status = 200, content_type = "text/x-opml", body = String),
        (status = 404, body = ErrorBody), (status = 429, body = ErrorBody)))]
pub async fn public_list_opml(
    State(s): State<AppState>,
    ClientAddr(addr): ClientAddr,
    Path(slug): Path<String>,
) -> ApiResult<Response> {
    s.limits.take_public(&addr)?;
    let list = find(&s, &slug).await?;
    let view = ViewType::from_i64(i64::from(list.view_type));
    let doc = OpmlDoc {
        title: Some(list.title.clone()),
        root: feeds(&s, &list)
            .await?
            .into_iter()
            // Page-to-feed feeds only work inside Lumen.
            .filter_map(|(_, f)| Some((f.feed_url.clone()?, f)))
            .map(|(xml_url, f)| {
                OpmlNode::Feed(OpmlFeed {
                    xml_url,
                    title: Some(f.title),
                    html_url: f.site_url,
                    view: Some(view),
                })
            })
            .collect(),
    };
    let mut resp = opml::export(&doc).into_response();
    let headers = resp.headers_mut();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("text/x-opml; charset=utf-8"),
    );
    headers.insert(
        header::CONTENT_DISPOSITION,
        HeaderValue::from_static("attachment; filename=\"lumen-list.opml\""),
    );
    Ok(cacheable(resp))
}

/// Follow every feed in someone's public list that you don't follow yet.
/// New subscriptions go to the top level in the list's view; the server's
/// per-account feed limit applies (feeds past it are reported as failed).
#[utoipa::path(post, path = "/api/v1/public/lists/{slug}/subscribe", tag = "public",
    params(("slug" = String, Path)),
    responses((status = 200, body = ImportReport), (status = 401, body = ErrorBody),
        (status = 404, body = ErrorBody), (status = 429, body = ErrorBody)))]
pub async fn subscribe_all(
    State(s): State<AppState>,
    me: CurrentUser,
    ClientAddr(addr): ClientAddr,
    Path(slug): Path<String>,
) -> ApiResult<Json<ImportReport>> {
    s.limits.take_public(&addr)?;
    let list = find(&s, &slug).await?;
    let feeds = feeds(&s, &list).await?;
    let ids: Vec<i64> = feeds.iter().map(|(row, _)| row.feed_id).collect();
    let followed = s.store.followed_feed_ids(me.id, &ids).await?;
    let cap = i64::from(ServerSettings::load(&s).await?.max_feeds_per_user);
    let mut count = s.store.subscription_count(me.id).await?;
    let view_type = list.view_type;
    let mut report = ImportReport::default();
    for (row, public) in feeds {
        if followed.contains(&row.feed_id) {
            report.existing += 1;
            continue;
        }
        if cap > 0 && count >= cap {
            report.failed.push(ImportFailure {
                url: public.address(),
                reason: message(&ApiError::new(
                    axum::http::StatusCode::FORBIDDEN,
                    "feed_limit",
                    "",
                )),
            });
            continue;
        }
        let new = NewSubscription {
            folder_id: None,
            custom_title: None,
            view_type,
        };
        match s.store.subscribe(me.id, row.feed_id, &new).await {
            Ok(_) => {
                report.added += 1;
                count += 1;
                if row.last_checked_at.is_none() {
                    jobs::enqueue_refresh(&s, row.feed_id).await?;
                }
            }
            Err(StoreError::Conflict(_)) => report.existing += 1,
            Err(e) => report.failed.push(ImportFailure {
                url: public.address(),
                reason: message(&e.into()),
            }),
        }
    }
    if report.added > 0 {
        s.events.send(me.id, Event::LibraryChanged);
    }
    Ok(Json(report))
}
