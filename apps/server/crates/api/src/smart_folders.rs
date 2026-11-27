//! Smart folders: saved queries with their own timeline and unread count.
//!
//! A query narrows candidates in SQL (unread, view, folder subtree, age,
//! search words), then the rules engine checks its conditions in Rust. A
//! search typed in a smart folder's timeline narrows it further. Timeline pages are
//! filled by scanning in timeline order, at most [`PAGE_SCAN_LIMIT`] rows
//! per request, so paging stays keyset-based; a page can come back short
//! (even empty) with a `next_cursor` when the scan limit was reached first.
//!
//! Unread counts have their own endpoint rather than riding on
//! `GET /api/v1/library`: the library is refetched on most live events and
//! must stay cheap and exact, while a count with conditions costs a scan.
//! Each folder's count looks at no more than [`COUNT_SCAN_LIMIT`] unread
//! candidates and says whether it is exact; folders without conditions are
//! counted in SQL. An account has at most 50 smart folders, so one request
//! is bounded.

use std::collections::HashMap;

use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
};
use chrono::{DateTime, Duration, Utc};
use lumen_core::rules::{CompiledConditions, SmartQuery, validate_name};
use lumen_store::{ScanQuery, SmartFolderInput};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::{
    AppState,
    auth::CurrentUser,
    entries::{EntryPage, encode_cursor},
    error::{ApiError, ApiResult, ErrorBody},
    events::Event,
    rules::{batch_contexts, source_for, user_sources},
};

/// Rows a smart folder page scans at most before it returns what it found.
pub const PAGE_SCAN_LIMIT: usize = 5000;
/// Unread candidates a smart folder count looks at at most.
pub const COUNT_SCAN_LIMIT: usize = 1000;
/// Rows fetched per query while scanning.
const SCAN_BATCH: i64 = 250;

/// A smart folder.
#[derive(Debug, Serialize, ToSchema)]
pub struct SmartFolder {
    pub id: i64,
    pub name: String,
    /// The folder it sits in, in the sidebar; `null` for the top level.
    pub parent_folder_id: Option<i64>,
    pub query: SmartQuery,
    pub sort_order: f64,
    pub created_at: DateTime<Utc>,
    /// Also the version: send it back as `updated_at` when saving.
    pub updated_at: DateTime<Utc>,
}

impl From<lumen_store::SmartFolder> for SmartFolder {
    fn from(f: lumen_store::SmartFolder) -> Self {
        let query = serde_json::from_value(f.query).unwrap_or_else(|e| {
            tracing::warn!(smart_folder_id = f.id, error = %e, "a stored smart folder doesn't parse");
            SmartQuery::default()
        });
        SmartFolder {
            id: f.id,
            name: f.name,
            parent_folder_id: f.parent_folder_id,
            query,
            sort_order: f.sort_order,
            created_at: f.created_at,
            updated_at: f.updated_at,
        }
    }
}

/// A smart folder to create, or to replace an existing one with.
#[derive(Debug, Deserialize, ToSchema)]
pub struct SmartFolderBody {
    /// 1 to 200 characters.
    pub name: String,
    /// Where it appears in the sidebar; leave out for the top level.
    pub parent_folder_id: Option<i64>,
    #[serde(default)]
    pub query: SmartQuery,
    pub sort_order: Option<f64>,
    /// Updates only: the `updated_at` you loaded (409 if it changed since).
    pub updated_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct SmartFolderCount {
    pub id: i64,
    pub unread_count: i64,
    /// False when only the newest 1,000 unread candidates were checked: show
    /// the count as "N+".
    pub exact: bool,
}

async fn into_input(
    s: &AppState,
    user_id: i64,
    body: SmartFolderBody,
) -> ApiResult<SmartFolderInput> {
    validate_name(&body.name, "smart folder").map_err(|e| ApiError::invalid(e.0))?;
    let mut body = body;
    // Stored trimmed; blank is no search.
    body.query.search = body.query.search_words().map(str::to_owned);
    body.query.compile().map_err(|e| ApiError::invalid(e.0))?;
    if body.sort_order.is_some_and(|o| !o.is_finite()) {
        return Err(ApiError::invalid("sort_order must be a number"));
    }
    s.store
        .check_folder(user_id, body.query.folder_id)
        .await
        .map_err(|_| ApiError::invalid("the query's folder isn't one of yours"))?;
    Ok(SmartFolderInput {
        name: body.name,
        parent_folder_id: body.parent_folder_id,
        query: serde_json::to_value(&body.query).map_err(ApiError::internal)?,
        sort_order: body.sort_order,
        version: body.updated_at,
    })
}

/// The stored query, compiled, and the scan that narrows it in SQL.
fn plan(
    folder: &lumen_store::SmartFolder,
    unread: bool,
) -> ApiResult<(CompiledConditions, ScanQuery)> {
    let query: SmartQuery =
        serde_json::from_value(folder.query.clone()).map_err(ApiError::internal)?;
    let conditions = query.compile().map_err(|e| ApiError::invalid(e.0))?;
    let scan = ScanQuery {
        folder_id: query.folder_id,
        view_type: query.view,
        unread_only: query.unread_only || unread,
        since: query
            .max_age_days
            .map(|d| Utc::now() - Duration::days(i64::from(d))),
        with_content: conditions.needs_content(),
        search: query
            .search_words()
            .map(str::to_owned)
            .into_iter()
            .collect(),
        ..Default::default()
    };
    Ok((conditions, scan))
}

/// Where a smart folder page starts and what else narrows it.
#[derive(Debug, Default)]
pub struct PageRequest {
    /// Only unread entries (on top of the folder's own setting).
    pub unread: bool,
    pub oldest_first: bool,
    pub before: Option<(DateTime<Utc>, i64)>,
    pub limit: usize,
    /// A search typed in the folder's timeline, on top of its own words.
    pub search: Option<String>,
}

/// A page of a smart folder's timeline (`GET /api/v1/entries?smart_folder_id=`).
pub async fn page(s: &AppState, user_id: i64, id: i64, req: PageRequest) -> ApiResult<EntryPage> {
    let PageRequest {
        unread,
        oldest_first,
        before,
        limit,
        search,
    } = req;
    let folder = s.store.smart_folder(user_id, id).await?;
    let (conditions, mut scan) = plan(&folder, unread)?;
    scan.search.extend(search);
    let filtered = !conditions.is_empty();
    let sources = if filtered {
        user_sources(s, user_id).await?
    } else {
        HashMap::new()
    };
    let mut orphans = HashMap::new();
    scan.before = before;
    scan.oldest_first = oldest_first;
    // Without conditions every row matches: one query, one extra row to know
    // whether there is more.
    scan.limit = if filtered {
        SCAN_BATCH
    } else {
        i64::try_from(limit).unwrap_or(SCAN_BATCH) + 1
    };
    let mut out = Vec::new();
    let mut scanned = 0;
    let mut exhausted = false;
    while out.len() < limit && scanned < PAGE_SCAN_LIMIT {
        let batch = s.store.scan_entries(user_id, &scan).await?;
        let short = (batch.len() as i64) < scan.limit;
        let total = batch.len();
        let mut used = 0;
        let (batch, ctxs) = batch_contexts(batch, filtered && scan.with_content).await?;
        for (e, ctx) in batch.into_iter().zip(ctxs) {
            used += 1;
            scanned += 1;
            scan.before = Some((e.summary.sort_at, e.summary.id));
            let keep = !filtered || {
                let src = source_for(&sources, &mut orphans, &e.summary);
                conditions.matches(src, &ctx)
            };
            if keep {
                out.push(e.summary);
                if out.len() == limit {
                    break;
                }
            }
        }
        if short && used == total {
            exhausted = true;
            break;
        }
    }
    let next_cursor = (!exhausted)
        .then(|| scan.before.map(|(at, id)| encode_cursor(at, id)))
        .flatten();
    Ok(EntryPage {
        entries: out,
        next_cursor,
    })
}

/// Your smart folders in sidebar order.
#[utoipa::path(get, path = "/api/v1/smart-folders", tag = "smart_folders",
    responses((status = 200, body = Vec<SmartFolder>)))]
pub async fn list_smart_folders(
    State(s): State<AppState>,
    me: CurrentUser,
) -> ApiResult<Json<Vec<SmartFolder>>> {
    Ok(Json(
        s.store
            .smart_folders(me.id)
            .await?
            .into_iter()
            .map(SmartFolder::from)
            .collect(),
    ))
}

#[utoipa::path(get, path = "/api/v1/smart-folders/{id}", tag = "smart_folders",
    params(("id" = i64, Path)),
    responses((status = 200, body = SmartFolder), (status = 404, body = ErrorBody)))]
pub async fn get_smart_folder(
    State(s): State<AppState>,
    me: CurrentUser,
    Path(id): Path<i64>,
) -> ApiResult<Json<SmartFolder>> {
    Ok(Json(s.store.smart_folder(me.id, id).await?.into()))
}

#[utoipa::path(post, path = "/api/v1/smart-folders", tag = "smart_folders",
    request_body = SmartFolderBody,
    responses((status = 201, body = SmartFolder), (status = 422, body = ErrorBody)))]
pub async fn create_smart_folder(
    State(s): State<AppState>,
    me: CurrentUser,
    Json(body): Json<SmartFolderBody>,
) -> ApiResult<(StatusCode, Json<SmartFolder>)> {
    let input = into_input(&s, me.id, body).await?;
    let folder = s.store.create_smart_folder(me.id, &input).await?;
    s.events.send(me.id, Event::LibraryChanged);
    Ok((StatusCode::CREATED, Json(folder.into())))
}

/// Replace a smart folder. Send the `updated_at` you loaded: if it changed
/// since, the answer is 409 (`stale`) and nothing is saved.
#[utoipa::path(put, path = "/api/v1/smart-folders/{id}", tag = "smart_folders",
    params(("id" = i64, Path)), request_body = SmartFolderBody,
    responses((status = 200, body = SmartFolder), (status = 404, body = ErrorBody),
              (status = 409, body = ErrorBody), (status = 422, body = ErrorBody)))]
pub async fn update_smart_folder(
    State(s): State<AppState>,
    me: CurrentUser,
    Path(id): Path<i64>,
    Json(body): Json<SmartFolderBody>,
) -> ApiResult<Json<SmartFolder>> {
    // Someone else's smart folder is "not found" before anything else.
    s.store.smart_folder(me.id, id).await?;
    let input = into_input(&s, me.id, body).await?;
    let folder = s.store.update_smart_folder(me.id, id, &input).await?;
    s.events.send(me.id, Event::LibraryChanged);
    Ok(Json(folder.into()))
}

#[utoipa::path(delete, path = "/api/v1/smart-folders/{id}", tag = "smart_folders",
    params(("id" = i64, Path)),
    responses((status = 204), (status = 404, body = ErrorBody)))]
pub async fn delete_smart_folder(
    State(s): State<AppState>,
    me: CurrentUser,
    Path(id): Path<i64>,
) -> ApiResult<StatusCode> {
    s.store.delete_smart_folder(me.id, id).await?;
    s.events.send(me.id, Event::LibraryChanged);
    Ok(StatusCode::NO_CONTENT)
}

/// Unread counts of your smart folders. Separate from the library so the
/// library stays cheap: fetch this when smart folders are shown, and again
/// after entry events. Folders with conditions check at most the newest
/// 1,000 unread candidates each (`exact` is false when there were more).
#[utoipa::path(get, path = "/api/v1/smart-folders/counts", tag = "smart_folders",
    responses((status = 200, body = Vec<SmartFolderCount>)))]
pub async fn smart_folder_counts(
    State(s): State<AppState>,
    me: CurrentUser,
) -> ApiResult<Json<Vec<SmartFolderCount>>> {
    let folders = s.store.smart_folders(me.id).await?;
    let plans: Vec<_> = folders.iter().map(|f| (f.id, plan(f, true).ok())).collect();
    let sources = if plans
        .iter()
        .any(|(_, p)| p.as_ref().is_some_and(|(c, _)| !c.is_empty()))
    {
        user_sources(&s, me.id).await?
    } else {
        HashMap::new()
    };
    let mut orphans = HashMap::new();
    let mut counts = Vec::with_capacity(plans.len());
    for (id, plan) in plans {
        // Only a row edited in the database can fail to plan.
        let Some((conditions, mut scan)) = plan else {
            counts.push(SmartFolderCount {
                id,
                unread_count: 0,
                exact: false,
            });
            continue;
        };
        if conditions.is_empty() {
            counts.push(SmartFolderCount {
                id,
                unread_count: s.store.count_scan(me.id, &scan).await?,
                exact: true,
            });
            continue;
        }
        let (mut matched, mut scanned, mut exact) = (0, 0, false);
        while scanned < COUNT_SCAN_LIMIT {
            scan.limit = SCAN_BATCH;
            let batch = s.store.scan_entries(me.id, &scan).await?;
            let short = (batch.len() as i64) < scan.limit;
            let (batch, ctxs) = batch_contexts(batch, scan.with_content).await?;
            for (e, ctx) in batch.iter().zip(&ctxs) {
                scanned += 1;
                let src = source_for(&sources, &mut orphans, &e.summary);
                if conditions.matches(src, ctx) {
                    matched += 1;
                }
            }
            match batch.last() {
                Some(last) if !short => {
                    scan.before = Some((last.summary.sort_at, last.summary.id));
                }
                _ => {
                    exact = true;
                    break;
                }
            }
        }
        counts.push(SmartFolderCount {
            id,
            unread_count: matched,
            exact,
        });
    }
    Ok(Json(counts))
}
