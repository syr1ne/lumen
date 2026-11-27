//! The signed-in account's UI preferences, shared by all its devices.
//!
//! One JSON document per user: a flat map of preference name → any JSON
//! value. The server doesn't interpret the values (clients own their
//! meaning and defaults), it only bounds the document: key names of 1-64
//! characters from `A-Z a-z 0-9 _ . : -`, at most [`MAX_KEYS`] keys and
//! [`MAX_BYTES`] of JSON. Saves carry the version the client loaded; a save
//! over a newer version fails with 409 `stale`, so two devices never
//! overwrite each other silently. Every save that changes something sends
//! [`Event::PreferencesChanged`] to the user's other open clients.

use axum::{Json, extract::State};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use utoipa::ToSchema;

use crate::{
    AppState,
    auth::CurrentUser,
    error::{ApiError, ApiResult, ErrorBody},
    events::Event,
};

/// Largest preferences document, as compact JSON.
pub const MAX_BYTES: usize = 64 * 1024;
/// Most preferences in one document.
pub const MAX_KEYS: usize = 256;
const MAX_KEY_CHARS: usize = 64;

/// The account's preferences.
#[derive(Debug, Serialize, ToSchema)]
pub struct Preferences {
    /// Preference name → value. Names and values are the clients' own.
    #[schema(value_type = std::collections::HashMap<String, Value>)]
    pub prefs: Map<String, Value>,
    /// 0 until the first save; each save that changes something adds one.
    pub version: i64,
    /// When they were last saved; `null` until the first save.
    pub updated_at: Option<DateTime<Utc>>,
}

impl From<lumen_store::Preferences> for Preferences {
    fn from(p: lumen_store::Preferences) -> Self {
        Self {
            prefs: p.prefs,
            version: p.version,
            updated_at: p.updated_at,
        }
    }
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct PreferencesPut {
    /// The whole document (it replaces the stored one).
    #[schema(value_type = std::collections::HashMap<String, Value>)]
    pub prefs: Map<String, Value>,
    /// The version this document was based on (0 if there was none). When
    /// the stored version differs, nothing is saved and the answer is 409.
    /// Leave it out to overwrite whatever is stored.
    pub version: Option<i64>,
}

/// Checks the document's bounds.
pub fn validate(prefs: &Map<String, Value>) -> ApiResult<()> {
    if prefs.len() > MAX_KEYS {
        return Err(ApiError::invalid(format!(
            "at most {MAX_KEYS} preferences can be saved"
        )));
    }
    for key in prefs.keys() {
        let ok = (1..=MAX_KEY_CHARS).contains(&key.chars().count())
            && key
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | ':' | '-'));
        if !ok {
            return Err(ApiError::invalid(format!(
                "preference names are 1-{MAX_KEY_CHARS} letters, digits or _ . : -"
            )));
        }
    }
    let size = serde_json::to_vec(prefs).map_or(usize::MAX, |b| b.len());
    if size > MAX_BYTES {
        return Err(ApiError::new(
            axum::http::StatusCode::PAYLOAD_TOO_LARGE,
            "too_large",
            format!("preferences are limited to {} KB", MAX_BYTES / 1024),
        ));
    }
    Ok(())
}

/// Get the account's UI preferences.
///
/// An account that never saved any gets an empty document at version 0.
#[utoipa::path(get, path = "/api/v1/account/preferences", tag = "account",
    responses((status = 200, body = Preferences)))]
pub async fn get_preferences(
    State(s): State<AppState>,
    me: CurrentUser,
) -> ApiResult<Json<Preferences>> {
    Ok(Json(s.store.preferences(me.id).await?.into()))
}

/// Replace the account's UI preferences.
///
/// Send the whole document with the `version` it was based on. If another
/// device saved in between, the answer is 409 (`stale`) and nothing is
/// saved: load them again, merge, and retry. The other devices hear about a
/// save through the `preferences_changed` event.
#[utoipa::path(put, path = "/api/v1/account/preferences", tag = "account",
    request_body = PreferencesPut,
    responses((status = 200, body = Preferences),
              (status = 409, body = ErrorBody, description = "Changed on another device since `version`"),
              (status = 413, body = ErrorBody, description = "Larger than 64 KB"),
              (status = 422, body = ErrorBody)))]
pub async fn put_preferences(
    State(s): State<AppState>,
    me: CurrentUser,
    Json(body): Json<PreferencesPut>,
) -> ApiResult<Json<Preferences>> {
    validate(&body.prefs)?;
    if body.version.is_some_and(|v| v < 0) {
        return Err(ApiError::invalid("version can't be negative"));
    }
    let before = body.version;
    let saved = s
        .store
        .put_preferences(me.id, &body.prefs, body.version)
        .await?;
    if before != Some(saved.version) {
        s.events.send(
            me.id,
            Event::PreferencesChanged {
                version: saved.version,
            },
        );
    }
    Ok(Json(saved.into()))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn map(v: Value) -> Map<String, Value> {
        v.as_object().unwrap().clone()
    }

    #[test]
    fn bounds() {
        assert!(validate(&map(json!({"accent": "blue", "b1.keys": {"j": "next"}}))).is_ok());
        assert!(validate(&map(json!({"": 1}))).is_err());
        assert!(validate(&map(json!({"has space": 1}))).is_err());
        assert!(validate(&map(json!({"x".repeat(65): 1}))).is_err());
        let many: Map<String, Value> = (0..=MAX_KEYS)
            .map(|i| (format!("k{i}"), json!(1)))
            .collect();
        assert!(validate(&many).is_err());
        let big = map(json!({"css": "x".repeat(MAX_BYTES)}));
        assert_eq!(
            validate(&big).unwrap_err().status(),
            axum::http::StatusCode::PAYLOAD_TOO_LARGE
        );
    }
}
