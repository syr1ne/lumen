//! Inboxes (entries pushed in by webhook), lists (cross-folder groups of
//! feeds, optionally public) and smart folders (saved searches).

use serde::{Deserialize, Serialize};

use crate::{Conditions, ViewType, double_option};

/// An inbox: a source you push entries into (webhook; email in a later step).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Inbox {
    pub id: i64,
    /// 3–32 characters: lowercase letters, digits, `-` and `_`.
    pub handle: String,
    pub title: String,
    /// Required in the `X-Lumen-Secret` header of webhook calls.
    pub webhook_secret: String,
    pub view_type: ViewType,
    pub created_at: i64,
    #[serde(default)]
    pub unread: i64,
    /// Read newsletters from a mailbox (the password is never returned).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub imap: Option<ImapConfig>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub imap_status: Option<ImapStatus>,
}

/// A mailbox an inbox polls.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(default)]
pub struct ImapConfig {
    pub host: String,
    pub port: u16,
    pub username: String,
    /// Mailbox folder, e.g. `INBOX` or `Newsletters`.
    pub folder: String,
    /// Implicit TLS (port 993). Plain connections are only allowed to localhost.
    pub tls: bool,
    /// Flag fetched messages as read in the mailbox.
    pub mark_seen: bool,
    /// The address mail is sent to (shown and copied; optional).
    pub address: Option<String>,
}

impl Default for ImapConfig {
    fn default() -> Self {
        ImapConfig {
            host: String::new(),
            port: 993,
            username: String::new(),
            folder: "INBOX".into(),
            tls: true,
            mark_seen: false,
            address: None,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct ImapStatus {
    pub has_password: bool,
    pub last_checked_at: Option<i64>,
    pub last_error: Option<String>,
}

/// Set (or remove, with `imap: null`) an inbox's mailbox. `password`:
/// absent keeps the stored one.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct ImapInput {
    pub imap: Option<ImapConfig>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub password: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct NewInbox {
    pub handle: String,
    pub title: String,
    #[serde(default)]
    pub view_type: ViewType,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct InboxPatch {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub view_type: Option<ViewType>,
}

/// Body of `POST /api/inboxes/{handle}/webhook`. Field names follow the
/// common webhook shape (`publishedAt` in camelCase is accepted too).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct InboxItem {
    /// Unique per inbox; a repeated guid updates the existing entry.
    #[serde(default)]
    pub guid: Option<String>,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub url: Option<String>,
    /// HTML (sanitised on arrival) or plain text.
    #[serde(default)]
    pub content: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub author: Option<String>,
    /// RFC 3339 / ISO 8601 date, or milliseconds since the epoch.
    #[serde(default, alias = "published_at")]
    pub published_at: Option<DateValue>,
    /// Image / video URLs.
    #[serde(default)]
    pub media: Vec<InboxMedia>,
}

/// A date as text (RFC 3339 / RFC 2822) or as milliseconds since the epoch.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(untagged)]
pub enum DateValue {
    Millis(i64),
    Text(String),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(untagged)]
pub enum InboxMedia {
    Url(String),
    Object {
        url: String,
        #[serde(default, rename = "type")]
        kind: Option<String>,
    },
}

impl InboxMedia {
    pub fn url(&self) -> &str {
        match self {
            InboxMedia::Url(u) | InboxMedia::Object { url: u, .. } => u,
        }
    }
}

/// A list: a hand-picked group of feeds across folders, with its own timeline.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct FeedList {
    pub id: i64,
    pub title: String,
    pub description: Option<String>,
    pub image: Option<String>,
    pub view_type: ViewType,
    /// Shown read-only at `/public/lists/{slug}` (with RSS, JSON Feed and OPML).
    pub is_public: bool,
    pub slug: Option<String>,
    pub feed_ids: Vec<i64>,
    pub created_at: i64,
    #[serde(default)]
    pub unread: i64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct ListInput {
    pub title: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub image: Option<String>,
    #[serde(default)]
    pub view_type: ViewType,
    #[serde(default)]
    pub is_public: bool,
    /// Public address; derived from the title when empty.
    #[serde(default)]
    pub slug: Option<String>,
    #[serde(default)]
    pub feed_ids: Vec<i64>,
}

/// Add or remove feeds (`add`/`remove`) without resending the whole list.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct ListFeedsPatch {
    #[serde(default)]
    pub add: Vec<i64>,
    #[serde(default)]
    pub remove: Vec<i64>,
}

/// What a smart folder shows.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(default)]
pub struct SmartQuery {
    /// Only unread entries.
    pub unread_only: bool,
    /// Only entries from the last N days.
    pub max_age_days: Option<u32>,
    /// Only one view.
    pub view: Option<ViewType>,
    /// Only a folder and its sub-folders.
    pub folder_id: Option<i64>,
    /// Full-text search words.
    pub search: Option<String>,
    /// Rule conditions (OR of AND groups).
    pub conditions: Conditions,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct SmartFolder {
    pub id: i64,
    pub name: String,
    pub icon: Option<String>,
    pub query: SmartQuery,
    pub sort_order: f64,
    pub created_at: i64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct SmartFolderInput {
    pub name: String,
    #[serde(
        default,
        deserialize_with = "double_option::deserialize",
        skip_serializing_if = "Option::is_none"
    )]
    pub icon: Option<Option<String>>,
    #[serde(default)]
    pub query: SmartQuery,
}

/// Turn a title into a URL-safe slug (`My Rust list` → `my-rust-list`).
pub fn slugify(s: &str) -> String {
    let mut out = String::new();
    for c in s.trim().chars().flat_map(char::to_lowercase) {
        if c.is_ascii_alphanumeric() {
            out.push(c);
        } else if !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
    }
    while out.ends_with('-') {
        out.pop();
    }
    out.chars().take(48).collect()
}

/// Is this a valid inbox handle?
pub fn valid_handle(h: &str) -> bool {
    (3..=32).contains(&h.len())
        && h.chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slugs_and_handles() {
        assert_eq!(slugify("  My Rust & WASM list! "), "my-rust-wasm-list");
        assert_eq!(slugify("Ünïcode"), "n-code");
        assert!(valid_handle("news_letters-1"));
        assert!(!valid_handle("ab"));
        assert!(!valid_handle("Has Caps"));
    }

    #[test]
    fn inbox_item_accepts_both_date_spellings_and_media_shapes() {
        let a: InboxItem = serde_json::from_str(r#"{"title":"x","publishedAt":"2026-01-01T00:00:00Z","media":["https://a/1.png",{"url":"https://a/2.mp4","type":"video"}]}"#).unwrap();
        assert!(a.published_at.is_some());
        assert_eq!(a.media[1].url(), "https://a/2.mp4");
        let b: InboxItem = serde_json::from_str(r#"{"published_at":1700000000000}"#).unwrap();
        assert!(b.published_at.is_some());
    }
}
