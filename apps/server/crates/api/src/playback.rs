//! Podcast and video playback: where the user stopped each entry and whether
//! they played it to the end, so it resumes on any device and lists can mark
//! it "Played".
//!
//! Players save on pause, on seek, every few seconds while playing and when
//! the page is hidden. Each save that reaches the server tells the user's
//! other open clients through [`Event::PlaybackChanged`].

use axum::{
    Json,
    extract::{Path, Query, State},
};
use chrono::{DateTime, Utc};
use lumen_store::PlaybackSave;
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};

use crate::{
    AppState,
    auth::CurrentUser,
    error::{ApiError, ApiResult, ErrorBody},
    events::Event,
    hidden::{ensure_entry_visible, hidden_entries},
};

/// The longest position or length accepted: a week, in seconds.
pub const MAX_SECS: f64 = 7.0 * 24.0 * 3600.0;
/// Most entries in one recent-playback answer.
const MAX_RECENT: i64 = 1000;
const DEFAULT_RECENT: i64 = 500;
/// Most positions one import may carry.
pub const MAX_IMPORT: usize = 500;

/// Where the user is in an entry's audio or video.
#[derive(Debug, Serialize, ToSchema)]
pub struct Playback {
    pub entry_id: i64,
    /// Where playback stopped, in seconds (0 when never played).
    pub position_secs: f64,
    /// The length the player reported, in seconds, when known.
    pub duration_secs: Option<f64>,
    /// Played to the end (or nearly). Lists show it as "Played".
    pub completed: bool,
    /// When it was first played to the end.
    pub completed_at: Option<DateTime<Utc>>,
    /// When it was last saved; `null` when never played.
    pub updated_at: Option<DateTime<Utc>>,
}

impl From<lumen_store::Playback> for Playback {
    fn from(p: lumen_store::Playback) -> Self {
        Self {
            entry_id: p.entry_id,
            position_secs: p.position_secs,
            duration_secs: p.duration_secs,
            completed: p.completed_at.is_some(),
            completed_at: p.completed_at,
            updated_at: p.updated_at,
        }
    }
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct PlaybackPut {
    /// Seconds from the start, 0 to a week.
    pub position_secs: f64,
    /// The length in seconds, when the player knows it.
    pub duration_secs: Option<f64>,
    /// Played to the end. `false` (the default) clears an earlier
    /// completion: the episode is being played again.
    #[serde(default)]
    pub completed: bool,
}

#[derive(Debug, Default, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct RecentQuery {
    /// How many, 1 to 1000 (default 500).
    pub limit: Option<i64>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct PlaybackList {
    /// Most recently saved first.
    pub items: Vec<Playback>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct ImportItem {
    pub entry_id: i64,
    pub position_secs: f64,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct PlaybackImport {
    /// At most 500 positions.
    pub items: Vec<ImportItem>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct PlaybackImported {
    /// How many positions were added.
    pub imported: u64,
}

fn seconds(value: f64, what: &str) -> ApiResult<f64> {
    if value.is_finite() && (0.0..=MAX_SECS).contains(&value) {
        Ok(value)
    } else {
        Err(ApiError::invalid(format!(
            "{what} must be between 0 and {MAX_SECS} seconds"
        )))
    }
}

/// Checks a save's numbers.
pub fn validate(body: &PlaybackPut) -> ApiResult<PlaybackSave> {
    let position_secs = seconds(body.position_secs, "position_secs")?;
    let duration_secs = body
        .duration_secs
        .map(|d| seconds(d, "duration_secs"))
        .transpose()?;
    if duration_secs == Some(0.0) {
        return Err(ApiError::invalid("duration_secs must be more than 0"));
    }
    Ok(PlaybackSave {
        position_secs,
        duration_secs,
        completed: body.completed,
    })
}

/// Where you stopped an entry's audio or video.
///
/// An entry never played answers position 0 with `updated_at` null.
#[utoipa::path(get, path = "/api/v1/entries/{id}/playback", tag = "entries",
    params(("id" = i64, Path)),
    responses((status = 200, body = Playback), (status = 404, body = ErrorBody)))]
pub async fn get_playback(
    State(s): State<AppState>,
    me: CurrentUser,
    Path(id): Path<i64>,
) -> ApiResult<Json<Playback>> {
    ensure_entry_visible(&s, &me, id).await?;
    Ok(Json(s.store.playback(me.id, id).await?.into()))
}

/// Save where you are in an entry's audio or video.
///
/// `completed` marks it played (the first completion time is kept); a save
/// without it clears an earlier completion. Position 0 without `completed`
/// forgets the entry. Your other open clients get a `playback_changed` event.
#[utoipa::path(put, path = "/api/v1/entries/{id}/playback", tag = "entries",
    params(("id" = i64, Path)), request_body = PlaybackPut,
    responses((status = 200, body = Playback), (status = 404, body = ErrorBody),
        (status = 422, body = ErrorBody)))]
pub async fn put_playback(
    State(s): State<AppState>,
    me: CurrentUser,
    Path(id): Path<i64>,
    Json(body): Json<PlaybackPut>,
) -> ApiResult<Json<Playback>> {
    let save = validate(&body)?;
    ensure_entry_visible(&s, &me, id).await?;
    let saved = s.store.save_playback(me.id, id, &save).await?;
    let hidden = hidden_entries(&s, &me, &[id]).await;
    s.events
        .send_entries(me.id, Event::PlaybackChanged { entry_id: id }, hidden);
    Ok(Json(saved.into()))
}

/// Your most recently played entries, with where you stopped.
///
/// Lists use it to mark episodes played or started.
#[utoipa::path(get, path = "/api/v1/playback", tag = "entries", params(RecentQuery),
    responses((status = 200, body = PlaybackList)))]
pub async fn recent_playback(
    State(s): State<AppState>,
    me: CurrentUser,
    Query(q): Query<RecentQuery>,
) -> ApiResult<Json<PlaybackList>> {
    let limit = q.limit.unwrap_or(DEFAULT_RECENT).clamp(1, MAX_RECENT);
    let items = s
        .store
        .recent_playback(me.id, limit, me.hidden_unlocked)
        .await?;
    Ok(Json(PlaybackList {
        items: items.into_iter().map(Into::into).collect(),
    }))
}

/// Add positions a device saved before playback synced to the account.
///
/// Entries that already have playback on the account keep it; unknown
/// entries and positions of 0 are skipped.
#[utoipa::path(post, path = "/api/v1/playback/import", tag = "entries",
    request_body = PlaybackImport,
    responses((status = 200, body = PlaybackImported), (status = 422, body = ErrorBody)))]
pub async fn import_playback(
    State(s): State<AppState>,
    me: CurrentUser,
    Json(body): Json<PlaybackImport>,
) -> ApiResult<Json<PlaybackImported>> {
    if body.items.len() > MAX_IMPORT {
        return Err(ApiError::invalid(format!(
            "at most {MAX_IMPORT} positions at once"
        )));
    }
    let mut items = Vec::with_capacity(body.items.len());
    for item in &body.items {
        items.push((item.entry_id, seconds(item.position_secs, "position_secs")?));
    }
    // One position per entry: the last one given.
    items.reverse();
    let mut seen = std::collections::HashSet::new();
    items.retain(|(id, _)| seen.insert(*id));
    let imported = s
        .store
        .import_playback(me.id, &items, me.hidden_unlocked)
        .await?;
    if imported > 0 {
        s.events.send(me.id, Event::PlaybackBulkChanged);
    }
    Ok(Json(PlaybackImported { imported }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn put(position_secs: f64, duration_secs: Option<f64>) -> PlaybackPut {
        PlaybackPut {
            position_secs,
            duration_secs,
            completed: false,
        }
    }

    #[test]
    fn numbers_are_checked() {
        assert!(validate(&put(0.0, None)).is_ok());
        assert!(validate(&put(12.5, Some(3600.0))).is_ok());
        assert!(validate(&put(MAX_SECS, Some(MAX_SECS))).is_ok());
        for bad in [
            put(-1.0, None),
            put(f64::NAN, None),
            put(f64::INFINITY, None),
            put(MAX_SECS + 1.0, None),
            put(1.0, Some(0.0)),
            put(1.0, Some(-5.0)),
            put(1.0, Some(f64::NAN)),
        ] {
            assert!(validate(&bad).is_err(), "{bad:?}");
        }
    }
}
