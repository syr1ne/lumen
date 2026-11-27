//! Finding feeds and moving libraries in and out: discovery, the feed
//! address rules, and OPML import / export.

use axum::{
    Json,
    extract::State,
    http::{HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
};
use lumen_core::{
    SourceError, ViewType, discover_input,
    opml::{self, OpmlDoc, OpmlFeed, OpmlNode},
    resolve_input, rsshub,
};
use lumen_store::{Folder, NewSubscription, StoreError, Subscription};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::{
    AppState,
    auth::CurrentUser,
    error::{ApiError, ApiResult, ErrorBody},
    events::Event,
    jobs,
    library::{check_feed_cap, normalize_feed_url},
};

/// Largest OPML upload accepted.
pub const OPML_LIMIT: usize = 5 * 1024 * 1024;

#[derive(Debug, Deserialize, ToSchema)]
pub struct DiscoverRequest {
    /// A web page, feed URL, site name or `rsshub://` route.
    pub input: String,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct FeedCandidate {
    /// Pass this as `url` to `POST /api/v1/subscriptions`.
    pub url: String,
    pub title: Option<String>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ImportFailure {
    pub url: String,
    pub reason: String,
}

#[derive(Debug, Default, Serialize, ToSchema)]
pub struct ImportReport {
    /// New subscriptions.
    pub added: u32,
    /// Feeds you already followed.
    pub existing: u32,
    pub failed: Vec<ImportFailure>,
}

fn source_error(e: SourceError) -> ApiError {
    match e {
        SourceError::Fetch(e) => ApiError::new(
            StatusCode::UNPROCESSABLE_ENTITY,
            "fetch_failed",
            format!("couldn't fetch it: {e}"),
        ),
        SourceError::Parse(e) => ApiError::new(
            StatusCode::UNPROCESSABLE_ENTITY,
            "not_a_feed",
            format!("that isn't a feed: {e}"),
        ),
        other => ApiError::invalid(other.to_string()),
    }
}

/// The address to store for what the user typed: popular-site profiles map
/// to their feed, `rsshub://` routes stay routes (only when the server has an
/// RSSHub instance), anything else must be an `http(s)` URL.
pub fn feed_address(s: &AppState, input: &str) -> ApiResult<String> {
    let resolved = resolve_input(input, &s.rsshub()).map_err(source_error)?;
    if resolved.route.is_some() {
        if !s.rsshub_enabled() {
            return Err(ApiError::new(
                StatusCode::UNPROCESSABLE_ENTITY,
                "rsshub_disabled",
                "this server has no RSSHub instance, so rsshub:// feeds can't be followed",
            ));
        }
        return Ok(resolved.stored_url());
    }
    normalize_feed_url(&resolved.stored_url())
}

/// Find the feeds a web page or site offers.
#[utoipa::path(post, path = "/api/v1/discover", tag = "library", request_body = DiscoverRequest,
    responses((status = 200, body = Vec<FeedCandidate>), (status = 422, body = ErrorBody)))]
pub async fn discover(
    State(s): State<AppState>,
    _: CurrentUser,
    Json(body): Json<DiscoverRequest>,
) -> ApiResult<Json<Vec<FeedCandidate>>> {
    let input = body.input.trim();
    if input.is_empty() || input.len() > 2048 {
        return Err(ApiError::invalid("enter a web address"));
    }
    if rsshub::parse_shorthand(input).is_some() && !s.rsshub_enabled() {
        return Err(ApiError::new(
            StatusCode::UNPROCESSABLE_ENTITY,
            "rsshub_disabled",
            "this server has no RSSHub instance",
        ));
    }
    let candidates = discover_input(&s.fetcher, input, &s.rsshub())
        .await
        .map_err(source_error)?;
    Ok(Json(
        candidates
            .into_iter()
            .map(|c| FeedCandidate {
                url: c.url,
                title: c.title,
            })
            .collect(),
    ))
}

/// Import an OPML file (the request body). Folders are matched by name, so
/// importing the same file twice adds nothing.
#[utoipa::path(post, path = "/api/v1/opml", tag = "library",
    request_body(content = String, content_type = "text/x-opml"),
    responses((status = 200, body = ImportReport), (status = 422, body = ErrorBody)))]
pub async fn import_opml(
    State(s): State<AppState>,
    me: CurrentUser,
    body: String,
) -> ApiResult<Json<ImportReport>> {
    let doc =
        opml::parse(&body).map_err(|e| ApiError::invalid(format!("not a valid OPML file: {e}")))?;
    let mut report = ImportReport::default();
    let mut stack: Vec<(Vec<OpmlNode>, Option<i64>)> = vec![(doc.root, None)];
    while let Some((nodes, parent)) = stack.pop() {
        for node in nodes {
            match node {
                OpmlNode::Folder { name, children } => {
                    let folder = s.store.ensure_folder(me.id, parent, &name).await?;
                    stack.push((children, Some(folder.id)));
                }
                OpmlNode::Feed(feed) => match import_feed(&s, me.id, parent, &feed).await {
                    Ok(true) => report.added += 1,
                    Ok(false) => report.existing += 1,
                    Err(e) => report.failed.push(ImportFailure {
                        url: feed.xml_url.clone(),
                        reason: e,
                    }),
                },
            }
        }
    }
    s.events.send(me.id, Event::LibraryChanged);
    Ok(Json(report))
}

/// Subscribes to one OPML feed. `Ok(false)` when already subscribed;
/// `Err` carries the reason shown in the report.
async fn import_feed(
    s: &AppState,
    user_id: i64,
    folder_id: Option<i64>,
    feed: &OpmlFeed,
) -> Result<bool, String> {
    let url = feed_address(s, &feed.xml_url).map_err(|e| message(&e))?;
    let row = s
        .store
        .upsert_feed(&url)
        .await
        .map_err(|e| message(&e.into()))?;
    if s.store
        .subscription_for_feed(user_id, row.id)
        .await
        .map_err(|e| message(&e.into()))?
        .is_some()
    {
        return Ok(false);
    }
    check_feed_cap(s, user_id, 1)
        .await
        .map_err(|e| message(&e))?;
    let view = feed
        .view
        .map_or(0, |v| i16::try_from(v.as_i64()).unwrap_or(0));
    match s
        .store
        .subscribe(
            user_id,
            row.id,
            &NewSubscription {
                folder_id,
                custom_title: None,
                view_type: view,
            },
        )
        .await
    {
        Ok(_) => {}
        Err(StoreError::Conflict(_)) => return Ok(false),
        Err(e) => return Err(message(&e.into())),
    }
    if row.last_checked_at.is_none() {
        jobs::enqueue_refresh(s, row.id)
            .await
            .map_err(|e| message(&e))?;
    }
    Ok(true)
}

pub(crate) fn message(e: &ApiError) -> String {
    format!("{} ({})", e.code(), e.status().as_u16())
}

/// Export your subscriptions as OPML, with folders.
#[utoipa::path(get, path = "/api/v1/opml", tag = "library",
    responses((status = 200, content_type = "text/x-opml", body = String)))]
pub async fn export_opml(State(s): State<AppState>, me: CurrentUser) -> ApiResult<Response> {
    let folders = s.store.folders(me.id).await?;
    let subscriptions = s.store.subscriptions(me.id).await?;
    let doc = OpmlDoc {
        title: Some("Lumen subscriptions".into()),
        root: opml_level(&s, None, &folders, &subscriptions),
    };
    let mut resp = opml::export(&doc).into_response();
    let headers = resp.headers_mut();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("text/x-opml; charset=utf-8"),
    );
    headers.insert(
        header::CONTENT_DISPOSITION,
        HeaderValue::from_static("attachment; filename=\"lumen.opml\""),
    );
    Ok(resp)
}

/// The outlines inside `parent` (folders first, then feeds).
pub(crate) fn opml_level(
    s: &AppState,
    parent: Option<i64>,
    folders: &[Folder],
    subscriptions: &[Subscription],
) -> Vec<OpmlNode> {
    let mut nodes: Vec<OpmlNode> = folders
        .iter()
        .filter(|f| f.parent_id == parent)
        .map(|f| OpmlNode::Folder {
            name: f.name.clone(),
            children: opml_level(s, Some(f.id), folders, subscriptions),
        })
        .collect();
    nodes.extend(
        subscriptions
            .iter()
            .filter(|sub| sub.folder_id == parent)
            .map(|sub| OpmlNode::Feed(opml_feed(s, sub))),
    );
    nodes
}

/// A feed address as other readers can use it: an `rsshub://` route becomes
/// the configured instance's URL, never with the access key.
pub(crate) fn export_url(s: &AppState, url: &str) -> String {
    match (rsshub::parse_shorthand(url), &s.live.get().rsshub) {
        (Some(route), Some(settings)) => rsshub::route_url(&settings.url, &route),
        _ => url.to_owned(),
    }
}

fn opml_feed(s: &AppState, sub: &Subscription) -> OpmlFeed {
    OpmlFeed {
        xml_url: export_url(s, &sub.url),
        title: Some(sub.title.clone()),
        html_url: sub.site_url.clone(),
        view: Some(ViewType::from_i64(i64::from(sub.view_type))),
    }
}
