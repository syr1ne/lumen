//! The timeline, the reader and read / star / read-later state.

use axum::{
    Json,
    extract::{Path, Query, State},
};
use chrono::{DateTime, Utc};
use lumen_store::{
    Entry, EntryQuery, EntryStatePatch, EntrySummary, MarkReadBounds, MarkReadScope, search_text,
};
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};

use crate::{
    AppState,
    auth::CurrentUser,
    error::{ApiError, ApiResult, ErrorBody},
    events::Event,
    rules::{rewrite_entry, rewrite_summaries},
    smart_folders,
};

const DEFAULT_PAGE: i64 = 50;
const MAX_PAGE: i64 = 200;
/// Most ids one state change may name.
const MAX_IDS: usize = 1000;

/// Timeline order.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum EntryOrder {
    #[default]
    Newest,
    Oldest,
}

#[derive(Debug, Default, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct EntryListQuery {
    /// Only this feed (a subscription's `feed_id`).
    pub feed_id: Option<i64>,
    /// Only feeds in this folder or its subfolders.
    pub folder_id: Option<i64>,
    /// Only feeds in this list (one of yours; another's answers 404).
    pub list_id: Option<i64>,
    /// Only subscriptions with this view (0 to 5).
    pub view: Option<i16>,
    /// Only unread entries. Ignored while searching (`q`): a search covers
    /// the whole list on screen, read or not.
    #[serde(default)]
    pub unread: bool,
    #[serde(default)]
    pub starred: bool,
    #[serde(default)]
    pub read_later: bool,
    /// History: only entries you have read, most recently read first.
    /// Combines with the other filters and `q`; `unread` and `order` don't
    /// apply, and the cursor follows the read time.
    #[serde(default)]
    pub history: bool,
    /// `newest` first (default) or `oldest` first, by the timeline time
    /// (`sort_at`, then `id`). The cursor follows the order, so pass the
    /// same order with every page.
    #[param(inline)]
    pub order: Option<EntryOrder>,
    /// Search text. Narrows the list chosen by the other filters (feed,
    /// folder, view, starred, read later, history) and keeps its order,
    /// so `cursor` pages through the results. Whole words in title, author,
    /// summary and content, with web-search syntax: `"a phrase"`, `or`,
    /// `-word`. No prefix matching. Text with Chinese, Japanese or Korean
    /// also matches substrings of the title and summary. Trimmed and cut to
    /// 200 characters; empty means no search.
    pub q: Option<String>,
    /// A smart folder's timeline. Combines only with `unread`, `order`, `q`
    /// (on top of the folder's own search words), `cursor` and `limit`. Its pages are filled by checking at most 5,000 entries per
    /// request, so a page can be shorter than `limit` (even empty) and still
    /// have a `next_cursor`: keep paging until it is absent.
    pub smart_folder_id: Option<i64>,
    /// `next_cursor` from the previous page.
    pub cursor: Option<String>,
    /// Page size, 1 to 200 (default 50).
    pub limit: Option<i64>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct EntryPage {
    pub entries: Vec<EntrySummary>,
    /// Pass as `cursor` for the next page (older ones, newer ones when
    /// oldest first); absent on the last page.
    pub next_cursor: Option<String>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct StateChange {
    pub ids: Vec<i64>,
    pub read: Option<bool>,
    pub starred: Option<bool>,
    pub read_later: Option<bool>,
    /// Hide from lists and unread counts (as a rule's "hide" does), or show
    /// again.
    pub hidden: Option<bool>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct StateChanged {
    /// The entries that changed; ids the user can't see are left out.
    pub ids: Vec<i64>,
}

#[derive(Debug, Clone, Copy, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum MarkReadKind {
    All,
    Feed,
    Folder,
    View,
    List,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct MarkRead {
    pub scope: MarkReadKind,
    /// The feed id, folder id, view number or list id; not used with `all`.
    pub id: Option<i64>,
    /// Only entries up to this time: pass when the list was loaded, so
    /// entries that arrived since stay unread.
    pub until: Option<DateTime<Utc>>,
    /// Only entries older than this entry in timeline order (`sort_at`,
    /// then `id`), as listed newest first: "mark below as read" (above when
    /// the list is oldest first). The entry itself is left alone.
    pub older_than: Option<i64>,
    /// Only entries newer than this entry in timeline order: "mark above as
    /// read" (below when the list is oldest first).
    pub newer_than: Option<i64>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct MarkedRead {
    pub count: u64,
    /// The entries this marked read (those already read are left out), so
    /// an undo can mark exactly these unread again.
    pub ids: Vec<i64>,
}

/// A cursor is `<sort_at in microseconds>_<id>`.
pub(crate) fn encode_cursor(sort_at: DateTime<Utc>, id: i64) -> String {
    format!("{}_{}", sort_at.timestamp_micros(), id)
}

pub(crate) fn decode_cursor(cursor: &str) -> ApiResult<(DateTime<Utc>, i64)> {
    let bad = || ApiError::invalid("bad cursor");
    let (micros, id) = cursor.split_once('_').ok_or_else(bad)?;
    let at = DateTime::from_timestamp_micros(micros.parse().map_err(|_| bad())?).ok_or_else(bad)?;
    Ok((at, id.parse().map_err(|_| bad())?))
}

/// The timeline, a page at a time; with `q`, a search within it.
///
/// Newest first unless `order=oldest`; with `history`, the entries you have
/// read, most recently read first.
#[utoipa::path(get, path = "/api/v1/entries", tag = "entries", params(EntryListQuery),
    responses((status = 200, body = EntryPage), (status = 404, body = ErrorBody),
        (status = 422, body = ErrorBody)))]
pub async fn list_entries(
    State(s): State<AppState>,
    me: CurrentUser,
    Query(q): Query<EntryListQuery>,
) -> ApiResult<Json<EntryPage>> {
    let limit = q.limit.unwrap_or(DEFAULT_PAGE).clamp(1, MAX_PAGE);
    let search = q.q.as_deref().and_then(search_text);
    if let Some(id) = q.smart_folder_id {
        if q.feed_id.is_some()
            || q.folder_id.is_some()
            || q.list_id.is_some()
            || q.view.is_some()
            || q.starred
            || q.read_later
            || q.history
        {
            return Err(ApiError::invalid(
                "a smart folder can only be combined with unread, order and q",
            ));
        }
        let req = smart_folders::PageRequest {
            unread: q.unread,
            oldest_first: q.order == Some(EntryOrder::Oldest),
            before: q.cursor.as_deref().map(decode_cursor).transpose()?,
            limit: usize::try_from(limit).unwrap_or(1),
            search,
        };
        let mut page = smart_folders::page(&s, me.id, id, req).await?;
        rewrite_summaries(&s, me.id, &mut page.entries).await?;
        return Ok(Json(page));
    }
    if let Some(list_id) = q.list_id {
        // Someone else's list is "not found", not an empty timeline.
        s.store.list(me.id, list_id).await?;
    }
    let query = EntryQuery {
        feed_id: q.feed_id,
        folder_id: q.folder_id,
        list_id: q.list_id,
        view_type: q.view,
        // ADR 0013: the list's own toggles don't filter search results.
        unread_only: q.unread && search.is_none(),
        starred_only: q.starred,
        read_later_only: q.read_later,
        search,
        oldest_first: q.order == Some(EntryOrder::Oldest),
        history: q.history,
        before: q.cursor.as_deref().map(decode_cursor).transpose()?,
        // One extra row tells whether another page exists.
        limit: limit + 1,
        // The All timelines (everything, or one view) leave out feeds hidden
        // from them; a feed, folder or list shows all of its own.
        // History lists everything read, hidden from All or not.
        skip_hidden_from_all: q.feed_id.is_none()
            && q.folder_id.is_none()
            && q.list_id.is_none()
            && !q.history,
    };
    let mut entries = s.store.entries(me.id, &query).await?;
    let more = entries.len() as i64 > limit;
    entries.truncate(usize::try_from(limit).unwrap_or(usize::MAX));
    let next_cursor = more
        .then(|| {
            entries.last().map(|e| {
                // History pages by read time (always set there).
                let at = if q.history { e.read_at } else { None };
                encode_cursor(at.unwrap_or(e.sort_at), e.id)
            })
        })
        .flatten();
    rewrite_summaries(&s, me.id, &mut entries).await?;
    Ok(Json(EntryPage {
        entries,
        next_cursor,
    }))
}

/// One entry with its content, for the reader. Hidden entries open too
/// (`hidden_at` is set).
#[utoipa::path(get, path = "/api/v1/entries/{id}", tag = "entries",
    params(("id" = i64, Path)),
    responses((status = 200, body = Entry), (status = 404, body = ErrorBody)))]
pub async fn get_entry(
    State(s): State<AppState>,
    me: CurrentUser,
    Path(id): Path<i64>,
) -> ApiResult<Json<Entry>> {
    let mut entry = s.store.entry(me.id, id).await?;
    rewrite_entry(&s, me.id, &mut entry).await?;
    Ok(Json(entry))
}

/// Mark entries read or unread, starred or not, saved for later or not.
#[utoipa::path(post, path = "/api/v1/entries/state", tag = "entries", request_body = StateChange,
    responses((status = 200, body = StateChanged), (status = 422, body = ErrorBody)))]
pub async fn set_state(
    State(s): State<AppState>,
    me: CurrentUser,
    Json(body): Json<StateChange>,
) -> ApiResult<Json<StateChanged>> {
    if body.ids.len() > MAX_IDS {
        return Err(ApiError::invalid(format!("at most {MAX_IDS} ids at once")));
    }
    let patch = EntryStatePatch {
        read: body.read,
        starred: body.starred,
        read_later: body.read_later,
    };
    let mut ids = s.store.set_entry_state(me.id, &body.ids, patch).await?;
    if let Some(hidden) = body.hidden {
        ids.extend(s.store.set_hidden(me.id, &body.ids, hidden).await?);
        ids.sort_unstable();
        ids.dedup();
    }
    if !ids.is_empty() {
        s.events
            .send(me.id, Event::EntriesChanged { ids: ids.clone() });
    }
    Ok(Json(StateChanged { ids }))
}

/// Mark everything in a scope as read, or everything above or below an entry.
///
/// Answers with the ids it changed, so the client can undo exactly those
/// (`POST /entries/state` with `read: false`). `older_than` / `newer_than`
/// name an entry you can see (404 otherwise). `all` and `view` leave out
/// feeds hidden from the All timelines, as those timelines do.
#[utoipa::path(post, path = "/api/v1/entries/mark-read", tag = "entries", request_body = MarkRead,
    responses((status = 200, body = MarkedRead), (status = 404, body = ErrorBody),
        (status = 422, body = ErrorBody)))]
pub async fn mark_read(
    State(s): State<AppState>,
    me: CurrentUser,
    Json(body): Json<MarkRead>,
) -> ApiResult<Json<MarkedRead>> {
    let need_id = || {
        body.id
            .ok_or_else(|| ApiError::invalid("this scope needs an id"))
    };
    let scope = match body.scope {
        MarkReadKind::All => MarkReadScope::All,
        MarkReadKind::Feed => MarkReadScope::Feed(need_id()?),
        MarkReadKind::Folder => MarkReadScope::Folder(need_id()?),
        MarkReadKind::View => MarkReadScope::View(
            i16::try_from(need_id()?)
                .ok()
                .filter(|v| (0..=5).contains(v))
                .ok_or_else(|| ApiError::invalid("view must be 0 to 5"))?,
        ),
        MarkReadKind::List => {
            let id = need_id()?;
            // Someone else's list is "not found", like its timeline.
            s.store.list(me.id, id).await?;
            MarkReadScope::List(id)
        }
    };
    let older_than = match body.older_than {
        Some(id) => Some(s.store.entry_key(me.id, id).await?),
        None => None,
    };
    let newer_than = match body.newer_than {
        Some(id) => Some(s.store.entry_key(me.id, id).await?),
        None => None,
    };
    let bounds = MarkReadBounds {
        until: body.until,
        older_than,
        newer_than,
    };
    let mut ids = s.store.mark_read(me.id, scope, bounds).await?;
    ids.sort_unstable();
    if !ids.is_empty() {
        s.events.send(me.id, Event::EntriesBulkChanged);
    }
    Ok(Json(MarkedRead {
        count: ids.len() as u64,
        ids,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cursor_round_trip() {
        let at = DateTime::from_timestamp_micros(1_732_700_000_123_456).unwrap();
        let entry = EntrySummary {
            id: 42,
            feed_id: 1,
            subscription_id: None,
            feed_title: String::new(),
            url: None,
            title: None,
            author: None,
            author_url: None,
            author_avatar: None,
            summary: None,
            inline_html: None,
            published_at: None,
            sort_at: at,
            media: serde_json::json!([]),
            read_at: None,
            starred_at: None,
            read_later_at: None,
        };
        assert_eq!(
            decode_cursor(&encode_cursor(entry.sort_at, entry.id)).unwrap(),
            (at, 42)
        );
        for bad in ["", "x_1", "1", "1_x", "99999999999999999999_1"] {
            assert!(decode_cursor(bad).is_err(), "{bad}");
        }
    }
}
