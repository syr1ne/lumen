//! Highlights and notes: passages you marked in an entry, each with a colour
//! and an optional note, and the list of all of them (the Highlights view).
//!
//! The client sends the anchor (the passage, a little text around it, where
//! it sits in the article's text and which text it was made on) and finds
//! the passage again itself. Every change tells your other open clients
//! through [`Event::HighlightsChanged`].

use axum::{
    Json,
    extract::{Path, Query, State},
    http::StatusCode,
};
use lumen_store::{
    HIGHLIGHT_COLORS, HiddenFeeds, Highlight, HighlightBody, HighlightPatch, HighlightQuery,
    ListedHighlight, NewHighlight,
    highlights::{MAX_CONTEXT_CHARS, MAX_NOTE_CHARS, MAX_QUOTE_CHARS},
};
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};

use crate::{
    AppState,
    auth::CurrentUser,
    error::{ApiError, ApiResult, ErrorBody},
    events::Event,
    hidden::{ensure_entry_visible, hidden_entries, require_unlocked},
};

const DEFAULT_PAGE: i64 = 50;
const MAX_PAGE: i64 = 500;
/// The longest search text, in characters.
const MAX_SEARCH_CHARS: usize = 200;

#[derive(Debug, Serialize, ToSchema)]
pub struct HighlightList {
    /// In reading order.
    pub items: Vec<Highlight>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct HighlightCreate {
    /// The passage, 1 to 5,000 characters (trimmed).
    pub quote: String,
    /// Text just before it; only the last 64 characters are kept.
    #[serde(default)]
    pub prefix: String,
    /// Text just after it; only the first 64 characters are kept.
    #[serde(default)]
    pub suffix: String,
    /// Where it starts in the article's text (whitespace collapsed, UTF-16
    /// units).
    pub start_offset: i32,
    /// Where it ends (exclusive), after `start_offset`.
    pub end_offset: i32,
    /// The text it was made on (default `feed`).
    pub body: Option<HighlightBody>,
    /// `yellow` (default), `green`, `blue`, `pink` or `purple`.
    pub color: Option<String>,
    /// Up to 10,000 characters (trimmed).
    pub note: Option<String>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct HighlightUpdate {
    pub color: Option<String>,
    /// Up to 10,000 characters (trimmed); empty removes the note.
    pub note: Option<String>,
}

#[derive(Debug, Default, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct HighlightListQuery {
    /// Words that must all appear in the passage, the note or the entry's
    /// title (any case). Up to 200 characters.
    pub q: Option<String>,
    /// Only highlights in this feed's entries.
    pub feed_id: Option<i64>,
    /// Only highlights in entries of feeds you follow in this category
    /// (`view_type`, 0 to 5), as the category tab with Highlights shows.
    pub view: Option<i16>,
    /// Only highlights in hidden feeds' entries (Hidden › Highlights). Needs
    /// hidden feeds unlocked (403 `hidden_locked` otherwise). Without it,
    /// hidden feeds' highlights are always left out, unlocked or not, as
    /// entry lists do.
    #[serde(default)]
    pub hidden_feeds: bool,
    /// `next_cursor` from the previous page.
    pub cursor: Option<String>,
    /// Page size, 1 to 500 (default 50).
    pub limit: Option<i64>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct HighlightPage {
    /// Newest first.
    pub items: Vec<ListedHighlight>,
    /// Pass as `cursor` for the next (older) page; absent on the last one.
    pub next_cursor: Option<String>,
}

fn color(value: Option<&str>) -> ApiResult<Option<String>> {
    match value {
        None => Ok(None),
        Some(c) if HIGHLIGHT_COLORS.contains(&c) => Ok(Some(c.to_owned())),
        Some(_) => Err(ApiError::invalid(format!(
            "color must be one of {}",
            HIGHLIGHT_COLORS.join(", ")
        ))),
    }
}

fn note(value: Option<&str>) -> ApiResult<Option<String>> {
    let Some(text) = value.map(str::trim) else {
        return Ok(None);
    };
    if text.chars().count() > MAX_NOTE_CHARS {
        return Err(ApiError::invalid(format!(
            "a note can have at most {MAX_NOTE_CHARS} characters"
        )));
    }
    Ok(Some(text.to_owned()))
}

/// The last `n` characters of `s`.
fn last_chars(s: &str, n: usize) -> String {
    let skip = s.chars().count().saturating_sub(n);
    s.chars().skip(skip).collect()
}

/// Checks a new highlight and trims it to the limits.
pub fn validate(body: &HighlightCreate) -> ApiResult<NewHighlight> {
    let quote = body.quote.trim();
    let len = quote.chars().count();
    if len == 0 || len > MAX_QUOTE_CHARS {
        return Err(ApiError::invalid(format!(
            "select 1 to {MAX_QUOTE_CHARS} characters to highlight"
        )));
    }
    if body.start_offset < 0 || body.end_offset <= body.start_offset {
        return Err(ApiError::invalid(
            "start_offset must be 0 or more and end_offset after it",
        ));
    }
    Ok(NewHighlight {
        body: body.body.unwrap_or(HighlightBody::Feed),
        quote: quote.to_owned(),
        prefix: last_chars(&body.prefix, MAX_CONTEXT_CHARS),
        suffix: body.suffix.chars().take(MAX_CONTEXT_CHARS).collect(),
        start_offset: body.start_offset,
        end_offset: body.end_offset,
        color: color(body.color.as_deref())?.unwrap_or_else(|| HIGHLIGHT_COLORS[0].to_owned()),
        note: note(body.note.as_deref())?.unwrap_or_default(),
    })
}

/// Tells the user's other clients that the entry's highlights changed
/// (not those with hidden feeds locked, when it is in one).
async fn changed(s: &AppState, me: &CurrentUser, entry_id: i64) {
    let hidden = hidden_entries(s, me, &[entry_id]).await;
    s.events
        .send_entries(me.id, Event::HighlightsChanged { entry_id }, hidden);
}

/// Fails with 404 when the session is locked and the highlight is on an
/// entry of a hidden feed: its quote and note are as hidden as the entry.
async fn ensure_highlight_visible(s: &AppState, me: &CurrentUser, id: i64) -> ApiResult<()> {
    if me.hidden_unlocked {
        return Ok(());
    }
    let entry_id = s.store.highlight_entry_id(me.id, id).await?;
    ensure_entry_visible(s, me, entry_id).await
}

/// Your highlights in an entry.
///
/// In reading order (by where they start).
#[utoipa::path(get, path = "/api/v1/entries/{id}/highlights", tag = "highlights",
    params(("id" = i64, Path)),
    responses((status = 200, body = HighlightList), (status = 404, body = ErrorBody)))]
pub async fn entry_highlights(
    State(s): State<AppState>,
    me: CurrentUser,
    Path(id): Path<i64>,
) -> ApiResult<Json<HighlightList>> {
    ensure_entry_visible(&s, &me, id).await?;
    Ok(Json(HighlightList {
        items: s.store.entry_highlights(me.id, id).await?,
    }))
}

/// Highlight a passage of an entry.
///
/// `prefix` and `suffix` (a little text around the passage) and the offsets
/// let clients find it again when the text changes. At most 500 highlights
/// in an entry and 50,000 in all. A highlighted entry stays yours to open
/// (and is kept by retention) after you unsubscribe from its feed. Your
/// other open clients get a `highlights_changed` event.
#[utoipa::path(post, path = "/api/v1/entries/{id}/highlights", tag = "highlights",
    params(("id" = i64, Path)), request_body = HighlightCreate,
    responses((status = 201, body = Highlight), (status = 404, body = ErrorBody),
        (status = 422, body = ErrorBody)))]
pub async fn create_highlight(
    State(s): State<AppState>,
    me: CurrentUser,
    Path(id): Path<i64>,
    Json(body): Json<HighlightCreate>,
) -> ApiResult<(StatusCode, Json<Highlight>)> {
    let new = validate(&body)?;
    ensure_entry_visible(&s, &me, id).await?;
    let created = s.store.create_highlight(me.id, id, &new).await?;
    changed(&s, &me, id).await;
    Ok((StatusCode::CREATED, Json(created)))
}

/// Change a highlight's colour or note.
#[utoipa::path(patch, path = "/api/v1/highlights/{id}", tag = "highlights",
    params(("id" = i64, Path)), request_body = HighlightUpdate,
    responses((status = 200, body = Highlight), (status = 404, body = ErrorBody),
        (status = 422, body = ErrorBody)))]
pub async fn update_highlight(
    State(s): State<AppState>,
    me: CurrentUser,
    Path(id): Path<i64>,
    Json(body): Json<HighlightUpdate>,
) -> ApiResult<Json<Highlight>> {
    let patch = HighlightPatch {
        color: color(body.color.as_deref())?,
        note: note(body.note.as_deref())?,
    };
    ensure_highlight_visible(&s, &me, id).await?;
    let updated = s.store.update_highlight(me.id, id, &patch).await?;
    changed(&s, &me, updated.entry_id).await;
    Ok(Json(updated))
}

/// Delete a highlight and its note.
#[utoipa::path(delete, path = "/api/v1/highlights/{id}", tag = "highlights",
    params(("id" = i64, Path)),
    responses((status = 204), (status = 404, body = ErrorBody)))]
pub async fn delete_highlight(
    State(s): State<AppState>,
    me: CurrentUser,
    Path(id): Path<i64>,
) -> ApiResult<StatusCode> {
    ensure_highlight_visible(&s, &me, id).await?;
    let entry_id = s.store.delete_highlight(me.id, id).await?;
    changed(&s, &me, entry_id).await;
    Ok(StatusCode::NO_CONTENT)
}

/// All your highlights, newest first, with their entries.
///
/// Search (`q`), a feed and a category (`view`) narrow the list; `cursor`
/// pages through it.
#[utoipa::path(get, path = "/api/v1/highlights", tag = "highlights",
    params(HighlightListQuery),
    responses((status = 200, body = HighlightPage), (status = 422, body = ErrorBody)))]
pub async fn list_highlights(
    State(s): State<AppState>,
    me: CurrentUser,
    Query(q): Query<HighlightListQuery>,
) -> ApiResult<Json<HighlightPage>> {
    let limit = q.limit.unwrap_or(DEFAULT_PAGE).clamp(1, MAX_PAGE);
    let before_id = q
        .cursor
        .as_deref()
        .map(|c| {
            c.parse::<i64>()
                .map_err(|_| ApiError::invalid("bad cursor"))
        })
        .transpose()?;
    let search: Option<String> =
        q.q.as_deref()
            .map(|t| t.trim().chars().take(MAX_SEARCH_CHARS).collect::<String>())
            .filter(|t| !t.is_empty());
    let mut items = s
        .store
        .highlights(
            me.id,
            &HighlightQuery {
                search,
                feed_id: q.feed_id,
                view: q.view,
                before_id,
                limit: limit + 1,
                hidden: if q.hidden_feeds {
                    require_unlocked(&me)?;
                    HiddenFeeds::Only
                } else {
                    HiddenFeeds::Exclude
                },
            },
        )
        .await?;
    let more = items.len() as i64 > limit;
    items.truncate(limit as usize);
    let next_cursor = more
        .then(|| items.last().map(|h| h.highlight.id.to_string()))
        .flatten();
    Ok(Json(HighlightPage { items, next_cursor }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn create(quote: &str) -> HighlightCreate {
        HighlightCreate {
            quote: quote.into(),
            prefix: String::new(),
            suffix: String::new(),
            start_offset: 0,
            end_offset: 4,
            body: None,
            color: None,
            note: None,
        }
    }

    #[test]
    fn checks_and_trims() {
        let ok = validate(&HighlightCreate {
            prefix: "x".repeat(100) + "end",
            suffix: "start".to_owned() + &"y".repeat(100),
            note: Some("  a note  ".into()),
            body: Some(HighlightBody::Full),
            ..create("  some text ")
        })
        .unwrap();
        assert_eq!(ok.quote, "some text");
        assert_eq!(ok.prefix.chars().count(), MAX_CONTEXT_CHARS);
        assert!(ok.prefix.ends_with("end"));
        assert_eq!(ok.suffix.chars().count(), MAX_CONTEXT_CHARS);
        assert!(ok.suffix.starts_with("start"));
        assert_eq!(ok.note, "a note");
        assert_eq!(ok.color, "yellow");
        assert_eq!(ok.body, HighlightBody::Full);

        let long = "é".repeat(MAX_QUOTE_CHARS);
        assert!(validate(&create(&long)).is_ok());
        for bad in [
            create("   "),
            create(&(long.clone() + "é")),
            HighlightCreate {
                color: Some("red".into()),
                ..create("text")
            },
            HighlightCreate {
                note: Some("n".repeat(MAX_NOTE_CHARS + 1)),
                ..create("text")
            },
            HighlightCreate {
                start_offset: -1,
                ..create("text")
            },
            HighlightCreate {
                start_offset: 4,
                end_offset: 4,
                ..create("text")
            },
        ] {
            assert!(validate(&bad).is_err(), "{:?}", bad.quote.len());
        }
    }
}
