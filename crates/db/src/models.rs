//! Domain models shared by the DB, core and API crates.
//!
//! Every JSON column maps to a typed serde struct here, so the UI never has to
//! render an opaque blob.

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

/// The six content views. Stored as an integer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, ToSchema, Default)]
#[serde(rename_all = "snake_case")]
pub enum ViewType {
    #[default]
    Articles = 0,
    Social = 1,
    Pictures = 2,
    Videos = 3,
    Audio = 4,
    Notifications = 5,
}

impl ViewType {
    pub fn from_i64(v: i64) -> Self {
        match v {
            1 => Self::Social,
            2 => Self::Pictures,
            3 => Self::Videos,
            4 => Self::Audio,
            5 => Self::Notifications,
            _ => Self::Articles,
        }
    }
    pub fn as_i64(self) -> i64 {
        self as i64
    }
}

impl sqlx::Type<sqlx::Sqlite> for ViewType {
    fn type_info() -> sqlx::sqlite::SqliteTypeInfo {
        <i64 as sqlx::Type<sqlx::Sqlite>>::type_info()
    }
    fn compatible(ty: &sqlx::sqlite::SqliteTypeInfo) -> bool {
        <i64 as sqlx::Type<sqlx::Sqlite>>::compatible(ty)
    }
}
impl<'r> sqlx::Decode<'r, sqlx::Sqlite> for ViewType {
    fn decode(value: sqlx::sqlite::SqliteValueRef<'r>) -> Result<Self, sqlx::error::BoxDynError> {
        Ok(Self::from_i64(<i64 as sqlx::Decode<sqlx::Sqlite>>::decode(
            value,
        )?))
    }
}

/// Settings a folder passes down to its descendants unless they override them.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(default, deny_unknown_fields)]
pub struct FolderSettings {
    pub sort: Option<SortOrder>,
    /// Refresh interval in seconds for every feed in this subtree (feeds can
    /// still override it individually).
    pub refresh_interval_secs: Option<i64>,
    pub auto_translate: Option<bool>,
    pub full_text: Option<bool>,
    pub notifications: Option<bool>,
    pub hide_all_read: Option<bool>,
}

/// Per-feed overrides.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(default, deny_unknown_fields)]
pub struct FeedSettings {
    pub full_text: Option<bool>,
    pub auto_translate: Option<bool>,
    pub hide_from_timeline: bool,
    pub mute_notifications: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema, Default)]
#[serde(rename_all = "snake_case")]
pub enum SortOrder {
    #[default]
    Newest,
    Oldest,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema, sqlx::FromRow)]
pub struct Folder {
    pub id: i64,
    pub parent_id: Option<i64>,
    pub name: String,
    pub icon: Option<String>,
    pub color: Option<String>,
    pub sort_order: f64,
    pub collapsed: bool,
    pub default_view: Option<ViewType>,
    #[sqlx(json)]
    pub settings: FolderSettings,
    pub created_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema, sqlx::FromRow)]
pub struct Feed {
    pub id: i64,
    pub url: String,
    pub site_url: Option<String>,
    pub title: Option<String>,
    pub custom_title: Option<String>,
    pub description: Option<String>,
    pub image: Option<String>,
    pub language: Option<String>,
    pub folder_id: Option<i64>,
    pub sort_order: f64,
    pub view_type: ViewType,
    #[serde(skip)]
    pub etag: Option<String>,
    #[serde(skip)]
    pub last_modified: Option<String>,
    pub ttl: Option<i64>,
    pub refresh_interval_override: Option<i64>,
    pub next_check_at: i64,
    pub error_count: i64,
    pub last_error: Option<String>,
    pub last_checked_at: Option<i64>,
    pub last_success_at: Option<i64>,
    pub is_rsshub: bool,
    pub rsshub_route: Option<String>,
    pub websub_hub: Option<String>,
    pub paused: bool,
    #[sqlx(json)]
    pub settings: FeedSettings,
    pub created_at: i64,
    /// Set when the user unsubscribed but saved (starred / read-later) entries remain.
    pub unsubscribed_at: Option<i64>,
    /// The URL before a permanent redirect moved this feed.
    pub previous_url: Option<String>,
}

impl FolderSettings {
    /// Fill unset fields from `parent` (used to resolve inheritance up the tree).
    pub fn inherit_from(&mut self, parent: &FolderSettings) {
        self.sort = self.sort.or(parent.sort);
        self.refresh_interval_secs = self.refresh_interval_secs.or(parent.refresh_interval_secs);
        self.auto_translate = self.auto_translate.or(parent.auto_translate);
        self.full_text = self.full_text.or(parent.full_text);
        self.notifications = self.notifications.or(parent.notifications);
        self.hide_all_read = self.hide_all_read.or(parent.hide_all_read);
    }
}

impl Feed {
    pub fn display_title(&self) -> &str {
        self.custom_title
            .as_deref()
            .or(self.title.as_deref())
            .unwrap_or(&self.url)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum MediaKind {
    Image,
    Video,
    Audio,
}

/// An image / video / audio item attached to an entry (Media RSS, inline images…).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
pub struct Media {
    pub kind: MediaKind,
    pub url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mime: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preview_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_secs: Option<u64>,
    /// Placeholder computed server-side for images (see the media probe job).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blurhash: Option<String>,
}

/// An enclosure (podcast episode, torrent, file…).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
pub struct Attachment {
    pub url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mime: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_secs: Option<u64>,
}

/// Lightweight entry row used by timelines (no bodies).
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema, sqlx::FromRow)]
pub struct EntrySummary {
    pub id: i64,
    pub feed_id: Option<i64>,
    pub inbox_id: Option<i64>,
    pub url: Option<String>,
    pub title: Option<String>,
    pub author: Option<String>,
    pub author_avatar: Option<String>,
    pub description: Option<String>,
    pub published_at: Option<i64>,
    pub inserted_at: i64,
    #[sqlx(json)]
    pub media: Vec<Media>,
    pub read_at: Option<i64>,
    pub starred_at: Option<i64>,
    pub read_later_at: Option<i64>,
}

/// Full entry including sanitised content.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema, sqlx::FromRow)]
pub struct Entry {
    pub id: i64,
    pub feed_id: Option<i64>,
    pub inbox_id: Option<i64>,
    pub guid: String,
    pub url: Option<String>,
    pub title: Option<String>,
    pub author: Option<String>,
    pub author_url: Option<String>,
    pub author_avatar: Option<String>,
    pub language: Option<String>,
    pub description: Option<String>,
    pub content_html: Option<String>,
    pub content_readable: Option<String>,
    pub published_at: Option<i64>,
    pub inserted_at: i64,
    #[sqlx(json)]
    pub media: Vec<Media>,
    #[sqlx(json)]
    pub attachments: Vec<Attachment>,
    #[sqlx(json)]
    pub categories: Vec<String>,
    #[sqlx(json)]
    pub extra_links: Vec<ExtraLink>,
    pub read_at: Option<i64>,
    pub starred_at: Option<i64>,
    pub read_later_at: Option<i64>,
    pub hidden: bool,
    pub ai_summary: Option<String>,
    pub extracted_at: Option<i64>,
}

/// An entry as produced by the parser, ready to insert.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct NewEntry {
    pub guid: String,
    pub url: Option<String>,
    pub title: Option<String>,
    pub author: Option<String>,
    pub description: Option<String>,
    pub content_html: Option<String>,
    pub published_at: Option<i64>,
    pub media: Vec<Media>,
    pub attachments: Vec<Attachment>,
    pub categories: Vec<String>,
    pub author_url: Option<String>,
    pub author_avatar: Option<String>,
    pub language: Option<String>,
    pub extra_links: Vec<ExtraLink>,
}

/// A related link attached to an entry (Folo-flavoured JSON Feed `_extra.links`):
/// e.g. the quoted post of a repost, with optional embedded (sanitised) HTML.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
pub struct ExtraLink {
    pub url: String,
    #[serde(default, rename = "type", skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content_html: Option<String>,
}

/// One node of the sidebar tree.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct FolderNode {
    pub folder: Folder,
    pub unread: i64,
    #[schema(no_recursion)]
    pub children: Vec<FolderNode>,
    pub feeds: Vec<FeedWithCount>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct FeedWithCount {
    #[serde(flatten)]
    pub feed: Feed,
    pub unread: i64,
}

/// The full subscription tree: top-level folders plus feeds with no folder.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct Tree {
    pub folders: Vec<FolderNode>,
    pub feeds: Vec<FeedWithCount>,
    pub total_unread: i64,
}
