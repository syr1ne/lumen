//! The timeline, the reader and read / star / read-later state.

use axum::{
    Json,
    extract::{Path, Query, State},
};
use chrono::{DateTime, Utc};
use lumen_store::{
    Entry, EntryQuery, EntryStatePatch, EntrySummary, HiddenFeeds, MarkReadBounds, MarkReadScope,
    search_text,
};
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};

use crate::{
    AppState,
    auth::CurrentUser,
    error::{ApiError, ApiResult, ErrorBody},
    events::Event,
    hidden::{ensure_entry_visible, hidden_entries, require_unlocked},
    rules::{rewrite_entry, rewrite_summaries},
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
    /// Only subscriptions of this category (`view_type`, 0 to 5).
    pub view: Option<i16>,
    /// Only hidden feeds' entries (the Hidden tab). Needs hidden feeds
    /// unlocked (403 `hidden_locked` otherwise). Without it, hidden feeds'
    /// entries are always left out, unlocked or not.
    #[serde(default)]
    pub hidden_feeds: bool,
    /// Only entries with a picture to show: an image, or a video with a
    /// poster (any media item with a `preview_url`). The Pictures layout
    /// asks for this; entries it couldn't draw are left out.
    #[serde(default)]
    pub with_pictures: bool,
    /// Only entries with a video or a GIF: a video item, a GIF (by MIME
    /// type or a `.gif` / `.gifv` address), or a YouTube, Vimeo or
    /// Bilibili link as the entry's address or a media item's. The Videos
    /// grid asks for this. Unread counts still count every entry.
    #[serde(default)]
    pub with_videos: bool,
    /// Leave out YouTube Shorts (addresses with `youtube.com/shorts/`).
    #[serde(default)]
    pub no_shorts: bool,
    /// Fill in `inline_html`, the content of Social-view entries, for a
    /// list that shows posts whole (the Social layout). Without it,
    /// `inline_html` is always absent.
    #[serde(default)]
    pub inline_html: bool,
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
    /// On the first page (no `cursor`): the list's mark, a number that
    /// grows as refreshes store entries (in the order they commit, not a
    /// time). Pass it as `stored_up_to` to `POST /entries/mark-read` so
    /// entries stored after this page loaded stay unread; an
    /// `entries_added` event with a higher `stored_seq` brought entries
    /// this list doesn't show yet. Absent on later pages.
    pub stored_up_to: Option<i64>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct StateChange {
    pub ids: Vec<i64>,
    pub read: Option<bool>,
    pub starred: Option<bool>,
    pub read_later: Option<bool>,
    /// Hide from timelines and unread counts (as a rule's "hide" does), or show
    /// again.
    pub hidden: Option<bool>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct StateChanged {
    /// The entries that changed; ids the user can't see are left out.
    pub ids: Vec<i64>,
    /// Hidden feeds are locked for this session, so their entries were left
    /// out too (with the rest it can't see; which ones isn't said). A
    /// client that made the change while they were unlocked keeps the ids
    /// left out and sends them again once they are.
    pub hidden_locked: bool,
}

#[derive(Debug, Clone, Copy, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum MarkReadKind {
    All,
    Feed,
    Folder,
    View,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct MarkRead {
    pub scope: MarkReadKind,
    /// Hidden feeds' entries only (the Hidden tab; needs hidden feeds
    /// unlocked). Without it they are left alone.
    #[serde(default)]
    pub hidden_feeds: bool,
    /// The feed id, folder id or view number; not used with `all`.
    pub id: Option<i64>,
    /// Only entries the list could show: its first page's `stored_up_to`,
    /// so entries stored since it loaded stay unread.
    pub stored_up_to: Option<i64>,
    /// Only entries stored up to this time. Older clients' bound (when the
    /// list was loaded); `stored_up_to` is exact, as the time an entry was
    /// stored is when its refresh began, which can be before a list that
    /// didn't show it loaded.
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

/// Hidden feeds' entries appear only in their own list (the Hidden tab),
/// never in the others, unlocked or not.
fn hidden_scope(hidden_feeds: bool) -> HiddenFeeds {
    if hidden_feeds {
        HiddenFeeds::Only
    } else {
        HiddenFeeds::Exclude
    }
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
    responses((status = 200, body = EntryPage), (status = 422, body = ErrorBody)))]
pub async fn list_entries(
    State(s): State<AppState>,
    me: CurrentUser,
    Query(q): Query<EntryListQuery>,
) -> ApiResult<Json<EntryPage>> {
    if q.hidden_feeds {
        require_unlocked(&me)?;
    }
    let limit = q.limit.unwrap_or(DEFAULT_PAGE).clamp(1, MAX_PAGE);
    let search = q.q.as_deref().and_then(search_text);
    let query = EntryQuery {
        feed_id: q.feed_id,
        folder_id: q.folder_id,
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
        hidden: hidden_scope(q.hidden_feeds),
        with_pictures: q.with_pictures,
        with_videos: q.with_videos,
        no_shorts: q.no_shorts,
        inline_html: q.inline_html,
    };
    // The first page carries the list's mark, read in the same snapshot.
    let (mut entries, stored_up_to) = if query.before.is_none() {
        let (entries, mark) = s.store.entries_with_mark(me.id, &query).await?;
        (entries, Some(mark))
    } else {
        (s.store.entries(me.id, &query).await?, None)
    };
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
        stored_up_to,
    }))
}

/// One entry with its content, for the reader. Hidden entries open too
/// (`hidden_at` is set); an entry of a hidden feed only while hidden feeds
/// are unlocked (404 otherwise).
#[utoipa::path(get, path = "/api/v1/entries/{id}", tag = "entries",
    params(("id" = i64, Path)),
    responses((status = 200, body = Entry), (status = 404, body = ErrorBody)))]
pub async fn get_entry(
    State(s): State<AppState>,
    me: CurrentUser,
    Path(id): Path<i64>,
) -> ApiResult<Json<Entry>> {
    ensure_entry_visible(&s, &me, id).await?;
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
    let mut ids = s
        .store
        .set_entry_state(me.id, &body.ids, patch, me.hidden_unlocked)
        .await?;
    if let Some(hidden) = body.hidden {
        ids.extend(
            s.store
                .set_hidden(me.id, &body.ids, hidden, me.hidden_unlocked)
                .await?,
        );
        ids.sort_unstable();
        ids.dedup();
    }
    if !ids.is_empty() {
        let hidden = hidden_entries(&s, &me, &ids).await;
        s.events
            .send_entries(me.id, Event::EntriesChanged { ids: ids.clone() }, hidden);
    }
    Ok(Json(StateChanged {
        ids,
        hidden_locked: !me.hidden_unlocked,
    }))
}

/// Mark everything in a scope as read, or everything above or below an entry.
///
/// Answers with the ids it changed, so the client can undo exactly those
/// (`POST /entries/state` with `read: false`). `older_than` / `newer_than`
/// name an entry you can see (404 otherwise). Hidden feeds are left alone
/// unless `hidden_feeds` asks for them alone, as the timelines do.
#[utoipa::path(post, path = "/api/v1/entries/mark-read", tag = "entries", request_body = MarkRead,
    responses((status = 200, body = MarkedRead), (status = 404, body = ErrorBody),
        (status = 422, body = ErrorBody)))]
pub async fn mark_read(
    State(s): State<AppState>,
    me: CurrentUser,
    Json(body): Json<MarkRead>,
) -> ApiResult<Json<MarkedRead>> {
    if body.hidden_feeds {
        require_unlocked(&me)?;
    }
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
    };
    let mut keys = [None, None];
    for (key, id) in keys.iter_mut().zip([body.older_than, body.newer_than]) {
        if let Some(id) = id {
            ensure_entry_visible(&s, &me, id).await?;
            *key = Some(s.store.entry_key(me.id, id).await?);
        }
    }
    let [older_than, newer_than] = keys;
    let bounds = MarkReadBounds {
        until: body.until,
        stored_up_to: body.stored_up_to,
        older_than,
        newer_than,
    };
    let mut ids = s
        .store
        .mark_read(me.id, scope, bounds, hidden_scope(body.hidden_feeds))
        .await?;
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
