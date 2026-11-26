//! Types shared by every Lumen crate, including the WASM frontend.
//!
//! This crate only depends on `serde`, so it compiles everywhere. Database and
//! OpenAPI derives are opt-in:
//!
//! * `sqlx`: `sqlx::FromRow` / `sqlx::Type` for SQLite (used by `lumen-db`);
//! * `openapi`: `utoipa::ToSchema` / `IntoParams` (used by `lumen-api`).
//!
//! Every JSON column maps to a typed struct here, so the UI never has to render
//! an opaque blob.

mod accounts;
mod ai;
mod channels;
mod collections;
mod integrations;
mod rules;
pub use accounts::*;
pub use ai::*;
pub use channels::*;
pub use collections::*;
pub use integrations::*;
pub use rules::*;

use serde::{Deserialize, Serialize};

// ── Views ───────────────────────────────────────────────────────────────────

/// The six content views. Stored as an integer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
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
    pub const ALL: [ViewType; 6] = [
        ViewType::Articles,
        ViewType::Social,
        ViewType::Pictures,
        ViewType::Videos,
        ViewType::Audio,
        ViewType::Notifications,
    ];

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
    /// The query-string / JSON spelling.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Articles => "articles",
            Self::Social => "social",
            Self::Pictures => "pictures",
            Self::Videos => "videos",
            Self::Audio => "audio",
            Self::Notifications => "notifications",
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Articles => "Articles",
            Self::Social => "Social",
            Self::Pictures => "Pictures",
            Self::Videos => "Videos",
            Self::Audio => "Audio",
            Self::Notifications => "Notifications",
        }
    }
}

#[cfg(feature = "sqlx")]
mod sqlx_impls {
    use super::ViewType;

    impl sqlx::Type<sqlx::Sqlite> for ViewType {
        fn type_info() -> sqlx::sqlite::SqliteTypeInfo {
            <i64 as sqlx::Type<sqlx::Sqlite>>::type_info()
        }
        fn compatible(ty: &sqlx::sqlite::SqliteTypeInfo) -> bool {
            <i64 as sqlx::Type<sqlx::Sqlite>>::compatible(ty)
        }
    }
    impl<'r> sqlx::Decode<'r, sqlx::Sqlite> for ViewType {
        fn decode(
            value: sqlx::sqlite::SqliteValueRef<'r>,
        ) -> Result<Self, sqlx::error::BoxDynError> {
            Ok(Self::from_i64(<i64 as sqlx::Decode<sqlx::Sqlite>>::decode(
                value,
            )?))
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum SortOrder {
    #[default]
    Newest,
    Oldest,
}

/// Which side of the window the app chrome sits on (sidebar, toolbars,
/// corner tools). Text stays left-to-right either way.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum LayoutSide {
    #[default]
    Right,
    Left,
}

impl LayoutSide {
    pub fn as_str(self) -> &'static str {
        match self {
            LayoutSide::Right => "right",
            LayoutSide::Left => "left",
        }
    }
}

/// How wide articles are in the reader. Narrower windows (and phones) always
/// fit the column to the screen; this only lets it grow on wide screens.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum ReaderWidth {
    #[default]
    Standard,
    Wide,
    Wider,
    Full,
}

impl ReaderWidth {
    pub fn as_str(self) -> &'static str {
        match self {
            ReaderWidth::Standard => "standard",
            ReaderWidth::Wide => "wide",
            ReaderWidth::Wider => "wider",
            ReaderWidth::Full => "full",
        }
    }

    pub fn parse(s: &str) -> Self {
        match s {
            "wide" => ReaderWidth::Wide,
            "wider" => ReaderWidth::Wider,
            "full" => ReaderWidth::Full,
            _ => ReaderWidth::Standard,
        }
    }
}

/// How an episode transcript is shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum TranscriptMode {
    /// Only the line being spoken, following playback.
    #[default]
    Line,
    /// Every line, the current one highlighted.
    Full,
}

/// Whether an entry is a short vertical video (a YouTube Short).
///
/// YouTube's own channel feeds link Shorts as `youtube.com/shorts/<id>` (the
/// feeds carry no duration, and every video claims 640×390), so the address
/// decides for YouTube. Other feeds count as short when they give a vertical
/// video of three minutes or less. Keep in step with `SHORTS_SQL` in
/// `lumen-db`.
pub fn is_short_video(url: Option<&str>, media: &[Media]) -> bool {
    let shorts_url = url.is_some_and(|u| {
        let u = u.to_ascii_lowercase();
        u.contains("youtube.com/shorts/") || u.contains("youtu.be/shorts/")
    });
    shorts_url
        || media.iter().any(|m| {
            m.kind == MediaKind::Video
                && matches!((m.width, m.height), (Some(w), Some(h)) if h > w)
                && m.duration_secs.is_some_and(|d| d <= SHORT_VIDEO_MAX_SECS)
        })
}

/// The longest a vertical video can be and still count as a Short.
pub const SHORT_VIDEO_MAX_SECS: u64 = 180;

// ── Folders & feeds ─────────────────────────────────────────────────────────

/// Settings a folder passes down to its descendants unless they override them.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(default, deny_unknown_fields)]
pub struct FolderSettings {
    pub sort: Option<SortOrder>,
    /// Refresh interval in seconds for every feed in this subtree (feeds can
    /// still override it individually).
    pub refresh_interval_secs: Option<i64>,
    pub auto_summary: Option<bool>,
    pub auto_translate: Option<bool>,
    pub full_text: Option<bool>,
    pub notifications: Option<bool>,
    pub hide_all_read: Option<bool>,
    /// Keep this subtree's entries out of the "All" timeline (they still show
    /// when the folder or feed is opened directly).
    pub hide_from_timeline: Option<bool>,
    /// Pictures view layout for this subtree: masonry (`true`) or a square grid.
    pub pictures_masonry: Option<bool>,
}

impl FolderSettings {
    /// Fill unset fields from `parent` (used to resolve inheritance up the tree).
    pub fn inherit_from(&mut self, parent: &FolderSettings) {
        self.sort = self.sort.or(parent.sort);
        self.refresh_interval_secs = self.refresh_interval_secs.or(parent.refresh_interval_secs);
        self.auto_summary = self.auto_summary.or(parent.auto_summary);
        self.auto_translate = self.auto_translate.or(parent.auto_translate);
        self.full_text = self.full_text.or(parent.full_text);
        self.notifications = self.notifications.or(parent.notifications);
        self.hide_all_read = self.hide_all_read.or(parent.hide_all_read);
        self.hide_from_timeline = self.hide_from_timeline.or(parent.hide_from_timeline);
        self.pictures_masonry = self.pictures_masonry.or(parent.pictures_masonry);
    }
}

/// Per-feed overrides.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(default, deny_unknown_fields)]
pub struct FeedSettings {
    pub full_text: Option<bool>,
    pub auto_summary: Option<bool>,
    pub auto_translate: Option<bool>,
    pub hide_from_timeline: bool,
    pub mute_notifications: bool,
    /// The feed is a web page turned into entries with CSS selectors.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scrape: Option<ScrapeConfig>,
}

/// How to turn a web page into a feed ("HTML to RSS").
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(default)]
pub struct ScrapeConfig {
    /// CSS selector matching each item.
    pub item: String,
    /// Selector inside an item for the title (empty: the item's text).
    pub title: String,
    pub title_attr: String,
    /// Selector for the link (empty: the item itself); attribute defaults to `href`.
    pub link: String,
    pub link_attr: String,
    pub description: String,
    pub description_attr: String,
    /// Selector for the date; attribute e.g. `datetime`.
    pub date: String,
    pub date_attr: String,
    /// Selector whose HTML becomes the entry body.
    pub content: String,
    /// Character encoding label (`utf-8`, `shift_jis`…); empty to detect.
    pub encoding: String,
}

/// An item found by a scrape preview.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct ScrapePreview {
    pub title: Option<String>,
    pub items: Vec<PreviewEntry>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[cfg_attr(feature = "sqlx", derive(sqlx::FromRow))]
pub struct Folder {
    pub id: i64,
    pub parent_id: Option<i64>,
    pub name: String,
    pub icon: Option<String>,
    pub color: Option<String>,
    pub sort_order: f64,
    pub collapsed: bool,
    pub default_view: Option<ViewType>,
    #[cfg_attr(feature = "sqlx", sqlx(json))]
    pub settings: FolderSettings,
    pub created_at: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[cfg_attr(feature = "sqlx", derive(sqlx::FromRow))]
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
    /// When the current run of failures started.
    pub error_since: Option<i64>,
    pub last_checked_at: Option<i64>,
    pub last_success_at: Option<i64>,
    pub is_rsshub: bool,
    pub rsshub_route: Option<String>,
    pub websub_hub: Option<String>,
    pub paused: bool,
    #[cfg_attr(feature = "sqlx", sqlx(json))]
    pub settings: FeedSettings,
    pub created_at: i64,
    /// Set when the user unsubscribed but saved (starred / read-later) entries remain.
    pub unsubscribed_at: Option<i64>,
    /// The URL before a permanent redirect moved this feed.
    pub previous_url: Option<String>,
}

impl Feed {
    pub fn display_title(&self) -> &str {
        self.custom_title
            .as_deref()
            .or(self.title.as_deref())
            .unwrap_or(&self.url)
    }
}

/// One node of the sidebar tree.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct FolderNode {
    pub folder: Folder,
    pub unread: i64,
    #[cfg_attr(feature = "openapi", schema(no_recursion))]
    pub children: Vec<FolderNode>,
    pub feeds: Vec<FeedWithCount>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct FeedWithCount {
    #[serde(flatten)]
    pub feed: Feed,
    pub unread: i64,
}

/// The full subscription tree: top-level folders plus feeds with no folder.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Tree {
    pub folders: Vec<FolderNode>,
    pub feeds: Vec<FeedWithCount>,
    pub total_unread: i64,
}

// ── Entries ─────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum MediaKind {
    Image,
    Video,
    Audio,
}

/// An image / video / audio item attached to an entry (Media RSS, inline images…).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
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
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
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
    /// What the file is for, when it isn't the entry's main enclosure:
    /// `"transcript"` (Podcasting 2.0 `<podcast:transcript>`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rel: Option<String>,
}

impl Attachment {
    pub fn is_transcript(&self) -> bool {
        self.rel.as_deref() == Some("transcript")
    }
    /// Playable in an `<audio>` element.
    pub fn is_audio(&self) -> bool {
        !self.is_transcript()
            && (self
                .mime
                .as_deref()
                .is_some_and(|m| m.starts_with("audio/"))
                || (self.mime.is_none()
                    && [".mp3", ".m4a", ".aac", ".ogg", ".opus", ".wav", ".flac"]
                        .iter()
                        .any(|ext| {
                            self.url
                                .split(['?', '#'])
                                .next()
                                .unwrap_or("")
                                .to_ascii_lowercase()
                                .ends_with(ext)
                        })))
    }
    /// Playable in a `<video>` element.
    pub fn is_video(&self) -> bool {
        !self.is_transcript()
            && self
                .mime
                .as_deref()
                .is_some_and(|m| m.starts_with("video/"))
    }
}

/// A related link attached to an entry (Folo-flavoured JSON Feed `_extra.links`):
/// e.g. the quoted post of a repost, with optional embedded (sanitised) HTML.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct ExtraLink {
    pub url: String,
    #[serde(default, rename = "type", skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content_html: Option<String>,
}

/// Lightweight entry row used by timelines (no bodies).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[cfg_attr(feature = "sqlx", derive(sqlx::FromRow))]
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
    #[cfg_attr(feature = "sqlx", sqlx(json))]
    pub media: Vec<Media>,
    #[cfg_attr(feature = "sqlx", sqlx(json))]
    #[serde(default)]
    pub attachments: Vec<Attachment>,
    /// Sanitised HTML body, only filled when the query asks for it
    /// (`include_content`, used by the Social view).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content: Option<String>,
    pub read_at: Option<i64>,
    pub starred_at: Option<i64>,
    pub read_later_at: Option<i64>,
    /// Saved playback position for audio/video, in seconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub play_position: Option<f64>,
    /// When the episode was played to the end.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub play_completed_at: Option<i64>,
}

impl EntrySummary {
    /// The first playable audio enclosure.
    pub fn audio(&self) -> Option<&Attachment> {
        self.attachments.iter().find(|a| a.is_audio())
    }
}

/// Full entry including sanitised content.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[cfg_attr(feature = "sqlx", derive(sqlx::FromRow))]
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
    #[cfg_attr(feature = "sqlx", sqlx(json))]
    pub media: Vec<Media>,
    #[cfg_attr(feature = "sqlx", sqlx(json))]
    pub attachments: Vec<Attachment>,
    #[cfg_attr(feature = "sqlx", sqlx(json))]
    pub categories: Vec<String>,
    #[cfg_attr(feature = "sqlx", sqlx(json))]
    pub extra_links: Vec<ExtraLink>,
    pub read_at: Option<i64>,
    pub starred_at: Option<i64>,
    pub read_later_at: Option<i64>,
    pub hidden: bool,
    pub ai_summary: Option<String>,
    pub extracted_at: Option<i64>,
    /// Set by a rule: open as `full_text` or `website`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub open_mode: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub play_position: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub play_completed_at: Option<i64>,
}

impl Entry {
    pub fn audio(&self) -> Option<&Attachment> {
        self.attachments.iter().find(|a| a.is_audio())
    }
    pub fn transcript(&self) -> Option<&Attachment> {
        self.attachments.iter().find(|a| a.is_transcript())
    }
    /// The summary view of this entry (for lists built from a full entry).
    pub fn summary(&self) -> EntrySummary {
        EntrySummary {
            id: self.id,
            feed_id: self.feed_id,
            inbox_id: self.inbox_id,
            url: self.url.clone(),
            title: self.title.clone(),
            author: self.author.clone(),
            author_avatar: self.author_avatar.clone(),
            description: self.description.clone(),
            published_at: self.published_at,
            inserted_at: self.inserted_at,
            media: self.media.clone(),
            attachments: self.attachments.clone(),
            content: None,
            read_at: self.read_at,
            starred_at: self.starred_at,
            read_later_at: self.read_later_at,
            play_position: self.play_position,
            play_completed_at: self.play_completed_at,
        }
    }
}

/// Activity of one feed (feed manager).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[cfg_attr(feature = "sqlx", derive(sqlx::FromRow))]
pub struct FeedStats {
    pub feed_id: i64,
    pub entries: i64,
    /// Entries per week over the last 30 days.
    pub per_week: f64,
    pub latest_at: Option<i64>,
}

/// Saved playback position (`PUT /api/entries/{id}/playback`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Playback {
    pub position_secs: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_secs: Option<f64>,
    /// Played to the end.
    #[serde(default)]
    pub completed: bool,
}

/// One timed line of a transcript.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct TranscriptCue {
    /// Start time in seconds.
    pub start: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end: Option<f64>,
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speaker: Option<String>,
}

/// A parsed episode transcript (`GET /api/entries/{id}/transcript`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Transcript {
    pub url: String,
    /// Timed cues (WebVTT, SRT, Podcasting 2.0 JSON). Empty for plain text.
    pub cues: Vec<TranscriptCue>,
    /// Untimed text (HTML or plain transcripts), already reduced to paragraphs.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub paragraphs: Vec<String>,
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

// ── Timeline queries ────────────────────────────────────────────────────────

/// Which entries a timeline shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(tag = "kind", content = "id", rename_all = "snake_case")]
pub enum Scope {
    #[default]
    All,
    Feed(i64),
    /// A folder and all of its sub-folders.
    Folder(i64),
    Inbox(i64),
    View(ViewType),
    /// Every feed in a list.
    List(i64),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum Filter {
    #[default]
    All,
    Unread,
    Starred,
    ReadLater,
    /// Recently read, newest read first.
    History,
}

impl Filter {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::All => "all",
            Self::Unread => "unread",
            Self::Starred => "starred",
            Self::ReadLater => "read_later",
            Self::History => "history",
        }
    }
}

/// Query-string parameters for `GET /api/entries`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema, utoipa::IntoParams), into_params(parameter_in = Query))]
pub struct EntryQuery {
    pub feed_id: Option<i64>,
    pub folder_id: Option<i64>,
    pub inbox_id: Option<i64>,
    pub list_id: Option<i64>,
    /// A smart folder (saved search).
    pub smart_id: Option<i64>,
    pub view: Option<ViewType>,
    #[serde(default)]
    pub filter: Filter,
    #[serde(default)]
    pub sort: SortOrder,
    /// Opaque cursor returned as `next_cursor` by the previous page.
    pub cursor: Option<String>,
    pub limit: Option<i64>,
    /// Include each entry's HTML body (`content`). Off by default: lists
    /// normally only need titles and excerpts.
    #[serde(default)]
    pub include_content: bool,
    /// Leave out short vertical videos (see [`is_short_video`]).
    #[serde(default)]
    pub hide_shorts: bool,
}

/// Longest search text accepted, in characters.
pub const MAX_SEARCH_CHARS: usize = 500;

impl EntryQuery {
    /// Whether this picks out part of the library (a source or a filter).
    /// A search with a query that doesn't narrow covers the whole library.
    pub fn narrows(&self) -> bool {
        self.scope() != Scope::All || self.smart_id.is_some() || self.filter != Filter::All
    }

    pub fn scope(&self) -> Scope {
        if let Some(id) = self.feed_id {
            Scope::Feed(id)
        } else if let Some(id) = self.folder_id {
            Scope::Folder(id)
        } else if let Some(id) = self.inbox_id {
            Scope::Inbox(id)
        } else if let Some(id) = self.list_id {
            Scope::List(id)
        } else if let Some(v) = self.view {
            Scope::View(v)
        } else {
            Scope::All
        }
    }

    /// `key=value&…` for `GET /api/entries`.
    pub fn to_query_string(&self) -> String {
        let mut parts: Vec<String> = vec![];
        let mut push = |k: &str, v: String| parts.push(format!("{k}={}", encode_component(&v)));
        if let Some(v) = self.feed_id {
            push("feed_id", v.to_string());
        }
        if let Some(v) = self.folder_id {
            push("folder_id", v.to_string());
        }
        if let Some(v) = self.inbox_id {
            push("inbox_id", v.to_string());
        }
        if let Some(v) = self.list_id {
            push("list_id", v.to_string());
        }
        if let Some(v) = self.smart_id {
            push("smart_id", v.to_string());
        }
        if let Some(v) = self.view {
            push("view", v.as_str().into());
        }
        push("filter", self.filter.as_str().into());
        push(
            "sort",
            if self.sort == SortOrder::Oldest {
                "oldest"
            } else {
                "newest"
            }
            .into(),
        );
        if let Some(c) = &self.cursor {
            push("cursor", c.clone());
        }
        if let Some(l) = self.limit {
            push("limit", l.to_string());
        }
        if self.include_content {
            push("include_content", "true".into());
        }
        if self.hide_shorts {
            push("hide_shorts", "true".into());
        }
        parts.join("&")
    }
}

/// Minimal percent-encoding for query values.
pub fn encode_component(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// Reverses percent-encoding (such as [`encode_component`]'s). `None` when
/// an escape is malformed or the result isn't UTF-8, like JavaScript's
/// `decodeURIComponent`.
pub fn decode_component(s: &str) -> Option<String> {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hex = bytes.get(i + 1..i + 3)?;
            if !hex.iter().all(u8::is_ascii_hexdigit) {
                return None;
            }
            out.push(u8::from_str_radix(std::str::from_utf8(hex).ok()?, 16).ok()?);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct EntryPage {
    pub entries: Vec<EntrySummary>,
    pub next_cursor: Option<String>,
}

/// State changes applied to a set of entries.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct EntryStatePatch {
    pub ids: Vec<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub read: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub starred: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub read_later: Option<bool>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct MarkReadRequest {
    #[serde(default)]
    pub scope: Scope,
    /// Only entries published before this unix-ms timestamp.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub older_than: Option<i64>,
    /// Only entries published after this unix-ms timestamp.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub newer_than: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct MarkReadResponse {
    /// Pass these back to `/api/entries/state` with `read: false` to undo.
    pub ids: Vec<i64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct SearchHit {
    #[serde(flatten)]
    pub entry: EntrySummary,
    /// Snippet with matches wrapped in `<mark>`…`</mark>`.
    pub snippet: String,
}

// ── Mutations ───────────────────────────────────────────────────────────────

/// Distinguishes "field absent" from "field set to null" in JSON patches.
/// Serialising: `None` is skipped, `Some(None)` is written as `null`.
pub mod double_option {
    use serde::{Deserialize, Deserializer};
    pub fn deserialize<'de, T, D>(d: D) -> Result<Option<Option<T>>, D::Error>
    where
        T: Deserialize<'de>,
        D: Deserializer<'de>,
    {
        Option::<T>::deserialize(d).map(Some)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct NewFolder {
    pub name: String,
    pub parent_id: Option<i64>,
    pub icon: Option<String>,
    pub color: Option<String>,
}

/// Partial update. `parent_id: Some(None)` moves the folder to the root.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct FolderPatch {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(
        default,
        deserialize_with = "double_option::deserialize",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(feature = "openapi", schema(value_type = Option<i64>))]
    pub parent_id: Option<Option<i64>>,
    #[serde(
        default,
        deserialize_with = "double_option::deserialize",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(feature = "openapi", schema(value_type = Option<String>))]
    pub icon: Option<Option<String>>,
    #[serde(
        default,
        deserialize_with = "double_option::deserialize",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(feature = "openapi", schema(value_type = Option<String>))]
    pub color: Option<Option<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sort_order: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub collapsed: Option<bool>,
    #[serde(
        default,
        deserialize_with = "double_option::deserialize",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(feature = "openapi", schema(value_type = Option<ViewType>))]
    pub default_view: Option<Option<ViewType>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub settings: Option<FolderSettings>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum DeleteMode {
    /// Child folders and feeds move up to the deleted folder's parent.
    #[default]
    MoveChildrenUp,
    /// Delete the whole subtree, including the feeds in it and their entries.
    DeleteFeeds,
}

/// Partial update of a feed from the UI.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct FeedPatch {
    #[serde(
        default,
        deserialize_with = "double_option::deserialize",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(feature = "openapi", schema(value_type = Option<String>))]
    pub custom_title: Option<Option<String>>,
    #[serde(
        default,
        deserialize_with = "double_option::deserialize",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(feature = "openapi", schema(value_type = Option<i64>))]
    pub folder_id: Option<Option<i64>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sort_order: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub view_type: Option<ViewType>,
    /// Seconds. `null` clears the override.
    #[serde(
        default,
        deserialize_with = "double_option::deserialize",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(feature = "openapi", schema(value_type = Option<i64>))]
    pub refresh_interval_override: Option<Option<i64>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub paused: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub settings: Option<FeedSettings>,
}

// ── Subscribing ─────────────────────────────────────────────────────────────

/// What the user picked in the subscribe dialog.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct SubscribeRequest {
    /// Feed URL, site URL, bare domain or `rsshub://route`.
    pub url: String,
    pub folder_id: Option<i64>,
    pub title: Option<String>,
    #[serde(default)]
    pub view_type: Option<ViewType>,
    #[serde(default)]
    pub hide_from_timeline: bool,
    /// Treat `url` as a web page and turn it into entries with these selectors.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scrape: Option<ScrapeConfig>,
}

/// A feed found on a page by auto-discovery.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Candidate {
    pub url: String,
    pub title: Option<String>,
}

/// Preview shown before following.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct FeedPreview {
    pub url: String,
    pub title: Option<String>,
    pub description: Option<String>,
    pub site_url: Option<String>,
    pub image: Option<String>,
    pub entry_count: usize,
    pub recent: Vec<PreviewEntry>,
    pub suggested_view: ViewType,
    pub already_subscribed: Option<i64>,
    /// Average posts per week over the entries in the feed, when dated.
    pub updates_per_week: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct PreviewEntry {
    pub title: Option<String>,
    pub url: Option<String>,
    pub published_at: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct RefreshReport {
    pub feed_id: i64,
    pub new_entries: usize,
    pub not_modified: bool,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct ImportReport {
    pub folders_created: usize,
    pub feeds_added: usize,
    pub feeds_skipped: usize,
}

// ── OPML ────────────────────────────────────────────────────────────────────

/// One node of an OPML file, as previewed before importing.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum OpmlPreviewNode {
    Folder {
        name: String,
        #[cfg_attr(feature = "openapi", schema(no_recursion))]
        children: Vec<OpmlPreviewNode>,
    },
    Feed {
        url: String,
        title: Option<String>,
        site_url: Option<String>,
        /// Already followed (it will be skipped).
        subscribed: bool,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct OpmlPreview {
    pub title: Option<String>,
    pub nodes: Vec<OpmlPreviewNode>,
    pub feed_count: usize,
}

/// Import an OPML document, optionally only some of its feeds.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct OpmlImportRequest {
    pub xml: String,
    /// Feed URLs to import; `None` imports everything.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub include: Option<Vec<String>>,
    /// Import under this folder instead of the top level.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder_id: Option<i64>,
}

/// How exported OPML is structured.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum OpmlLayout {
    /// Nested folders, as in Lumen.
    #[default]
    Folders,
    /// One top-level outline per view (Articles, Social, …).
    Views,
    /// No folders at all.
    Flat,
}

// ── Real-time events ────────────────────────────────────────────────────────

/// Real-time events pushed to the UI over SSE (`GET /api/events`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Event {
    /// New entries arrived for a feed.
    EntriesAdded {
        feed_id: i64,
        entry_ids: Vec<i64>,
    },
    /// Feed metadata or health changed.
    FeedUpdated {
        feed_id: i64,
    },
    FeedError {
        feed_id: i64,
        error: String,
    },
    /// Read state changed somewhere; clients should refetch counts.
    UnreadChanged,
    /// Subscriptions or folders changed structurally.
    TreeChanged,
    RefreshStarted {
        feeds: usize,
    },
    RefreshFinished {
        feeds: usize,
        new_entries: usize,
    },
    /// New entries arrived in an inbox.
    InboxUpdated {
        inbox_id: i64,
    },
    /// Lists, inboxes or smart folders changed.
    CollectionsChanged,
    /// A rule asked to notify about an entry.
    Notification {
        id: i64,
        entry_id: Option<i64>,
        title: String,
        body: Option<String>,
    },
    /// A chat message was added or changed (sent repeatedly while streaming).
    ChatMessage {
        message: Box<ChatMessage>,
    },
    /// Chat sessions were added, renamed, read or deleted.
    ChatSessionsChanged,
    /// AI settings, providers, MCP servers or tasks changed.
    AiChanged,
}

// ── Settings ────────────────────────────────────────────────────────────────

/// Feed fetching / refresh behaviour.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(default, deny_unknown_fields)]
pub struct FetchSettings {
    /// Default refresh interval in seconds when nothing better is known.
    pub default_interval_secs: i64,
    /// Lower bound for adaptive intervals, in seconds.
    pub min_interval_secs: i64,
    /// Upper bound for adaptive intervals and error backoff, in seconds.
    pub max_interval_secs: i64,
    /// Global number of feeds fetched in parallel.
    pub concurrency: usize,
    /// Parallel requests allowed to a single host.
    pub per_host_concurrency: usize,
    pub request_timeout_secs: u64,
    /// `None` uses the built-in Lumen user agent.
    pub user_agent: Option<String>,
    /// Optional HTTP(S)/SOCKS proxy URL for feed requests.
    pub proxy: Option<String>,
    /// Base URL of the RSSHub instance used for `rsshub://` routes.
    pub rsshub_url: String,
    /// Access key for the primary instance (`ACCESS_KEY` on self-hosted RSSHub).
    pub rsshub_key: Option<String>,
    /// Instances tried in order when the primary one fails ("use as
    /// fallback"); empty means "use only the primary".
    pub rsshub_fallbacks: Vec<RsshubInstance>,
    /// Keep read entries for this many days (`None` = forever). Starred and
    /// read-later entries are always kept.
    pub retention_days: Option<i64>,
}

impl Default for FetchSettings {
    fn default() -> Self {
        Self {
            default_interval_secs: 30 * 60,
            min_interval_secs: 5 * 60,
            max_interval_secs: 24 * 60 * 60,
            concurrency: 16,
            per_host_concurrency: 2,
            request_timeout_secs: 30,
            user_agent: None,
            proxy: None,
            rsshub_url: "https://rsshub.app".into(),
            rsshub_key: None,
            rsshub_fallbacks: vec![],
            retention_days: None,
        }
    }
}

/// An extra RSSHub instance.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct RsshubInstance {
    pub url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
}

/// One parameter of an RSSHub route.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct RouteParam {
    pub name: String,
    pub required: bool,
    #[serde(default)]
    pub description: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default: Option<String>,
    /// (value, label) choices.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<(String, String)>,
}

/// An RSSHub route from the instance's catalogue.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct RsshubRoute {
    pub namespace: String,
    pub namespace_name: String,
    /// Route path, e.g. `/github/issue/:user/:repo/:state?`.
    pub path: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub example: Option<String>,
    #[serde(default)]
    pub params: Vec<RouteParam>,
    #[serde(default)]
    pub maintainers: Vec<String>,
    #[serde(default)]
    pub categories: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lang: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

/// A page of catalogue search results.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct RouteSearch {
    pub routes: Vec<RsshubRoute>,
    pub total: usize,
    /// (category, number of routes), most common first.
    pub categories: Vec<(String, usize)>,
}

/// Images and media handling.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(default, deny_unknown_fields)]
pub struct MediaSettings {
    /// Compute image dimensions for new entries (needed for stable gallery layouts).
    pub probe_dimensions: bool,
    /// Compute a blurhash placeholder for each entry's first image.
    pub blurhash: bool,
    /// Serve feed images through Lumen's proxy (hides your IP and referrer from
    /// image hosts, works around hotlink protection, caches on disk).
    pub proxy_images: bool,
    /// Disk cache size for proxied images, in MB. 0 disables caching.
    pub image_cache_mb: u64,
}

impl Default for MediaSettings {
    fn default() -> Self {
        Self {
            probe_dimensions: true,
            blurhash: true,
            proxy_images: true,
            image_cache_mb: 256,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum ThumbnailRatio {
    #[default]
    Square,
    Original,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum SubscriptionSort {
    /// Your own drag-and-drop order.
    #[default]
    Manual,
    NameAsc,
    NameDesc,
    UnreadDesc,
    UnreadAsc,
}

/// Reader UI preferences, stored server-side so every device shares them.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(default, deny_unknown_fields)]
pub struct UiSettings {
    // Timeline
    /// Remember the All / Unread toggle.
    pub unread_only: bool,
    pub group_by_date: bool,
    pub dim_read: bool,
    pub sort: SortOrder,
    pub show_thumbnails: bool,
    pub thumbnail_ratio: ThumbnailRatio,
    // Reading
    pub mark_read_on_open: bool,
    pub mark_read_on_scroll: bool,
    pub mark_read_on_hover: bool,
    /// Hover time before an entry counts as read, in ms.
    pub hover_delay_ms: u32,
    /// Keep (safely filtered) inline styles from feed HTML.
    pub render_inline_styles: bool,
    // Sidebar
    pub show_unread_counts: bool,
    /// With "Unread" on, hide subscriptions and folders that have nothing unread.
    pub hide_read_subscriptions: bool,
    pub subscription_sort: SubscriptionSort,
    /// Group feeds from the same website inside a folder.
    pub group_by_site: bool,
    pub sidebar_collapsed: bool,
    /// Which side the sidebar, toolbars and corner tools sit on.
    pub layout_side: LayoutSide,
    // Views & media
    /// View tabs in display order. Views missing from the list are appended.
    pub view_order: Vec<ViewType>,
    /// View tabs hidden from the switcher (Articles can't be hidden).
    pub hidden_views: Vec<ViewType>,
    /// Use the full width for the list in every view; entries open in a
    /// quick-look window. Pictures and Videos always work this way.
    pub wide_mode: bool,
    /// Show long social posts in full instead of clamping them.
    pub auto_expand_long_social: bool,
    /// Play video previews on hover and start players automatically.
    pub autoplay_video: bool,
    /// Videos view: list YouTube Shorts too (hidden by default).
    pub show_shorts: bool,
    /// Episode transcripts: the current line only, or the whole text.
    pub transcript_mode: TranscriptMode,
    /// Social and Pictures: mark items read once they have been on screen.
    pub mark_read_on_render: bool,
    /// Pictures view: masonry (`true`) or a square grid. Folders can override.
    pub pictures_masonry: bool,
    /// Pictures view: hide titles and captions.
    pub pictures_image_only: bool,
    /// Player volume, 0.0 – 1.0.
    pub player_volume: f64,
    /// Player speed (1.0 = normal).
    pub player_rate: f64,
    /// Spotlight: words or patterns highlighted in lists and articles, in
    /// priority order.
    pub spotlights: Vec<Spotlight>,
    /// Discover: language filter for the RSSHub catalogue (`all`, `en`, `zh`…).
    pub discover_language: String,

    // Appearance (M7)
    /// Accent colour: empty for Lumen's own, a preset name (`orange`, `blue`,
    /// `green`, `purple`, `pink`, `red`, `yellow`, `gray`) or `#rrggbb`.
    pub accent_color: String,
    /// Interface scale (0.85–1.3).
    pub ui_scale: f64,
    /// Interface font: empty for the system font, `serif`, `mono`, or a font name.
    pub ui_font: String,
    /// Article font: empty for Lumen's reading serif, `sans`, `mono`, or a font name.
    pub reader_font: String,
    /// Article text size in pixels.
    pub reader_font_size: u32,
    /// Article line height.
    pub reader_line_height: f64,
    /// Width of the article column; the title, images and text all follow it.
    pub reader_width: ReaderWidth,
    /// Article text colour: `default`, `high_contrast`, `soft` or `warm`.
    pub reader_text_color: String,
    /// Dates: empty for relative and local formats, or `ymd`, `dmy`, `mdy`.
    pub date_format: String,
    /// Turn off animations and smooth scrolling (the system setting is
    /// always honoured too).
    pub reduce_motion: bool,
    /// Hand cursor on everything clickable.
    pub pointer_cursor: bool,
    /// Dim the page behind dialogs.
    pub modal_overlay: bool,
    /// Your own CSS, applied to the whole app (articles are `.prose`).
    pub custom_css: String,
    /// Colour code blocks in articles.
    pub code_highlight: bool,
    /// Reader toolbar buttons to hide (still in the palette and shortcuts).
    pub toolbar_hidden: Vec<String>,
    /// Hide the reader's header while scrolling down.
    pub auto_hide_reader_header: bool,
    /// Ask before opening links to other sites, except trusted ones.
    pub external_link_warning: bool,
    pub trusted_domains: Vec<String>,
    /// Desktop app: unread count on the dock icon.
    pub dock_badge: bool,
    /// UI language (`en`, `zh-CN`, `ja`); empty follows the browser.
    pub language: String,
    /// The first-run tour has been shown.
    pub onboarded: bool,
    /// The last version whose “What's new” was shown.
    pub seen_version: String,
}

/// One Spotlight highlight rule.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(default)]
pub struct Spotlight {
    pub enabled: bool,
    pub pattern: String,
    /// Treat `pattern` as a regular expression (JavaScript syntax).
    pub regex: bool,
    pub case_sensitive: bool,
    /// CSS colour, e.g. `#f59e0b`.
    pub color: String,
}

impl Default for Spotlight {
    fn default() -> Self {
        Spotlight {
            enabled: true,
            pattern: String::new(),
            regex: false,
            case_sensitive: false,
            color: "#f59e0b".into(),
        }
    }
}

impl UiSettings {
    /// Visible view tabs in display order.
    pub fn visible_views(&self) -> Vec<ViewType> {
        let mut out: Vec<ViewType> = vec![ViewType::Articles];
        for v in self.view_order.iter().chain(ViewType::ALL.iter()) {
            if !out.contains(v) && !self.hidden_views.contains(v) {
                out.push(*v);
            }
        }
        out
    }
    /// All views in display order (visible and hidden).
    pub fn ordered_views(&self) -> Vec<ViewType> {
        let mut out: Vec<ViewType> = vec![ViewType::Articles];
        for v in self.view_order.iter().chain(ViewType::ALL.iter()) {
            if !out.contains(v) {
                out.push(*v);
            }
        }
        out
    }
}

impl Default for UiSettings {
    fn default() -> Self {
        Self {
            unread_only: false,
            group_by_date: false,
            dim_read: true,
            sort: SortOrder::Newest,
            show_thumbnails: true,
            thumbnail_ratio: ThumbnailRatio::Square,
            mark_read_on_open: true,
            mark_read_on_scroll: false,
            mark_read_on_hover: false,
            hover_delay_ms: 600,
            render_inline_styles: true,
            show_unread_counts: true,
            hide_read_subscriptions: false,
            subscription_sort: SubscriptionSort::Manual,
            group_by_site: false,
            sidebar_collapsed: false,
            layout_side: LayoutSide::Right,
            view_order: vec![],
            hidden_views: vec![],
            wide_mode: false,
            auto_expand_long_social: false,
            autoplay_video: true,
            show_shorts: false,
            transcript_mode: TranscriptMode::Line,
            mark_read_on_render: false,
            pictures_masonry: true,
            pictures_image_only: false,
            player_volume: 1.0,
            player_rate: 1.0,
            spotlights: vec![],
            discover_language: "all".into(),
            accent_color: String::new(),
            ui_scale: 1.0,
            ui_font: String::new(),
            reader_font: String::new(),
            reader_font_size: 18,
            reader_line_height: 1.68,
            reader_width: ReaderWidth::Standard,
            reader_text_color: "default".into(),
            date_format: String::new(),
            reduce_motion: false,
            pointer_cursor: false,
            modal_overlay: true,
            custom_css: String::new(),
            code_highlight: true,
            toolbar_hidden: vec![],
            auto_hide_reader_header: false,
            external_link_warning: false,
            trusted_domains: vec![],
            dock_badge: true,
            language: String::new(),
            onboarded: false,
            seen_version: String::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn patch_serialisation_distinguishes_absent_and_null() {
        let p = FolderPatch {
            parent_id: Some(None),
            name: Some("x".into()),
            ..Default::default()
        };
        let json = serde_json::to_string(&p).unwrap();
        assert_eq!(json, r#"{"name":"x","parent_id":null}"#);
        let back: FolderPatch = serde_json::from_str(&json).unwrap();
        assert_eq!(back.parent_id, Some(None));
        let absent: FolderPatch = serde_json::from_str(r#"{"name":"x"}"#).unwrap();
        assert_eq!(absent.parent_id, None);
    }

    #[test]
    fn entry_query_string() {
        let q = EntryQuery {
            folder_id: Some(3),
            filter: Filter::Unread,
            cursor: Some("1_2".into()),
            ..Default::default()
        };
        assert_eq!(
            q.to_query_string(),
            "folder_id=3&filter=unread&sort=newest&cursor=1_2"
        );
        assert_eq!(encode_component("a b/é"), "a%20b%2F%C3%A9");
        for s in ["a b/é", "", "100% & “quotes” 🦀"] {
            assert_eq!(decode_component(&encode_component(s)).as_deref(), Some(s));
        }
        assert_eq!(
            decode_component("caf%c3%a9.mp3").as_deref(),
            Some("café.mp3")
        );
        for bad in ["%", "%2", "%zz", "%+1", "%C3"] {
            assert_eq!(decode_component(bad), None, "{bad}");
        }
        let shorts = EntryQuery {
            view: Some(ViewType::Videos),
            hide_shorts: true,
            ..Default::default()
        };
        assert!(shorts.to_query_string().ends_with("&hide_shorts=true"));
    }

    #[test]
    fn short_videos() {
        let video = |w, h, d| Media {
            kind: MediaKind::Video,
            url: "https://example.com/v.mp4".into(),
            mime: None,
            width: Some(w),
            height: Some(h),
            preview_url: None,
            duration_secs: d,
            blurhash: None,
        };
        assert!(is_short_video(
            Some("https://www.youtube.com/shorts/abc123"),
            &[]
        ));
        assert!(is_short_video(Some("https://YouTube.com/Shorts/abc"), &[]));
        // YouTube feeds claim 640×390 for everything; the address decides.
        assert!(!is_short_video(
            Some("https://www.youtube.com/watch?v=abc"),
            &[video(640, 390, None)]
        ));
        // Elsewhere: vertical and at most three minutes.
        assert!(is_short_video(None, &[video(1080, 1920, Some(45))]));
        assert!(!is_short_video(None, &[video(1080, 1920, Some(600))]));
        assert!(!is_short_video(None, &[video(1080, 1920, None)]));
        assert!(!is_short_video(None, &[video(1920, 1080, Some(30))]));
    }

    #[test]
    fn new_ui_settings_default_and_old_settings_still_load() {
        let d = UiSettings::default();
        assert_eq!(d.layout_side, LayoutSide::Right);
        assert!(!d.show_shorts);
        assert_eq!(d.transcript_mode, TranscriptMode::Line);
        assert_eq!(d.reader_width, ReaderWidth::Standard);
        // Settings saved before these fields existed still parse.
        let old: UiSettings = serde_json::from_str(r#"{"wide_mode":true}"#).unwrap();
        assert!(old.wide_mode);
        assert_eq!(old.layout_side, LayoutSide::Right);
        assert_eq!(old.reader_width, ReaderWidth::Standard);
        let left: UiSettings =
            serde_json::from_str(r#"{"layout_side":"left","transcript_mode":"full"}"#).unwrap();
        assert_eq!(left.layout_side, LayoutSide::Left);
        assert_eq!(left.transcript_mode, TranscriptMode::Full);
        let wider: UiSettings = serde_json::from_str(r#"{"reader_width":"wider"}"#).unwrap();
        assert_eq!(wider.reader_width, ReaderWidth::Wider);
    }
}
