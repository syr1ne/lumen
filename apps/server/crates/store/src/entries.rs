//! Entries (shared per feed) and each user's read / starred / read-later
//! state.
//!
//! A user can see an entry when they subscribe to its feed, or when they
//! starred it, saved it for later or highlighted it (so saved items survive
//! unsubscribing).

use std::collections::{HashMap, HashSet};

use chrono::{DateTime, Utc};
use serde::Serialize;
use sqlx::{PgConnection, Postgres, QueryBuilder};

use crate::{HiddenFeeds, Store, StoreResult};

/// An item to insert, already parsed and sanitised by `lumen-core`.
#[derive(Debug, Clone, Default)]
pub struct NewEntry {
    pub guid: String,
    /// A hash of the URL and title (of the guid for an item without a
    /// link), used to skip items whose guid changed.
    pub dedupe_hash: String,
    pub url: Option<String>,
    pub title: Option<String>,
    pub author: Option<String>,
    pub summary: Option<String>,
    pub content_html: Option<String>,
    pub published_at: Option<DateTime<Utc>>,
    pub media: serde_json::Value,
    pub attachments: serde_json::Value,
    pub categories: Vec<String>,
    pub author_url: Option<String>,
    pub author_avatar: Option<String>,
    pub language: Option<String>,
    pub extra_links: serde_json::Value,
}

/// An entry as listed in the timeline, with the user's state.
#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct EntrySummary {
    pub id: i64,
    pub feed_id: i64,
    /// The user's subscription to the feed; `None` for a saved entry from a
    /// feed they no longer follow.
    pub subscription_id: Option<i64>,
    pub feed_title: String,
    pub url: Option<String>,
    pub title: Option<String>,
    pub author: Option<String>,
    pub author_url: Option<String>,
    pub author_avatar: Option<String>,
    pub summary: Option<String>,
    /// The content, only for subscriptions shown in the Social view (posts
    /// are read in the list there) and, in lists, only when asked for
    /// (`inline_html`); otherwise absent.
    pub inline_html: Option<String>,
    pub published_at: Option<DateTime<Utc>>,
    /// Timeline position; also the pagination cursor with `id`.
    pub sort_at: DateTime<Utc>,
    #[cfg_attr(feature = "openapi", schema(value_type = Vec<Object>))]
    pub media: serde_json::Value,
    pub read_at: Option<DateTime<Utc>>,
    pub starred_at: Option<DateTime<Utc>>,
    pub read_later_at: Option<DateTime<Utc>>,
}

/// How the reader opens an entry when one of the user's rules asks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum OpenMode {
    /// The article fetched from the website (full text).
    FullText,
    /// The website itself.
    Website,
}

/// A full entry for the reader.
#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Entry {
    #[sqlx(flatten)]
    #[serde(flatten)]
    pub summary: EntrySummary,
    pub content_html: Option<String>,
    /// The article extracted from the original page (full text), if fetched.
    pub content_full: Option<String>,
    #[cfg_attr(feature = "openapi", schema(value_type = Vec<Object>))]
    pub attachments: serde_json::Value,
    #[cfg_attr(feature = "openapi", schema(value_type = Vec<Object>))]
    pub extra_links: serde_json::Value,
    pub categories: Vec<String>,
    pub language: Option<String>,
    /// When a rule (or the user) hid it: hidden entries are left out of the
    /// user's lists and unread counts but still open by id.
    pub hidden_at: Option<DateTime<Utc>>,
    /// Set when one of the user's rules asks to open it in full text or on
    /// its website; the API fills it in when serving the entry.
    #[sqlx(skip)]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub open_mode: Option<OpenMode>,
}

/// Timeline filters. Everything is optional; the default lists every
/// subscribed entry, newest first.
#[derive(Debug, Clone, Default)]
pub struct EntryQuery {
    pub feed_id: Option<i64>,
    /// A folder and all of its subfolders.
    pub folder_id: Option<i64>,
    pub view_type: Option<i16>,
    pub unread_only: bool,
    pub starred_only: bool,
    pub read_later_only: bool,
    /// Full-text search within the list above (see [`search_text`] for how
    /// the input is cleaned). Results keep timeline order, so `before` still
    /// pages through them.
    pub search: Option<String>,
    /// Oldest first instead of newest first (ignored in [`history`]).
    ///
    /// [`history`]: EntryQuery::history
    pub oldest_first: bool,
    /// History: only entries the user has read, most recently read first.
    /// The cursor is then `(read_at, id)`.
    pub history: bool,
    /// Keyset cursor: only entries strictly past this key in list order.
    /// The key is `(sort_at, id)` (`(read_at, id)` in history); past means
    /// older when newest first, newer when oldest first.
    pub before: Option<(DateTime<Utc>, i64)>,
    pub limit: i64,
    /// Hidden feeds' entries: left out (the default), or only those (the
    /// Hidden tab).
    pub hidden: HiddenFeeds,
    /// Only entries with a picture to show: the Pictures layout.
    pub with_pictures: bool,
    /// Only entries with a video or a GIF: the Videos grid.
    pub with_videos: bool,
    /// Leave out YouTube Shorts (the Videos grid, unless asked for them).
    pub no_shorts: bool,
    /// Fill in `inline_html` (Social-view rows' content), for a list that
    /// shows posts whole; otherwise it is left out.
    pub inline_html: bool,
}

/// Which state flags to change; `None` leaves a flag as it is.
#[derive(Debug, Clone, Copy, Default)]
pub struct EntryStatePatch {
    pub read: Option<bool>,
    pub starred: Option<bool>,
    pub read_later: Option<bool>,
}

/// Candidates for the rules engine (a rule's preview, "run on existing"),
/// newest first. Like the timeline, only subscribed feeds and never hidden
/// entries.
#[derive(Debug, Clone, Default)]
pub struct ScanQuery {
    pub feed_id: Option<i64>,
    /// A folder and all of its subfolders.
    pub folder_id: Option<i64>,
    /// Keyset cursor, as in [`EntryQuery::before`].
    pub before: Option<(DateTime<Utc>, i64)>,
    pub limit: i64,
    /// Load `content_html` (only when a condition looks at the content;
    /// otherwise it comes back `None`).
    pub with_content: bool,
    /// Hidden feeds' entries (left out unless the session unlocked them).
    pub hidden: HiddenFeeds,
}

/// An entry's shared data, as the rules engine sees it.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct RuleEntry {
    pub id: i64,
    pub feed_id: i64,
    pub title: Option<String>,
    pub url: Option<String>,
    pub author: Option<String>,
    pub summary: Option<String>,
    pub content_html: Option<String>,
    pub media: serde_json::Value,
    pub attachments: serde_json::Value,
    pub categories: Vec<String>,
}

/// State changes rules make to one entry for one user. Flags only ever set
/// state (a rule never marks unread or unstars).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RuleEffect {
    pub entry_id: i64,
    pub read: bool,
    pub star: bool,
    pub read_later: bool,
    pub hide: bool,
}

/// What "mark all as read" covers.
#[derive(Debug, Clone)]
pub enum MarkReadScope {
    All,
    Feed(i64),
    /// Several feeds at once (the feed manager's bulk "mark read").
    Feeds(Vec<i64>),
    Folder(i64),
    View(i16),
}

/// Limits on "mark all as read" within its scope. Bounds are timeline keys
/// `(sort_at, id)`, the order the timeline and its cursor use, so "mark
/// above / below" covers exactly what the list shows above or below an entry.
#[derive(Debug, Clone, Copy, Default)]
pub struct MarkReadBounds {
    /// Only entries stored up to this time (default now). Older clients'
    /// bound; [`MarkReadBounds::stored_up_to`] is exact.
    pub until: Option<DateTime<Utc>>,
    /// Only entries a list loaded with this mark could show: those stored
    /// by refreshes that committed before it loaded (see
    /// [`Store::entries_with_mark`]).
    pub stored_up_to: Option<i64>,
    /// Only entries strictly older than this key.
    pub older_than: Option<(DateTime<Utc>, i64)>,
    /// Only entries strictly newer than this key.
    pub newer_than: Option<(DateTime<Utc>, i64)>,
}

/// `AND (e.sort_at, e.id) < (…)` (or `>`): the keyset comparison for a
/// cursor or a bound.
fn push_key_bound(
    qb: &mut QueryBuilder<Postgres>,
    column: &str,
    op: &str,
    key: (DateTime<Utc>, i64),
) {
    qb.push(" AND (")
        .push(column)
        .push(", e.id) ")
        .push(op)
        .push(" (")
        .push_bind(key.0)
        .push(", ")
        .push_bind(key.1)
        .push(")");
}

/// Longest search text used, in characters; longer input is cut.
pub const MAX_SEARCH_CHARS: usize = 200;
/// Most terms the substring fallback checks.
const MAX_FALLBACK_TERMS: usize = 10;

/// Cleans user search input: trimmed, cut to [`MAX_SEARCH_CHARS`]; `None`
/// when nothing is left, which means "no search".
pub fn search_text(input: &str) -> Option<String> {
    let trimmed = input.trim();
    let cut = match trimmed.char_indices().nth(MAX_SEARCH_CHARS) {
        Some((at, _)) => trimmed[..at].trim_end(),
        None => trimmed,
    };
    (!cut.is_empty()).then(|| cut.to_owned())
}

/// Chinese, Japanese and Korean scripts, which the `simple` text search
/// parser can't split into words (a run of CJK text is a single token).
fn is_cjk(c: char) -> bool {
    matches!(c,
        '\u{1100}'..='\u{11FF}'     // Hangul Jamo
        | '\u{3040}'..='\u{30FF}'   // Hiragana, Katakana
        | '\u{3130}'..='\u{318F}'   // Hangul compatibility Jamo
        | '\u{31F0}'..='\u{31FF}'   // Katakana phonetic extensions
        | '\u{3400}'..='\u{4DBF}'   // CJK Extension A
        | '\u{4E00}'..='\u{9FFF}'   // CJK Unified Ideographs
        | '\u{AC00}'..='\u{D7AF}'   // Hangul syllables
        | '\u{F900}'..='\u{FAFF}'   // CJK compatibility ideographs
        | '\u{FF66}'..='\u{FF9F}'   // Half-width Katakana
        | '\u{20000}'..='\u{3134F}' // CJK Extensions B to H
    )
}

/// `%term%` for ILIKE, with the pattern characters escaped.
pub(crate) fn like_pattern(term: &str) -> String {
    let mut out = String::with_capacity(term.len() + 2);
    out.push('%');
    for c in term.chars() {
        if matches!(c, '%' | '_' | '\\') {
            out.push('\\');
        }
        out.push(c);
    }
    out.push('%');
    out
}

/// How a search matches, decided from the cleaned text.
///
/// * Words: `search_vector @@ websearch_to_tsquery('simple', text)`, so
///   whole words (any case), `"quoted phrases"`, `or` and `-excluded` work as
///   on web search engines. No prefixes: "rus" doesn't find "rust".
/// * Substrings, when the text contains CJK (or has no letters or digits, so
///   the parser would find no words): every term (split on whitespace,
///   quotes dropped, `or` ignored) must appear in the title or summary,
///   case-insensitively. An entry matches if either way matches, and then
///   only if no `-term` appears in its title or summary (so `苹果 -手机`
///   leaves out a word match whose text holds 手机 inside a longer run). Substring matching is limited to title and summary: those
///   have trigram indexes, while indexing whole articles would cost several
///   times their size (see migration 0003).
#[derive(Debug, PartialEq, Eq)]
struct SearchPlan {
    /// Text for `websearch_to_tsquery`, if the word match applies.
    words: Option<String>,
    /// ILIKE patterns that must match, and that must not.
    include: Vec<String>,
    exclude: Vec<String>,
}

impl SearchPlan {
    fn new(text: &str) -> Self {
        let has_words = text.chars().any(char::is_alphanumeric);
        let mut plan = SearchPlan {
            words: has_words.then(|| text.to_owned()),
            include: Vec::new(),
            exclude: Vec::new(),
        };
        if has_words && !text.chars().any(is_cjk) {
            return plan;
        }
        for raw in text.split_whitespace().take(MAX_FALLBACK_TERMS) {
            let term: String = raw.chars().filter(|&c| c != '"').collect();
            if term.eq_ignore_ascii_case("or") {
                continue;
            }
            match term.strip_prefix('-') {
                Some(rest) if !rest.is_empty() => plan.exclude.push(like_pattern(rest)),
                _ if !term.is_empty() => plan.include.push(like_pattern(&term)),
                _ => {}
            }
        }
        plan
    }

    /// `AND (…)` restricting `e` to matches. The `-term`s apply to either
    /// way of matching: a word match whose title or summary contains an
    /// excluded term (inside a longer CJK token) doesn't count either.
    fn push(&self, qb: &mut QueryBuilder<Postgres>) {
        qb.push(" AND (");
        let mut any = false;
        if let Some(words) = &self.words {
            qb.push("e.search_vector @@ websearch_to_tsquery('simple', ")
                .push_bind(words.clone())
                .push(")");
            any = true;
        }
        if !self.include.is_empty() {
            if any {
                qb.push(" OR ");
            }
            qb.push("(TRUE");
            for pattern in &self.include {
                qb.push(" AND (e.title ILIKE ")
                    .push_bind(pattern.clone())
                    .push(" OR e.summary ILIKE ")
                    .push_bind(pattern.clone())
                    .push(")");
            }
            qb.push(")");
            any = true;
        }
        if !any {
            qb.push("FALSE");
        }
        qb.push(")");
        for pattern in &self.exclude {
            qb.push(" AND NOT COALESCE(e.title ILIKE ")
                .push_bind(pattern.clone())
                .push(" OR e.summary ILIKE ")
                .push_bind(pattern.clone())
                .push(", FALSE)");
        }
    }
}

/// The columns of an [`EntrySummary`]. Without `inline`, `inline_html`
/// comes back NULL, so lists that don't show posts whole never read the
/// content (a Social post's HTML can be most of a row).
fn push_summary_columns(qb: &mut QueryBuilder<Postgres>, inline: bool) {
    qb.push(
        "e.id, e.feed_id, s.id AS subscription_id,
    COALESCE(NULLIF(s.custom_title, ''), NULLIF(f.title, ''), f.url) AS feed_title,
    e.url, e.title, e.author, e.author_url, e.author_avatar, e.summary, ",
    )
    .push(if inline {
        "CASE WHEN s.view_type = 1 THEN e.content_html END"
    } else {
        "NULL::TEXT"
    })
    .push(
        " AS inline_html, e.published_at, e.sort_at, e.media,
    st.read_at, st.starred_at, st.read_later_at",
    );
}

/// The columns an [`Entry`] has beyond its summary, in one place so every
/// query that builds one stays in step. Without `content`, the HTML columns
/// come back NULL (scans that only need titles and metadata).
fn detail_columns(content: bool) -> &'static str {
    if content {
        ", e.content_html, e.content_full, e.attachments, e.extra_links, e.categories,
         e.language, st.hidden_at"
    } else {
        ", NULL::TEXT AS content_html, NULL::TEXT AS content_full, e.attachments,
         e.extra_links, e.categories, e.language, st.hidden_at"
    }
}

/// Entries reachable by user `$1` joined with feed, subscription and state.
/// `inner` restricts to subscribed feeds, which lets the planner start from
/// the user's subscriptions.
fn from_visible(qb: &mut QueryBuilder<Postgres>, user_id: i64, subscribed_only: bool) {
    let join = if subscribed_only { "JOIN" } else { "LEFT JOIN" };
    qb.push(" FROM entries e JOIN feeds f ON f.id = e.feed_id ")
        .push(join)
        .push(" subscriptions s ON s.feed_id = e.feed_id AND s.user_id = ")
        .push_bind(user_id)
        .push(" LEFT JOIN entry_states st ON st.entry_id = e.id AND st.user_id = ")
        .push_bind(user_id)
        .push(
            " WHERE (s.id IS NOT NULL OR st.starred_at IS NOT NULL OR st.read_later_at IS NOT NULL",
        )
        .push(" OR EXISTS (SELECT 1 FROM highlights h WHERE h.entry_id = e.id AND h.user_id = ")
        .push_bind(user_id)
        .push("))");
}

/// SQL: entry `e` has a picture to show, an image or anything with a
/// preview (a video's poster). The same test as the web's `thumbnailOf`, so
/// the Pictures layout lists only entries it can draw. A JSON path rather
/// than `jsonb_array_elements`: as cheap per row, but the planner's estimate
/// for the latter pushed the library query over the JIT threshold (250 ms
/// instead of 70). A macro so that constant queries can `concat!` it.
macro_rules! has_picture {
    () => {
        r#"(jsonb_typeof(e.media) = 'array' AND e.media @? '$[*] ? (@.url.type() == "string"
             && (@.kind == "image" || (@.preview_url.type() == "string" && @.preview_url != "")))')"#
    };
}
pub(crate) use has_picture;

const HAS_PICTURE: &str = has_picture!();

/// SQL: entry `e` has something the Videos grid plays: a video item, a GIF
/// (by MIME type or a `.gif` / `.gifv` address), or a YouTube, Vimeo or
/// Bilibili link as its address or a media item's. A little wider than the
/// web's `hasVideoOrGif` (it doesn't check video ids or file types), which
/// still has the last word on what the grid draws; this keeps a feed's
/// articles from filling the pages it loads (lu-21i).
const HAS_VIDEO: &str = r#"(e.url ~* '^https?://([^/?#]*\.)?(youtube\.com|youtube-nocookie\.com|youtu\.be|vimeo\.com|bilibili\.com)([/?#:]|$)'
     OR (jsonb_typeof(e.media) = 'array' AND e.media @? '$[*] ? (@.url.type() == "string"
         && (@.kind == "video" || @.mime like_regex "^image/gif" flag "i"
             || @.url like_regex "\\.gifv?([?#]|$)" flag "i"
             || @.url like_regex "^https?://([^/?#]*\\.)?(youtube\\.com|youtube-nocookie\\.com|youtu\\.be|vimeo\\.com|bilibili\\.com)([/?#:]|$)" flag "i"))'))"#;

/// SQL: entry `e` is a YouTube Short (the web's `isShort`).
const IS_SHORT: &str = r"(e.url ~ 'youtube\.com/shorts/')";

/// The entry is one `user_id` can see: a subscribed feed's, or saved, or
/// highlighted.
pub(crate) const VISIBLE_TO_USER_1: &str = "(EXISTS (SELECT 1 FROM subscriptions s
                  WHERE s.feed_id = e.feed_id AND s.user_id = $1)
         OR EXISTS (SELECT 1 FROM entry_states x
                    WHERE x.entry_id = e.id AND x.user_id = $1
                      AND (x.starred_at IS NOT NULL OR x.read_later_at IS NOT NULL))
         OR EXISTS (SELECT 1 FROM highlights h WHERE h.entry_id = e.id AND h.user_id = $1))";

/// The query behind [`Store::entries`].
fn entries_query(user_id: i64, q: &EntryQuery) -> QueryBuilder<Postgres> {
    let saved = q.starred_only || q.read_later_only;
    let mut qb = QueryBuilder::new("SELECT ");
    push_summary_columns(&mut qb, q.inline_html);
    from_visible(&mut qb, user_id, !saved);
    qb.push(" AND st.hidden_at IS NULL");
    if let Some(feed_id) = q.feed_id {
        qb.push(" AND e.feed_id = ").push_bind(feed_id);
    }
    if let Some(folder_id) = q.folder_id {
        push_folder_filter(&mut qb, user_id, folder_id);
    }
    if let Some(view) = q.view_type {
        qb.push(" AND s.view_type = ").push_bind(view);
    }
    q.hidden.push(&mut qb, user_id);
    if q.history {
        qb.push(" AND st.read_at IS NOT NULL");
    } else if q.unread_only {
        // Not `st.read_at IS NULL`: most state rows are read ones, so
        // the planner takes that as matching almost nothing and picks a
        // plan that reads the whole library (5 s instead of 4 ms on
        // 200,000 entries, docs/PERFORMANCE.md). An anti-join is
        // estimated right.
        qb.push(" AND NOT EXISTS (SELECT 1 FROM entry_states r WHERE r.entry_id = e.id AND r.user_id = ")
            .push_bind(user_id)
            .push(" AND r.read_at IS NOT NULL)");
    }
    if q.starred_only {
        qb.push(" AND st.starred_at IS NOT NULL");
    }
    if q.read_later_only {
        qb.push(" AND st.read_later_at IS NOT NULL");
    }
    if q.with_pictures {
        qb.push(" AND ").push(HAS_PICTURE);
    }
    if q.with_videos {
        qb.push(" AND ").push(HAS_VIDEO);
    }
    if q.no_shorts {
        qb.push(" AND NOT COALESCE(")
            .push(IS_SHORT)
            .push(", FALSE)");
    }
    if let Some(text) = q.search.as_deref().and_then(search_text) {
        SearchPlan::new(&text).push(&mut qb);
    }
    let (column, oldest) = if q.history {
        ("st.read_at", false)
    } else {
        ("e.sort_at", q.oldest_first)
    };
    push_order(&mut qb, column, oldest, q.before);
    qb.push(" LIMIT ").push_bind(q.limit.clamp(1, 500));
    qb
}

/// Stamps entries this transaction inserted with the next number from
/// `entry_seq` (migration 0021). Its last step before committing: the row
/// lock on `entry_seq` is held until then, so the numbers follow the order
/// refreshes commit in, not the order they began.
pub(crate) async fn stamp_stored(conn: &mut PgConnection, ids: &[i64]) -> StoreResult<i64> {
    Ok(sqlx::query_scalar(
        "WITH seq AS (UPDATE entry_seq SET last = last + 1 RETURNING last),
              stamped AS (UPDATE entries SET stored_seq = seq.last FROM seq WHERE id = ANY($1))
         SELECT last FROM seq",
    )
    .bind(ids)
    .fetch_one(conn)
    .await?)
}

/// `AND s.folder_id IN (folder and descendants, owned by the user)`.
fn push_folder_filter(qb: &mut QueryBuilder<Postgres>, user_id: i64, folder_id: i64) {
    qb.push(
        " AND s.folder_id IN (WITH RECURSIVE sub(id) AS (SELECT id FROM folders WHERE id = ",
    )
    .push_bind(folder_id)
    .push(" AND user_id = ")
    .push_bind(user_id)
    .push(" UNION SELECT c.id FROM folders c JOIN sub ON c.parent_id = sub.id) SELECT id FROM sub)");
}

impl Store {
    /// Stores a feed's items. New guids are inserted, unless another item
    /// already has the same dedupe hash (the feed rewrote its guids). Known
    /// guids are updated when their text, media or author changed, keeping
    /// their timeline position. Returns the ids that were inserted, in feed
    /// order.
    ///
    /// An item retention deleted (a tombstone with its guid or hash, see
    /// [`crate::retention`]) isn't stored again while the feed lists it.
    ///
    /// Most of a fetch is items stored before and unchanged (or retired):
    /// one query finds them first and they are skipped, so a refresh writes
    /// (and locks) only new and changed rows. Skipping them changes nothing,
    /// as the upsert below would leave them alone too.
    pub async fn insert_entries(
        &self,
        feed_id: i64,
        entries: &[NewEntry],
    ) -> StoreResult<Vec<i64>> {
        Ok(self.store_entries(feed_id, entries).await?.0)
    }

    /// [`Store::insert_entries`], also returning the number the new entries
    /// were stamped with (`stored_seq`, migration 0021); `None` when none
    /// were new. A list that loaded with a lower mark doesn't show them.
    pub async fn store_entries(
        &self,
        feed_id: i64,
        entries: &[NewEntry],
    ) -> StoreResult<(Vec<i64>, Option<i64>)> {
        self.begin_insert_entries(feed_id, entries)
            .await?
            .commit()
            .await
    }

    /// [`Store::store_entries`], left uncommitted: what is written through
    /// the batch commits together with the entries.
    pub async fn begin_insert_entries(
        &self,
        feed_id: i64,
        entries: &[NewEntry],
    ) -> StoreResult<EntryBatch> {
        let skip = self.entries_to_skip(feed_id, entries).await?;
        self.keep_listed_tombstones(feed_id, entries).await?;
        let mut batch = EntryBatch {
            pool: self.pool.clone(),
            tx: None,
            ids: Vec::new(),
        };
        if skip.len() == entries.len() {
            return Ok(batch);
        }
        let tx = batch.tx().await?;
        let mut inserted = Vec::new();
        for (i, entry) in entries.iter().enumerate() {
            if skip.contains(&i) {
                continue;
            }
            let row: Option<(i64, bool)> = sqlx::query_as(
                "INSERT INTO entries AS e (feed_id, guid, dedupe_hash, url, title, author, summary,
                                      content_html, published_at, sort_at, media, attachments,
                                      categories, author_url, author_avatar, language, extra_links)
                 SELECT $1, $2, $3, $4, $5, $6, $7, $8, $9,
                        LEAST(COALESCE($9, now()), now()), $10, $11, $12, $13, $14, $15, $16
                 WHERE NOT EXISTS (SELECT 1 FROM entries
                                   WHERE feed_id = $1 AND dedupe_hash = $3 AND guid <> $2)
                   AND NOT (EXISTS (SELECT 1 FROM entry_tombstones
                                    WHERE feed_id = $1 AND (guid = $2 OR dedupe_hash = $3))
                            AND NOT EXISTS (SELECT 1 FROM entries
                                            WHERE feed_id = $1 AND guid = $2))
                 ON CONFLICT (feed_id, guid) DO UPDATE SET
                    url = EXCLUDED.url, title = EXCLUDED.title, author = EXCLUDED.author,
                    summary = EXCLUDED.summary, content_html = EXCLUDED.content_html,
                    media = EXCLUDED.media, attachments = EXCLUDED.attachments,
                    categories = EXCLUDED.categories, author_url = EXCLUDED.author_url,
                    author_avatar = EXCLUDED.author_avatar, language = EXCLUDED.language,
                    extra_links = EXCLUDED.extra_links, dedupe_hash = EXCLUDED.dedupe_hash
                 WHERE (e.url, e.title, e.author, e.summary, e.content_html, e.media,
                        e.attachments, e.author_avatar)
                       IS DISTINCT FROM
                       (EXCLUDED.url, EXCLUDED.title, EXCLUDED.author, EXCLUDED.summary,
                        EXCLUDED.content_html, EXCLUDED.media, EXCLUDED.attachments,
                        EXCLUDED.author_avatar)
                 RETURNING id, (xmax = 0) AS inserted",
            )
            .bind(feed_id)
            .bind(&entry.guid)
            .bind(&entry.dedupe_hash)
            .bind(&entry.url)
            .bind(&entry.title)
            .bind(&entry.author)
            .bind(&entry.summary)
            .bind(&entry.content_html)
            .bind(entry.published_at)
            .bind(json_or_empty(&entry.media))
            .bind(json_or_empty(&entry.attachments))
            .bind(&entry.categories)
            .bind(&entry.author_url)
            .bind(&entry.author_avatar)
            .bind(&entry.language)
            .bind(json_or_empty(&entry.extra_links))
            .fetch_optional(&mut *tx)
            .await?;
            if let Some((id, true)) = row {
                inserted.push(id);
            }
        }
        batch.ids = inserted;
        Ok(batch)
    }

    /// Indexes of `entries` that storing would leave alone: stored with the
    /// same guid and the same text, media and author (the columns
    /// [`Store::insert_entries`] compares), or not stored and retired (a
    /// tombstone with their guid or hash). An item whose guid comes twice in
    /// the batch is never skipped: an earlier copy may rewrite the row
    /// before it.
    async fn entries_to_skip(
        &self,
        feed_id: i64,
        entries: &[NewEntry],
    ) -> StoreResult<HashSet<usize>> {
        if entries.is_empty() {
            return Ok(HashSet::new());
        }
        let mut copies: HashMap<&str, u32> = HashMap::new();
        for e in entries {
            *copies.entry(e.guid.as_str()).or_default() += 1;
        }
        let col = |f: fn(&NewEntry) -> &Option<String>| -> Vec<Option<&str>> {
            entries.iter().map(|e| f(e).as_deref()).collect()
        };
        let json = |f: fn(&NewEntry) -> &serde_json::Value| -> Vec<serde_json::Value> {
            entries.iter().map(|e| json_or_empty(f(e))).collect()
        };
        let same: Vec<i64> = sqlx::query_scalar(
            "SELECT t.n - 1 FROM unnest($2::text[], $3::text[], $4::text[], $5::text[],
                                        $6::text[], $7::text[], $8::jsonb[], $9::jsonb[],
                                        $10::text[], $11::text[])
                 WITH ORDINALITY AS t(guid, url, title, author, summary, content_html, media,
                                      attachments, author_avatar, dedupe_hash, n)
             LEFT JOIN entries e ON e.feed_id = $1 AND e.guid = t.guid
             WHERE CASE WHEN e.id IS NOT NULL THEN
                     (e.url, e.title, e.author, e.summary, e.content_html, e.media,
                      e.attachments, e.author_avatar)
                     IS NOT DISTINCT FROM
                     (t.url, t.title, t.author, t.summary, t.content_html, t.media,
                      t.attachments, t.author_avatar)
                   ELSE EXISTS (SELECT 1 FROM entry_tombstones x WHERE x.feed_id = $1
                                  AND (x.guid = t.guid OR x.dedupe_hash = t.dedupe_hash))
                   END",
        )
        .bind(feed_id)
        .bind(entries.iter().map(|e| e.guid.as_str()).collect::<Vec<_>>())
        .bind(col(|e| &e.url))
        .bind(col(|e| &e.title))
        .bind(col(|e| &e.author))
        .bind(col(|e| &e.summary))
        .bind(col(|e| &e.content_html))
        .bind(json(|e| &e.media))
        .bind(json(|e| &e.attachments))
        .bind(col(|e| &e.author_avatar))
        .bind(
            entries
                .iter()
                .map(|e| e.dedupe_hash.as_str())
                .collect::<Vec<_>>(),
        )
        .fetch_all(&self.pool)
        .await?;
        Ok(same
            .into_iter()
            .filter_map(|i| usize::try_from(i).ok())
            .filter(|&i| copies[entries[i].guid.as_str()] == 1)
            .collect())
    }

    /// Stores the article extracted from an entry's page (full text).
    pub async fn set_full_content(&self, entry_id: i64, html: &str) -> StoreResult<()> {
        crate::expect_one(
            sqlx::query(
                "UPDATE entries SET content_full = $2, content_full_at = now() WHERE id = $1",
            )
            .bind(entry_id)
            .bind(html)
            .execute(&self.pool)
            .await?,
        )
    }

    /// An entry's link and whether its full text is already stored (for
    /// fetching it in the background); `None` when the entry is gone.
    pub async fn entry_link(&self, entry_id: i64) -> StoreResult<Option<(Option<String>, bool)>> {
        Ok(
            sqlx::query_as("SELECT url, content_full IS NOT NULL FROM entries WHERE id = $1")
                .bind(entry_id)
                .fetch_optional(&self.pool)
                .await?,
        )
    }

    /// The user's timeline, newest first (or oldest first); in history, the
    /// entries they read, most recently read first.
    pub async fn entries(&self, user_id: i64, q: &EntryQuery) -> StoreResult<Vec<EntrySummary>> {
        Ok(entries_query(user_id, q)
            .build_query_as()
            .fetch_all(&self.pool)
            .await?)
    }

    /// [`Store::entries`] with the list's mark: the last `stored_seq` it
    /// can show, read in the same snapshot. Entries stored since have a
    /// higher one, so "mark all as read" with this mark
    /// ([`MarkReadBounds::stored_up_to`]) leaves them alone, however long
    /// their refresh took to commit.
    pub async fn entries_with_mark(
        &self,
        user_id: i64,
        q: &EntryQuery,
    ) -> StoreResult<(Vec<EntrySummary>, i64)> {
        let mut tx = self
            .pool
            .begin_with("BEGIN ISOLATION LEVEL REPEATABLE READ, READ ONLY")
            .await?;
        let mark = sqlx::query_scalar("SELECT last FROM entry_seq")
            .fetch_one(&mut *tx)
            .await?;
        let entries = entries_query(user_id, q)
            .build_query_as()
            .fetch_all(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok((entries, mark))
    }

    /// An entry's timeline key `(sort_at, id)`, if the user can see it.
    pub async fn entry_key(&self, user_id: i64, id: i64) -> StoreResult<(DateTime<Utc>, i64)> {
        Ok(sqlx::query_as(sql!(
            "SELECT e.sort_at, e.id FROM entries e WHERE e.id = $2 AND {VISIBLE_TO_USER_1}"
        ))
        .bind(user_id)
        .bind(id)
        .fetch_one(&self.pool)
        .await?)
    }

    /// One entry with its content, if the user can see it.
    pub async fn entry(&self, user_id: i64, id: i64) -> StoreResult<Entry> {
        let mut qb = QueryBuilder::new("SELECT ");
        push_summary_columns(&mut qb, true);
        qb.push(detail_columns(true));
        from_visible(&mut qb, user_id, false);
        qb.push(" AND e.id = ").push_bind(id);
        Ok(qb.build_query_as().fetch_one(&self.pool).await?)
    }

    /// Changes read / starred / read-later flags on entries the user can see.
    /// Returns the ids it wrote, which are all the ids the user can see
    /// (unknown ones are skipped); hidden entries can be changed too, and
    /// entries of hidden feeds with `include_hidden`.
    pub async fn set_entry_state(
        &self,
        user_id: i64,
        ids: &[i64],
        patch: EntryStatePatch,
        include_hidden: bool,
    ) -> StoreResult<Vec<i64>> {
        let flag = |f: Option<bool>| (f.is_some(), f.unwrap_or(false));
        let (read_set, read) = flag(patch.read);
        let (star_set, star) = flag(patch.starred);
        let (later_set, later) = flag(patch.read_later);
        Ok(sqlx::query_scalar(
            "INSERT INTO entry_states AS st (user_id, entry_id, read_at, starred_at, read_later_at)
             SELECT $1, e.id,
                    CASE WHEN $3 AND $4 THEN now() END,
                    CASE WHEN $5 AND $6 THEN now() END,
                    CASE WHEN $7 AND $8 THEN now() END
             FROM entries e
             WHERE e.id = ANY($2)
               AND (EXISTS (SELECT 1 FROM subscriptions s
                            WHERE s.feed_id = e.feed_id AND s.user_id = $1)
                    OR EXISTS (SELECT 1 FROM entry_states x
                               WHERE x.entry_id = e.id AND x.user_id = $1
                                 AND (x.starred_at IS NOT NULL OR x.read_later_at IS NOT NULL))
                    OR EXISTS (SELECT 1 FROM highlights h
                               WHERE h.entry_id = e.id AND h.user_id = $1))
               AND ($9 OR e.feed_id NOT IN (SELECT feed_id FROM hidden_feeds($1)))
             ON CONFLICT (user_id, entry_id) DO UPDATE SET
                read_at = CASE WHEN $3 THEN (CASE WHEN $4 THEN COALESCE(st.read_at, now()) END)
                               ELSE st.read_at END,
                starred_at = CASE WHEN $5 THEN (CASE WHEN $6 THEN COALESCE(st.starred_at, now()) END)
                                  ELSE st.starred_at END,
                read_later_at = CASE WHEN $7 THEN (CASE WHEN $8 THEN COALESCE(st.read_later_at, now()) END)
                                     ELSE st.read_later_at END
             RETURNING entry_id",
        )
        .bind(user_id)
        .bind(ids)
        .bind(read_set)
        .bind(read)
        .bind(star_set)
        .bind(star)
        .bind(later_set)
        .bind(later)
        .bind(include_hidden)
        .fetch_all(&self.pool)
        .await?)
    }

    /// Marks every unread entry in `scope` as read, within `bounds`: those
    /// the list could show (`stored_up_to`, its mark; or, from older
    /// clients, stored up to `until`; default now), so entries that arrive
    /// while the user looks aren't swept up, and between the timeline keys
    /// given. Returns
    /// the ids it changed (so the change can be undone exactly), in no
    /// particular order. `hidden` says what to do with hidden feeds' entries
    /// (as in the timeline the scope is shown in).
    pub async fn mark_read(
        &self,
        user_id: i64,
        scope: MarkReadScope,
        bounds: MarkReadBounds,
        hidden: HiddenFeeds,
    ) -> StoreResult<Vec<i64>> {
        let mut qb = QueryBuilder::new(
            "INSERT INTO entry_states AS st (user_id, entry_id, read_at) SELECT ",
        );
        qb.push_bind(user_id)
            .push(", e.id, now() FROM entries e JOIN subscriptions s ON s.feed_id = e.feed_id AND s.user_id = ")
            .push_bind(user_id)
            // When stored, not when published: an old item that arrived after
            // the list was loaded hasn't been seen yet.
            .push(" WHERE e.inserted_at <= COALESCE(")
            .push_bind(bounds.until)
            .push("::TIMESTAMPTZ, now()) AND NOT EXISTS (SELECT 1 FROM entry_states x WHERE x.entry_id = e.id AND x.user_id = ")
            .push_bind(user_id)
            .push(" AND (x.read_at IS NOT NULL OR x.hidden_at IS NOT NULL))");
        match scope {
            MarkReadScope::All => {}
            MarkReadScope::Feed(feed_id) => {
                qb.push(" AND e.feed_id = ").push_bind(feed_id);
            }
            MarkReadScope::Feeds(feed_ids) => {
                qb.push(" AND e.feed_id = ANY(")
                    .push_bind(feed_ids)
                    .push(")");
            }
            MarkReadScope::Folder(folder_id) => push_folder_filter(&mut qb, user_id, folder_id),
            MarkReadScope::View(view) => {
                qb.push(" AND s.view_type = ").push_bind(view);
            }
        }
        hidden.push(&mut qb, user_id);
        if let Some(mark) = bounds.stored_up_to {
            // Entries stored before migration 0021 have no number: stored
            // before any list that has one.
            qb.push(" AND COALESCE(e.stored_seq, 0) <= ")
                .push_bind(mark);
        }
        if let Some(key) = bounds.older_than {
            push_key_bound(&mut qb, "e.sort_at", "<", key);
        }
        if let Some(key) = bounds.newer_than {
            push_key_bound(&mut qb, "e.sort_at", ">", key);
        }
        qb.push(
            " ON CONFLICT (user_id, entry_id) DO UPDATE SET read_at = COALESCE(st.read_at, now())
              RETURNING entry_id",
        );
        Ok(qb.build_query_scalar().fetch_all(&self.pool).await?)
    }
}

impl Store {
    /// Hides or un-hides entries the user can see. Entries of the user's
    /// hidden feeds only with `include_hidden` (a locked session can't
    /// touch them, as with [`Store::set_entry_state`]). Returns the ids
    /// changed.
    pub async fn set_hidden(
        &self,
        user_id: i64,
        ids: &[i64],
        hidden: bool,
        include_hidden: bool,
    ) -> StoreResult<Vec<i64>> {
        Ok(sqlx::query_scalar(sql!(
            "INSERT INTO entry_states AS st (user_id, entry_id, hidden_at)
             SELECT $1, e.id, CASE WHEN $3 THEN now() END
             FROM entries e
             WHERE e.id = ANY($2) AND {VISIBLE_TO_USER_1}
               AND ($4 OR e.feed_id NOT IN (SELECT feed_id FROM hidden_feeds($1)))
             ON CONFLICT (user_id, entry_id) DO UPDATE SET
                hidden_at = CASE WHEN $3 THEN COALESCE(st.hidden_at, now()) END
             RETURNING entry_id"
        ))
        .bind(user_id)
        .bind(ids)
        .bind(hidden)
        .bind(include_hidden)
        .fetch_all(&self.pool)
        .await?)
    }

    /// Applies rule state changes for one user in one statement. Existing
    /// times are kept; entries the user can't see are skipped. Returns the
    /// ids written.
    pub async fn apply_rule_effects(
        &self,
        user_id: i64,
        effects: &[RuleEffect],
    ) -> StoreResult<Vec<i64>> {
        apply_rule_effects(&self.pool, user_id, effects).await
    }

    /// Shared data of entries for the rules engine, by id. Not scoped to a
    /// user: callers pass ids they already know the user can see (new
    /// entries of a feed they follow, or rows of their own timeline).
    pub async fn rule_entries(&self, ids: &[i64]) -> StoreResult<Vec<RuleEntry>> {
        rule_entries(&self.pool, ids).await
    }

    /// Visible, unhidden entries of the user's subscriptions in timeline
    /// order, for the rules engine to filter further.
    pub async fn scan_entries(&self, user_id: i64, q: &ScanQuery) -> StoreResult<Vec<Entry>> {
        let mut qb = QueryBuilder::new("SELECT ");
        push_summary_columns(&mut qb, true);
        qb.push(detail_columns(q.with_content));
        push_scan(&mut qb, user_id, q);
        push_order(&mut qb, "e.sort_at", false, q.before);
        qb.push(" LIMIT ").push_bind(q.limit.clamp(1, 5000));
        Ok(qb.build_query_as().fetch_all(&self.pool).await?)
    }
}

/// The keyset cursor and `ORDER BY` for a list ordered by `(column, e.id)`:
/// descending (newest first) or ascending, with `cursor` the last key seen.
fn push_order(
    qb: &mut QueryBuilder<Postgres>,
    column: &str,
    ascending: bool,
    cursor: Option<(DateTime<Utc>, i64)>,
) {
    let (op, dir) = if ascending {
        (">", "ASC")
    } else {
        ("<", "DESC")
    };
    if let Some(key) = cursor {
        push_key_bound(qb, column, op, key);
    }
    qb.push(" ORDER BY ")
        .push(column)
        .push(" ")
        .push(dir)
        .push(", e.id ")
        .push(dir);
}

fn push_scan(qb: &mut QueryBuilder<Postgres>, user_id: i64, q: &ScanQuery) {
    from_visible(qb, user_id, true);
    qb.push(" AND st.hidden_at IS NULL");
    if let Some(feed_id) = q.feed_id {
        qb.push(" AND e.feed_id = ").push_bind(feed_id);
    }
    if let Some(folder_id) = q.folder_id {
        push_folder_filter(qb, user_id, folder_id);
    }
    q.hidden.push(qb, user_id);
}

fn json_or_empty(value: &serde_json::Value) -> serde_json::Value {
    if value.is_null() {
        serde_json::Value::Array(Vec::new())
    } else {
        value.clone()
    }
}

/// A feed's new entries, stored but not committed. What is written through
/// the batch (subscribers' rule actions, follow-up jobs) commits together
/// with the entries or not at all: a refresh that fails or stops before
/// [`EntryBatch::commit`] stores nothing, and the next one sees the same
/// entries as new again.
pub struct EntryBatch {
    pool: sqlx::PgPool,
    /// Opened at the first write (none when nothing in the fetch was new or
    /// changed).
    tx: Option<sqlx::Transaction<'static, Postgres>>,
    ids: Vec<i64>,
}

impl EntryBatch {
    /// The ids of the entries that are new, in feed order.
    pub fn ids(&self) -> &[i64] {
        &self.ids
    }

    /// The batch's transaction, opened now if need be.
    async fn tx(&mut self) -> StoreResult<&mut PgConnection> {
        if self.tx.is_none() {
            self.tx = Some(self.pool.begin().await?);
        }
        Ok(&mut **self.tx.as_mut().expect("just opened"))
    }

    /// The new entries' shared data for the rules engine.
    pub async fn rule_entries(&mut self) -> StoreResult<Vec<RuleEntry>> {
        if self.ids.is_empty() {
            return Ok(Vec::new());
        }
        let ids = self.ids.clone();
        rule_entries(self.tx().await?, &ids).await
    }

    /// [`Store::apply_rule_effects`], in the batch.
    pub async fn apply_rule_effects(
        &mut self,
        user_id: i64,
        effects: &[RuleEffect],
    ) -> StoreResult<Vec<i64>> {
        apply_rule_effects(self.tx().await?, user_id, effects).await
    }

    /// [`Store::enqueue_job`], in the batch.
    pub async fn enqueue_job(
        &mut self,
        kind: &str,
        payload: &serde_json::Value,
        dedupe_key: Option<&str>,
    ) -> StoreResult<Option<i64>> {
        crate::jobs::enqueue_job(self.tx().await?, kind, payload, dedupe_key, None).await
    }

    /// Commits the entries and everything written with them. Returns the
    /// new entries' ids and the number they were stamped with
    /// ([`Store::store_entries`]). The stamp is the last statement: its row
    /// lock on `entry_seq` is held only until the commit, so the numbers
    /// follow the order refreshes commit in.
    pub async fn commit(mut self) -> StoreResult<(Vec<i64>, Option<i64>)> {
        let seq = if self.ids.is_empty() {
            None
        } else {
            let ids = std::mem::take(&mut self.ids);
            let seq = stamp_stored(self.tx().await?, &ids).await?;
            self.ids = ids;
            Some(seq)
        };
        if let Some(tx) = self.tx {
            tx.commit().await?;
        }
        Ok((self.ids, seq))
    }
}

async fn apply_rule_effects<'e>(
    db: impl sqlx::PgExecutor<'e>,
    user_id: i64,
    effects: &[RuleEffect],
) -> StoreResult<Vec<i64>> {
    // One row per entry (a row can't be updated twice in one statement).
    let mut merged = std::collections::BTreeMap::<i64, RuleEffect>::new();
    for fx in effects
        .iter()
        .filter(|f| f.read || f.star || f.read_later || f.hide)
    {
        let m = merged.entry(fx.entry_id).or_insert(RuleEffect {
            entry_id: fx.entry_id,
            ..Default::default()
        });
        m.read |= fx.read;
        m.star |= fx.star;
        m.read_later |= fx.read_later;
        m.hide |= fx.hide;
    }
    if merged.is_empty() {
        return Ok(Vec::new());
    }
    let col = |f: fn(&RuleEffect) -> bool| merged.values().map(f).collect::<Vec<bool>>();
    let ids: Vec<i64> = merged.keys().copied().collect();
    Ok(sqlx::query_scalar(sql!(
        "INSERT INTO entry_states AS st
                 (user_id, entry_id, read_at, starred_at, read_later_at, hidden_at)
             SELECT $1, e.id, CASE WHEN x.r THEN now() END, CASE WHEN x.s THEN now() END,
                    CASE WHEN x.l THEN now() END, CASE WHEN x.h THEN now() END
             FROM unnest($2::BIGINT[], $3::BOOL[], $4::BOOL[], $5::BOOL[], $6::BOOL[])
                  AS x (id, r, s, l, h)
             JOIN entries e ON e.id = x.id
             WHERE {VISIBLE_TO_USER_1}
             ON CONFLICT (user_id, entry_id) DO UPDATE SET
                read_at = COALESCE(st.read_at, EXCLUDED.read_at),
                starred_at = COALESCE(st.starred_at, EXCLUDED.starred_at),
                read_later_at = COALESCE(st.read_later_at, EXCLUDED.read_later_at),
                hidden_at = COALESCE(st.hidden_at, EXCLUDED.hidden_at)
             RETURNING entry_id"
    ))
    .bind(user_id)
    .bind(&ids)
    .bind(col(|f| f.read))
    .bind(col(|f| f.star))
    .bind(col(|f| f.read_later))
    .bind(col(|f| f.hide))
    .fetch_all(db)
    .await?)
}

async fn rule_entries<'e>(
    db: impl sqlx::PgExecutor<'e>,
    ids: &[i64],
) -> StoreResult<Vec<RuleEntry>> {
    Ok(sqlx::query_as(
        "SELECT id, feed_id, title, url, author, summary, content_html, media, attachments,
                    categories
             FROM entries WHERE id = ANY($1) ORDER BY id",
    )
    .bind(ids)
    .fetch_all(db)
    .await?)
}

#[cfg(test)]
mod tests {
    use chrono::Duration;

    use super::*;
    use crate::{NewSubscription, StoreError, test_support::user};

    fn item(n: u32, published: DateTime<Utc>) -> NewEntry {
        NewEntry {
            guid: format!("guid-{n}"),
            dedupe_hash: format!("hash-{n}"),
            title: Some(format!("Item {n}")),
            published_at: Some(published),
            ..Default::default()
        }
    }

    async fn setup(store: &Store) -> (i64, i64, i64) {
        let a = user(store, "alpha").await;
        let feed = store.upsert_feed("https://example.com/feed").await.unwrap();
        let sub = store
            .subscribe(a.id, feed.id, &NewSubscription::default())
            .await
            .unwrap();
        (a.id, feed.id, sub.id)
    }

    #[sqlx::test(migrator = "crate::MIGRATOR")]
    async fn insert_dedupes_by_guid_and_hash(pool: sqlx::PgPool) {
        let store = Store::from_pool(pool);
        let (_, feed, _) = setup(&store).await;
        let now = Utc::now();
        let first = store
            .insert_entries(feed, &[item(1, now), item(2, now)])
            .await
            .unwrap();
        assert_eq!(first.len(), 2);
        let mut renamed = item(1, now);
        renamed.guid = "a-new-guid".into();
        let again = store
            .insert_entries(feed, &[item(1, now), renamed, item(3, now)])
            .await
            .unwrap();
        assert_eq!(again.len(), 1);
    }

    #[sqlx::test(migrator = "crate::MIGRATOR")]
    async fn changed_items_update_in_place(pool: sqlx::PgPool) {
        let store = Store::from_pool(pool);
        let (u, feed, _) = setup(&store).await;
        let then = Utc::now() - Duration::hours(2);
        let ids = store.insert_entries(feed, &[item(1, then)]).await.unwrap();
        // Same guid and title, new content: updated, not inserted, same id.
        let mut edited = item(1, then);
        edited.content_html = Some("<p>Corrected</p>".into());
        edited.author_avatar = Some("https://example.com/a.png".into());
        assert!(
            store
                .insert_entries(feed, &[edited.clone()])
                .await
                .unwrap()
                .is_empty()
        );
        let e = store.entry(u, ids[0]).await.unwrap();
        assert_eq!(e.content_html.as_deref(), Some("<p>Corrected</p>"));
        assert_eq!(
            e.summary.author_avatar.as_deref(),
            Some("https://example.com/a.png")
        );
        // Unchanged: nothing written.
        assert!(
            store
                .insert_entries(feed, &[edited])
                .await
                .unwrap()
                .is_empty()
        );
        store.set_full_content(ids[0], "<p>Full</p>").await.unwrap();
        assert_eq!(
            store
                .entry(u, ids[0])
                .await
                .unwrap()
                .content_full
                .as_deref(),
            Some("<p>Full</p>")
        );
    }

    /// `(guid, title, dedupe_hash, xmin)` of each of the feed's entries, by
    /// guid; xmin changes only when a row is written.
    async fn rows(store: &Store, feed: i64) -> Vec<(String, Option<String>, String, String)> {
        sqlx::query_as(
            "SELECT guid, title, dedupe_hash, xmin::text FROM entries
             WHERE feed_id = $1 ORDER BY guid",
        )
        .bind(feed)
        .fetch_all(store.pool())
        .await
        .unwrap()
    }

    /// The id and summary of the feed's entry with `guid`.
    async fn by_guid(store: &Store, feed: i64, guid: &str) -> (i64, Option<String>) {
        sqlx::query_as("SELECT id, summary FROM entries WHERE feed_id = $1 AND guid = $2")
            .bind(feed)
            .bind(guid)
            .fetch_one(store.pool())
            .await
            .unwrap()
    }

    #[sqlx::test(migrator = "crate::MIGRATOR")]
    async fn a_mixed_batch_inserts_updates_and_skips(pool: sqlx::PgPool) {
        let store = Store::from_pool(pool);
        let (_, feed, _) = setup(&store).await;
        let now = Utc::now();
        store
            .insert_entries(feed, &[item(1, now), item(2, now), item(3, now)])
            .await
            .unwrap();
        let before = rows(&store, feed).await;

        let mut changed = item(2, now);
        changed.summary = Some("Edited".into());
        // The feed rewrote item 3's guid: same hash, so not new.
        let mut moved = item(3, now);
        moved.guid = "guid-3-moved".into();
        // Item 4 twice in one fetch: inserted once, the later copy wins.
        let mut again = item(4, now);
        again.summary = Some("Second copy".into());
        // A new guid with item 4's hash, after item 4 went in.
        let mut copy = item(9, now);
        copy.dedupe_hash = "hash-4".into();
        // A changed item whose new hash belongs to another entry: left alone.
        let mut clash = item(1, now);
        clash.guid = "guid-2".into();
        clash.summary = Some("Clash".into());
        let batch = [
            item(5, now),
            item(1, now),
            changed,
            moved,
            item(4, now),
            item(6, now),
            again,
            copy,
            clash,
        ];
        let ids = store.insert_entries(feed, &batch).await.unwrap();

        let after = rows(&store, feed).await;
        assert_eq!(
            ids,
            [
                by_guid(&store, feed, "guid-5").await.0,
                by_guid(&store, feed, "guid-4").await.0,
                by_guid(&store, feed, "guid-6").await.0
            ],
            "the new entries, in feed order"
        );
        let guids: Vec<&str> = after.iter().map(|r| r.0.as_str()).collect();
        assert_eq!(
            guids,
            ["guid-1", "guid-2", "guid-3", "guid-4", "guid-5", "guid-6"]
        );
        assert_eq!(after[0], before[0], "unchanged item 1 isn't written");
        assert_ne!(after[1].3, before[1].3, "item 2 was updated");
        assert_eq!(after[2], before[2], "item 3 under a new guid isn't written");
        assert_eq!(
            by_guid(&store, feed, "guid-2").await.1.as_deref(),
            Some("Edited")
        );
        assert_eq!(
            by_guid(&store, feed, "guid-4").await.1.as_deref(),
            Some("Second copy")
        );

        // The same fetch again (without the clash and the first copy of
        // item 4, which would rewrite it twice) changes nothing.
        let same: Vec<NewEntry> = batch
            .iter()
            .enumerate()
            .filter(|&(i, _)| i != 4 && i != 8)
            .map(|(_, e)| e.clone())
            .collect();
        assert!(store.insert_entries(feed, &same).await.unwrap().is_empty());
        assert_eq!(rows(&store, feed).await, after);
    }

    #[sqlx::test(migrator = "crate::MIGRATOR")]
    async fn unchanged_items_are_not_written_or_locked(pool: sqlx::PgPool) {
        let store = Store::from_pool(pool);
        let (_, feed, _) = setup(&store).await;
        let now = Utc::now();
        let items = [item(1, now), item(2, now)];
        store.insert_entries(feed, &items).await.unwrap();
        // Another transaction holds item 1's row: refreshing the unchanged
        // feed doesn't wait for it.
        let mut other = store.pool().begin().await.unwrap();
        sqlx::query("SELECT 1 FROM entries WHERE guid = 'guid-1' FOR UPDATE")
            .execute(&mut *other)
            .await
            .unwrap();
        let again = tokio::time::timeout(
            std::time::Duration::from_secs(5),
            store.insert_entries(feed, &items),
        )
        .await
        .expect("an unchanged refresh doesn't lock rows")
        .unwrap();
        assert!(again.is_empty());
        other.rollback().await.unwrap();
    }

    #[sqlx::test(migrator = "crate::MIGRATOR")]
    async fn social_subscriptions_get_inline_content(pool: sqlx::PgPool) {
        let store = Store::from_pool(pool);
        let (u, feed, sub) = setup(&store).await;
        let mut post = item(1, Utc::now());
        post.content_html = Some("<p>Hello</p>".into());
        store.insert_entries(feed, &[post]).await.unwrap();
        let q = EntryQuery {
            limit: 10,
            inline_html: true,
            ..Default::default()
        };
        assert!(store.entries(u, &q).await.unwrap()[0].inline_html.is_none());
        let social = crate::SubscriptionPatch {
            view_type: Some(1),
            ..Default::default()
        };
        store.update_subscription(u, sub, &social).await.unwrap();
        assert_eq!(
            store.entries(u, &q).await.unwrap()[0]
                .inline_html
                .as_deref(),
            Some("<p>Hello</p>")
        );
        // Only when the list asks for it.
        let plain = EntryQuery {
            inline_html: false,
            ..q.clone()
        };
        assert!(
            store.entries(u, &plain).await.unwrap()[0]
                .inline_html
                .is_none()
        );
    }

    /// lu-21i: the Videos grid asks the server for entries with a video or
    /// a GIF (and without Shorts), so a feed of articles doesn't make it
    /// load page after page of entries it can't show.
    #[sqlx::test(migrator = "crate::MIGRATOR")]
    async fn videos_grid_lists_entries_with_a_video_or_gif(pool: sqlx::PgPool) {
        use serde_json::json;
        let store = Store::from_pool(pool);
        let (u, feed, sub) = setup(&store).await;
        let now = Utc::now();
        let with = |n: u32, url: Option<&str>, media: serde_json::Value| NewEntry {
            url: url.map(str::to_owned),
            media,
            ..item(n, now - Duration::minutes(i64::from(n)))
        };
        let items = [
            with(
                0,
                Some("https://www.youtube.com/watch?v=abcdefghijk"),
                json!([]),
            ),
            with(
                1,
                None,
                json!([{"kind": "video", "url": "https://x/v.mp4"}]),
            ),
            with(
                2,
                None,
                json!([{"kind": "image", "url": "https://x/a.GIF?w=1"}]),
            ),
            with(
                3,
                None,
                json!([{"kind": "image", "url": "https://x/a", "mime": "image/gif"}]),
            ),
            with(
                4,
                Some("https://example.com/post"),
                json!([{"kind": "image", "url": "https://player.vimeo.com/video/123"}]),
            ),
            with(5, Some("https://youtu.be/abcdefghijk"), json!([])),
            with(
                6,
                Some("https://www.youtube.com/shorts/abcdefghijk"),
                json!([]),
            ),
            // Articles and still pictures: not in the grid.
            with(7, Some("https://example.com/article"), json!([])),
            with(
                8,
                None,
                json!([{"kind": "image", "url": "https://x/a.jpg"}]),
            ),
            with(
                9,
                Some("https://notyoutube.com/watch"),
                json!({"kind": "video"}),
            ),
            with(10, Some("https://example.com/youtube.com/x"), json!([])),
        ];
        store.insert_entries(feed, &items).await.unwrap();
        let titles = |list: Vec<EntrySummary>| -> Vec<String> {
            list.into_iter().map(|e| e.title.unwrap()).collect()
        };
        let videos = EntryQuery {
            with_videos: true,
            limit: 20,
            ..Default::default()
        };
        assert_eq!(
            titles(store.entries(u, &videos).await.unwrap()),
            [
                "Item 0", "Item 1", "Item 2", "Item 3", "Item 4", "Item 5", "Item 6"
            ]
        );
        let no_shorts = EntryQuery {
            no_shorts: true,
            ..videos
        };
        assert_eq!(
            titles(store.entries(u, &no_shorts).await.unwrap()),
            ["Item 0", "Item 1", "Item 2", "Item 3", "Item 4", "Item 5"]
        );
        // Unread counts still count every entry: the list layout shows them.
        assert_eq!(store.subscription(u, sub).await.unwrap().unread_count, 11);
    }

    #[sqlx::test(migrator = "crate::MIGRATOR")]
    async fn pictures_layout_lists_and_counts_entries_with_a_picture(pool: sqlx::PgPool) {
        use serde_json::json;
        let store = Store::from_pool(pool);
        let (u, feed, sub) = setup(&store).await;
        let now = Utc::now();
        let with = |n: u32, media: serde_json::Value| NewEntry {
            media,
            ..item(n, now - Duration::minutes(i64::from(n)))
        };
        let items = [
            with(0, json!([{"kind": "image", "url": "https://x/a.jpg"}])),
            // A video with a poster (Instagram reels).
            with(
                1,
                json!([{"kind": "video", "url": "https://x/v.mp4", "preview_url": "https://x/p.jpg"}]),
            ),
            with(2, json!([{"kind": "video", "url": "https://x/v.mp4"}])),
            with(3, json!([])),
            with(4, json!({"kind": "image", "url": "https://x/a.jpg"})),
            with(
                5,
                json!([{"kind": "image"}, {"kind": "audio", "url": "https://x/a.mp3", "preview_url": ""}]),
            ),
        ];
        let ids = store.insert_entries(feed, &items).await.unwrap();
        let pictures = EntryQuery {
            with_pictures: true,
            limit: 10,
            ..Default::default()
        };
        let titles = |list: Vec<EntrySummary>| -> Vec<String> {
            list.into_iter().map(|e| e.title.unwrap()).collect()
        };
        assert_eq!(
            titles(store.entries(u, &pictures).await.unwrap()),
            ["Item 0", "Item 1"]
        );
        // Without the flag, everything.
        let all = EntryQuery {
            limit: 10,
            ..Default::default()
        };
        assert_eq!(store.entries(u, &all).await.unwrap().len(), 6);

        // Counts: every unread entry, except in Pictures.
        assert_eq!(store.subscription(u, sub).await.unwrap().unread_count, 6);
        let to_pictures = crate::SubscriptionPatch {
            view_type: Some(2),
            ..Default::default()
        };
        store
            .update_subscription(u, sub, &to_pictures)
            .await
            .unwrap();
        assert_eq!(store.subscription(u, sub).await.unwrap().unread_count, 2);
        let read = EntryStatePatch {
            read: Some(true),
            ..Default::default()
        };
        store
            .set_entry_state(u, &ids[..1], read, true)
            .await
            .unwrap();
        store.set_hidden(u, &ids[1..2], true, true).await.unwrap();
        assert_eq!(store.subscriptions(u).await.unwrap()[0].unread_count, 0);
    }

    #[sqlx::test(migrator = "crate::MIGRATOR")]
    async fn timeline_order_cursor_and_future_dates(pool: sqlx::PgPool) {
        let store = Store::from_pool(pool);
        let (u, feed, _) = setup(&store).await;
        let now = Utc::now();
        let mut items: Vec<NewEntry> = (0..5)
            .map(|n| item(n, now - Duration::hours(i64::from(n))))
            .collect();
        // A feed that claims a date next year still sorts as "now".
        items.push(item(99, now + Duration::days(365)));
        store.insert_entries(feed, &items).await.unwrap();

        let q = EntryQuery {
            limit: 3,
            ..Default::default()
        };
        let page1 = store.entries(u, &q).await.unwrap();
        assert_eq!(page1.len(), 3);
        assert!(page1[0].sort_at <= Utc::now());
        let last = page1.last().unwrap();
        let page2 = store
            .entries(
                u,
                &EntryQuery {
                    before: Some((last.sort_at, last.id)),
                    limit: 10,
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        assert_eq!(page2.len(), 3);
        assert!(
            page2
                .iter()
                .all(|e| (e.sort_at, e.id) < (last.sort_at, last.id))
        );
    }

    #[sqlx::test(migrator = "crate::MIGRATOR")]
    async fn state_is_per_user_and_scoped(pool: sqlx::PgPool) {
        let store = Store::from_pool(pool);
        let (a, feed, sub) = setup(&store).await;
        let b = user(&store, "bravo").await.id;
        let ids = store
            .insert_entries(feed, &[item(1, Utc::now()), item(2, Utc::now())])
            .await
            .unwrap();

        // b doesn't follow the feed: can't see or change its entries.
        assert!(matches!(
            store.entry(b, ids[0]).await,
            Err(StoreError::NotFound)
        ));
        let read = EntryStatePatch {
            read: Some(true),
            ..Default::default()
        };
        assert!(
            store
                .set_entry_state(b, &ids, read, true)
                .await
                .unwrap()
                .is_empty()
        );

        store
            .set_entry_state(a, &ids[..1], read, true)
            .await
            .unwrap();
        let unread = store
            .entries(
                a,
                &EntryQuery {
                    unread_only: true,
                    limit: 10,
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        assert_eq!(unread.len(), 1);
        assert_eq!(store.subscription(a, sub).await.unwrap().unread_count, 1);

        // Star, unsubscribe: the starred entry stays visible, the other doesn't.
        let star = EntryStatePatch {
            starred: Some(true),
            ..Default::default()
        };
        store
            .set_entry_state(a, &ids[..1], star, true)
            .await
            .unwrap();
        store.unsubscribe(a, sub).await.unwrap();
        let entry = store.entry(a, ids[0]).await.unwrap();
        assert!(entry.summary.starred_at.is_some());
        assert!(entry.summary.read_at.is_some());
        assert!(entry.summary.subscription_id.is_none());
        assert!(store.entry(a, ids[1]).await.is_err());
        let starred = store
            .entries(
                a,
                &EntryQuery {
                    starred_only: true,
                    limit: 10,
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        assert_eq!(starred.len(), 1);
        // The feed has a starred entry, so the orphan sweep keeps it.
        crate::test_support::age_feeds(&store).await;
        assert_eq!(store.delete_orphan_feeds().await.unwrap(), 0);
    }

    /// Unread is the user's own read state only: another subscriber's
    /// reading, or a star without reading, leaves an entry unread; reading
    /// it (also on a starred one) takes it out. Hidden entries stay out.
    #[sqlx::test(migrator = "crate::MIGRATOR")]
    async fn unread_lists_follow_only_the_users_read_state(pool: sqlx::PgPool) {
        let store = Store::from_pool(pool);
        let (a, feed, _) = setup(&store).await;
        let b = user(&store, "bravo").await.id;
        store
            .subscribe(b, feed, &NewSubscription::default())
            .await
            .unwrap();
        let now = Utc::now();
        let ids = store
            .insert_entries(
                feed,
                &[
                    item(1, now),
                    item(2, now - Duration::minutes(1)),
                    item(3, now - Duration::minutes(2)),
                    item(4, now - Duration::minutes(3)),
                ],
            )
            .await
            .unwrap();
        let patch = |read: Option<bool>, starred: Option<bool>| EntryStatePatch {
            read,
            starred,
            ..Default::default()
        };
        // b read everything; a starred 1 and 2, read 2 and 3, hid 4.
        store
            .set_entry_state(b, &ids, patch(Some(true), None), true)
            .await
            .unwrap();
        store
            .set_entry_state(a, &ids[..2], patch(None, Some(true)), true)
            .await
            .unwrap();
        store
            .set_entry_state(a, &ids[1..3], patch(Some(true), None), true)
            .await
            .unwrap();
        store
            .apply_rule_effects(
                a,
                &[RuleEffect {
                    entry_id: ids[3],
                    hide: true,
                    ..Default::default()
                }],
            )
            .await
            .unwrap();
        let unread = |user| {
            let store = store.clone();
            async move {
                store
                    .entries(
                        user,
                        &EntryQuery {
                            unread_only: true,
                            limit: 10,
                            ..Default::default()
                        },
                    )
                    .await
                    .unwrap()
                    .into_iter()
                    .map(|e| e.id)
                    .collect::<Vec<_>>()
            }
        };
        assert_eq!(unread(a).await, vec![ids[0]]);
        assert!(unread(b).await.is_empty());
        // Marking unread again brings it back.
        store
            .set_entry_state(a, &ids[1..2], patch(Some(false), None), true)
            .await
            .unwrap();
        assert_eq!(unread(a).await, vec![ids[0], ids[1]]);
    }

    #[sqlx::test(migrator = "crate::MIGRATOR")]
    async fn hidden_feeds_only_in_their_own_list(pool: sqlx::PgPool) {
        let store = Store::from_pool(pool);
        let (a, feed, sub) = setup(&store).await;
        let folder = store.create_folder(a, None, "Quiet", None).await.unwrap();
        let other = store
            .upsert_feed("https://other.example/feed")
            .await
            .unwrap();
        store
            .subscribe(
                a,
                other.id,
                &NewSubscription {
                    folder_id: Some(folder.id),
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        let now = Utc::now();
        let ids = store.insert_entries(feed, &[item(1, now)]).await.unwrap();
        let hidden_ids = store
            .insert_entries(other.id, &[item(2, now)])
            .await
            .unwrap();
        // The folder hides its feeds.
        store
            .update_folder_settings(
                a,
                folder.id,
                &crate::FolderSettingsPatch {
                    hidden: Some(true),
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        let feeds = |list: Vec<EntrySummary>| list.iter().map(|e| e.feed_id).collect::<Vec<_>>();
        let query = |hidden, folder_id| EntryQuery {
            folder_id,
            hidden,
            limit: 10,
            ..Default::default()
        };
        assert_eq!(
            feeds(
                store
                    .entries(a, &query(HiddenFeeds::Exclude, None))
                    .await
                    .unwrap()
            ),
            vec![feed]
        );
        assert_eq!(
            feeds(
                store
                    .entries(a, &query(HiddenFeeds::Only, None))
                    .await
                    .unwrap()
            ),
            vec![other.id]
        );
        // Opening the hidden folder while locked shows nothing.
        assert!(
            store
                .entries(a, &query(HiddenFeeds::Exclude, Some(folder.id)))
                .await
                .unwrap()
                .is_empty()
        );
        assert_eq!(
            feeds(
                store
                    .entries(a, &query(HiddenFeeds::Only, Some(folder.id)))
                    .await
                    .unwrap()
            ),
            vec![other.id]
        );
        // Starred, hidden feed: still left out.
        store
            .set_entry_state(
                a,
                &hidden_ids,
                EntryStatePatch {
                    starred: Some(true),
                    ..Default::default()
                },
                false,
            )
            .await
            .unwrap();
        let starred = EntryQuery {
            starred_only: true,
            limit: 10,
            ..Default::default()
        };
        assert!(store.entries(a, &starred).await.unwrap().is_empty());
        store
            .set_entry_state(
                a,
                &hidden_ids,
                EntryStatePatch {
                    starred: Some(true),
                    ..Default::default()
                },
                true,
            )
            .await
            .unwrap();
        assert!(store.entries(a, &starred).await.unwrap().is_empty());
        assert_eq!(
            store
                .entries(
                    a,
                    &EntryQuery {
                        hidden: HiddenFeeds::Only,
                        ..starred
                    }
                )
                .await
                .unwrap()
                .len(),
            1
        );
        // "Mark all read" in All leaves the hidden feed alone.
        assert_eq!(
            store
                .mark_read(
                    a,
                    MarkReadScope::All,
                    MarkReadBounds::default(),
                    HiddenFeeds::Exclude
                )
                .await
                .unwrap(),
            ids
        );
        assert_eq!(
            store
                .mark_read(
                    a,
                    MarkReadScope::All,
                    MarkReadBounds::default(),
                    HiddenFeeds::Only
                )
                .await
                .unwrap(),
            hidden_ids
        );
        // Hiding the first feed itself works too.
        let hide = crate::SubscriptionPatch {
            hidden: Some(true),
            ..Default::default()
        };
        store.update_subscription(a, sub, &hide).await.unwrap();
        assert!(
            store
                .entries(a, &query(HiddenFeeds::Exclude, None))
                .await
                .unwrap()
                .is_empty()
        );
        assert!(store.entry_in_hidden_feed(a, ids[0]).await.unwrap());
    }

    #[sqlx::test(migrator = "crate::MIGRATOR")]
    async fn mark_read_scopes(pool: sqlx::PgPool) {
        let store = Store::from_pool(pool);
        let (a, feed, sub) = setup(&store).await;
        let folder = store.create_folder(a, None, "F", None).await.unwrap();
        let child = store
            .create_folder(a, Some(folder.id), "C", None)
            .await
            .unwrap();
        let other = store
            .upsert_feed("https://other.example/feed")
            .await
            .unwrap();
        let other_sub = store
            .subscribe(
                a,
                other.id,
                &NewSubscription {
                    folder_id: Some(child.id),
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        let now = Utc::now();
        store.insert_entries(feed, &[item(1, now)]).await.unwrap();
        store
            .insert_entries(other.id, &[item(1, now), item(2, now)])
            .await
            .unwrap();

        // Folder scope includes subfolders.
        assert_eq!(
            store
                .mark_read(
                    a,
                    MarkReadScope::Folder(folder.id),
                    MarkReadBounds::default(),
                    HiddenFeeds::Exclude
                )
                .await
                .unwrap()
                .len(),
            2
        );
        assert_eq!(
            store
                .subscription(a, other_sub.id)
                .await
                .unwrap()
                .unread_count,
            0
        );
        assert_eq!(store.subscription(a, sub).await.unwrap().unread_count, 1);

        // `until` in the past leaves newer entries alone.
        let past = MarkReadBounds {
            until: Some(now - Duration::hours(1)),
            ..Default::default()
        };
        assert!(
            store
                .mark_read(a, MarkReadScope::All, past, HiddenFeeds::Exclude)
                .await
                .unwrap()
                .is_empty()
        );
        assert_eq!(
            store
                .mark_read(
                    a,
                    MarkReadScope::All,
                    MarkReadBounds::default(),
                    HiddenFeeds::Exclude
                )
                .await
                .unwrap()
                .len(),
            1
        );
    }

    /// lu-82n: a refresh that began before a list loaded but committed after
    /// it stored entries the list never showed. Neither the time they were
    /// stored (when the refresh began) nor their ids (taken as rows are
    /// inserted) tell; the list's mark does.
    #[sqlx::test(migrator = "crate::MIGRATOR")]
    async fn mark_read_leaves_entries_a_slow_refresh_committed_after_the_list(pool: sqlx::PgPool) {
        let store = Store::from_pool(pool.clone());
        let (a, feed, _) = setup(&store).await;
        let now = Utc::now();
        let all = EntryQuery {
            limit: 50,
            ..Default::default()
        };
        // A refresh under way: it began, and took its entry's id, first.
        let mut slow = pool.begin().await.unwrap();
        let late: i64 = sqlx::query_scalar(
            "INSERT INTO entries (feed_id, guid, dedupe_hash, sort_at)
             VALUES ($1, 'slow', 'slow', now()) RETURNING id",
        )
        .bind(feed)
        .fetch_one(&mut *slow)
        .await
        .unwrap();
        let shown = store.insert_entries(feed, &[item(1, now)]).await.unwrap();
        assert!(late < shown[0]);
        // The list loads, then the slow refresh commits.
        let (list, mark) = store.entries_with_mark(a, &all).await.unwrap();
        assert_eq!(list.iter().map(|e| e.id).collect::<Vec<_>>(), shown);
        let until: DateTime<Utc> = sqlx::query_scalar("SELECT now()")
            .fetch_one(&pool)
            .await
            .unwrap();
        stamp_stored(&mut slow, &[late]).await.unwrap();
        slow.commit().await.unwrap();

        // The old bound, the time the list loaded, would sweep it up.
        let inserted_at: DateTime<Utc> =
            sqlx::query_scalar("SELECT inserted_at FROM entries WHERE id = $1")
                .bind(late)
                .fetch_one(&pool)
                .await
                .unwrap();
        assert!(inserted_at <= until);

        let bounds = MarkReadBounds {
            stored_up_to: Some(mark),
            ..Default::default()
        };
        let marked = store
            .mark_read(a, MarkReadScope::All, bounds, HiddenFeeds::Exclude)
            .await
            .unwrap();
        assert_eq!(marked, shown);
        // Once the list loads again it shows it, and its new mark covers it.
        let (_, mark) = store.entries_with_mark(a, &all).await.unwrap();
        let bounds = MarkReadBounds {
            stored_up_to: Some(mark),
            ..Default::default()
        };
        let marked = store
            .mark_read(a, MarkReadScope::All, bounds, HiddenFeeds::Exclude)
            .await
            .unwrap();
        assert_eq!(marked, vec![late]);
    }

    #[sqlx::test(migrator = "crate::MIGRATOR")]
    async fn stored_entries_are_numbered_in_commit_order(pool: sqlx::PgPool) {
        let store = Store::from_pool(pool);
        let (a, feed, _) = setup(&store).await;
        let now = Utc::now();
        let all = EntryQuery {
            limit: 50,
            ..Default::default()
        };
        let (_, empty) = store.entries_with_mark(a, &all).await.unwrap();
        let (first, one) = store
            .store_entries(feed, &[item(1, now), item(2, now)])
            .await
            .unwrap();
        assert_eq!(first.len(), 2);
        let one = one.unwrap();
        assert!(one > empty);
        // Nothing new: no number, and the mark stays.
        let (none, unchanged) = store.store_entries(feed, &[item(1, now)]).await.unwrap();
        assert!(none.is_empty() && unchanged.is_none());
        assert_eq!(store.entries_with_mark(a, &all).await.unwrap().1, one);
        let (_, two) = store.store_entries(feed, &[item(3, now)]).await.unwrap();
        assert!(two.unwrap() > one);
        // A list loaded before the second refresh marks only the first's.
        let bounds = MarkReadBounds {
            stored_up_to: Some(one),
            ..Default::default()
        };
        let mut marked = store
            .mark_read(a, MarkReadScope::Feed(feed), bounds, HiddenFeeds::Exclude)
            .await
            .unwrap();
        marked.sort_unstable();
        assert_eq!(marked, first);
    }

    /// Every page of `q`, two at a time, following the cursor; the titles in
    /// order. The cursor key is taken from each page's last entry, as the
    /// API does.
    async fn walk(store: &Store, user: i64, q: EntryQuery) -> Vec<String> {
        let mut seen = Vec::new();
        let mut before = None;
        loop {
            let page = store
                .entries(
                    user,
                    &EntryQuery {
                        before,
                        limit: 2,
                        ..q.clone()
                    },
                )
                .await
                .unwrap();
            let Some(last) = page.last() else { break };
            let at = if q.history {
                last.read_at.unwrap()
            } else {
                last.sort_at
            };
            before = Some((at, last.id));
            seen.extend(page.into_iter().map(|e| e.title.unwrap()));
        }
        seen
    }

    #[sqlx::test(migrator = "crate::MIGRATOR")]
    async fn oldest_first_pages_both_ways(pool: sqlx::PgPool) {
        let store = Store::from_pool(pool);
        let (u, feed, _) = setup(&store).await;
        let now = Utc::now();
        // Items 2 and 3 share a time: the id breaks the tie, in both orders.
        let items: Vec<NewEntry> = (0..7)
            .map(|n| {
                let hours = if n == 3 { 2 } else { i64::from(n) };
                item(n, now - Duration::hours(hours))
            })
            .collect();
        store.insert_entries(feed, &items).await.unwrap();

        let newest = walk(&store, u, EntryQuery::default()).await;
        let oldest = walk(
            &store,
            u,
            EntryQuery {
                oldest_first: true,
                ..Default::default()
            },
        )
        .await;
        assert_eq!(newest.len(), 7);
        assert_eq!(
            newest,
            [
                "Item 0", "Item 1", "Item 3", "Item 2", "Item 4", "Item 5", "Item 6"
            ]
        );
        let mut reversed = newest.clone();
        reversed.reverse();
        assert_eq!(oldest, reversed);

        // Unread only, oldest first: still every unread entry once.
        let first = store
            .entries(
                u,
                &EntryQuery {
                    oldest_first: true,
                    limit: 1,
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        let read = EntryStatePatch {
            read: Some(true),
            ..Default::default()
        };
        store
            .set_entry_state(u, &[first[0].id], read, true)
            .await
            .unwrap();
        let unread = walk(
            &store,
            u,
            EntryQuery {
                oldest_first: true,
                unread_only: true,
                ..Default::default()
            },
        )
        .await;
        assert_eq!(unread, reversed[1..]);
    }

    #[sqlx::test(migrator = "crate::MIGRATOR")]
    async fn mark_read_bounds_return_the_changed_ids(pool: sqlx::PgPool) {
        let store = Store::from_pool(pool);
        let (a, feed, _) = setup(&store).await;
        let now = Utc::now();
        // Newest first: ids[0] (now) … ids[5] (5 hours ago); ids[2] and a
        // tie at the same time as ids[2] (ids[6]).
        let mut items: Vec<NewEntry> = (0..6)
            .map(|n| item(n, now - Duration::hours(i64::from(n))))
            .collect();
        items.push(item(6, now - Duration::hours(2)));
        let ids = store.insert_entries(feed, &items).await.unwrap();
        let anchor = store.entry_key(a, ids[2]).await.unwrap();
        assert_eq!(anchor.1, ids[2]);

        // Already read entries aren't returned (nothing to undo there).
        let read = EntryStatePatch {
            read: Some(true),
            ..Default::default()
        };
        store
            .set_entry_state(a, &[ids[0]], read, true)
            .await
            .unwrap();
        // Above, newest first: strictly newer by (sort_at, id). ids[6] shares
        // the anchor's time but has a larger id, so it is newer.
        let mut above = store
            .mark_read(
                a,
                MarkReadScope::Feed(feed),
                MarkReadBounds {
                    newer_than: Some(anchor),
                    ..Default::default()
                },
                HiddenFeeds::Exclude,
            )
            .await
            .unwrap();
        above.sort_unstable();
        assert_eq!(above, vec![ids[1], ids[6]]);
        // Below: strictly older; the anchor itself is never included.
        let mut below = store
            .mark_read(
                a,
                MarkReadScope::All,
                MarkReadBounds {
                    older_than: Some(anchor),
                    ..Default::default()
                },
                HiddenFeeds::Exclude,
            )
            .await
            .unwrap();
        below.sort_unstable();
        assert_eq!(below, vec![ids[3], ids[4], ids[5]]);
        // Running it again changes nothing.
        assert!(
            store
                .mark_read(
                    a,
                    MarkReadScope::All,
                    MarkReadBounds {
                        older_than: Some(anchor),
                        ..Default::default()
                    },
                    HiddenFeeds::Exclude
                )
                .await
                .unwrap()
                .is_empty()
        );
        // Undo puts back exactly those: the anchor stays unread throughout.
        let unread = EntryStatePatch {
            read: Some(false),
            ..Default::default()
        };
        store
            .set_entry_state(a, &below, unread, true)
            .await
            .unwrap();
        let still_unread: Vec<i64> = store
            .entries(
                a,
                &EntryQuery {
                    unread_only: true,
                    limit: 10,
                    ..Default::default()
                },
            )
            .await
            .unwrap()
            .iter()
            .map(|e| e.id)
            .collect();
        assert_eq!(still_unread, vec![ids[2], ids[3], ids[4], ids[5]]);

        // Someone who can't see the entry gets no key for it.
        let b = user(&store, "bravo").await.id;
        assert!(matches!(
            store.entry_key(b, ids[2]).await,
            Err(StoreError::NotFound)
        ));
    }

    #[sqlx::test(migrator = "crate::MIGRATOR")]
    async fn history_lists_read_entries_most_recent_first(pool: sqlx::PgPool) {
        let store = Store::from_pool(pool);
        let (a, feed, _) = setup(&store).await;
        let b = user(&store, "bravo").await.id;
        store
            .subscribe(b, feed, &NewSubscription::default())
            .await
            .unwrap();
        let now = Utc::now();
        let ids = store
            .insert_entries(
                feed,
                &(0..5)
                    .map(|n| item(n, now - Duration::hours(i64::from(n))))
                    .collect::<Vec<_>>(),
            )
            .await
            .unwrap();
        let read = EntryStatePatch {
            read: Some(true),
            ..Default::default()
        };
        // a reads items 3, 0 and 4, in that order (item 3 first, so least
        // recently); items 1 and 2 stay unread.
        store
            .set_entry_state(a, &[ids[3], ids[0], ids[4]], read, true)
            .await
            .unwrap();
        for (n, minutes) in [(3, 30), (0, 20), (4, 10)] {
            sqlx::query(
                "UPDATE entry_states SET read_at = $3 WHERE user_id = $1 AND entry_id = $2",
            )
            .bind(a)
            .bind(ids[n])
            .bind(now - Duration::minutes(minutes))
            .execute(&store.pool)
            .await
            .unwrap();
        }
        let history = EntryQuery {
            history: true,
            ..Default::default()
        };
        assert_eq!(
            walk(&store, a, history.clone()).await,
            ["Item 4", "Item 0", "Item 3"]
        );
        // `unread_only` and `oldest_first` don't apply to history.
        assert_eq!(
            walk(
                &store,
                a,
                EntryQuery {
                    unread_only: true,
                    oldest_first: true,
                    ..history.clone()
                }
            )
            .await,
            ["Item 4", "Item 0", "Item 3"]
        );
        // Searches within it.
        assert_eq!(
            titles(&store, a, "\"Item 0\"", history.clone()).await,
            ["Item 0"]
        );
        // Per user: b has read nothing.
        assert!(walk(&store, b, history).await.is_empty());
    }

    /// An entry with the given fields, `age` minutes old.
    fn text_item(
        n: u32,
        age: i64,
        title: &str,
        summary: Option<&str>,
        content: Option<&str>,
    ) -> NewEntry {
        NewEntry {
            guid: format!("t-{n}"),
            dedupe_hash: format!("th-{n}"),
            title: Some(title.to_owned()),
            summary: summary.map(str::to_owned),
            content_html: content.map(str::to_owned),
            published_at: Some(Utc::now() - Duration::minutes(age)),
            ..Default::default()
        }
    }

    /// Titles of `user`'s search results for `text` within `q`.
    async fn titles(store: &Store, user: i64, text: &str, q: EntryQuery) -> Vec<String> {
        store
            .entries(
                user,
                &EntryQuery {
                    search: Some(text.to_owned()),
                    limit: 100,
                    ..q
                },
            )
            .await
            .unwrap()
            .into_iter()
            .map(|e| e.title.unwrap_or_default())
            .collect()
    }

    #[test]
    fn search_text_is_trimmed_and_capped() {
        assert_eq!(search_text(""), None);
        assert_eq!(search_text(" \t\u{3000}\n"), None);
        assert_eq!(search_text("  rust  ").as_deref(), Some("rust"));
        let long = "語".repeat(MAX_SEARCH_CHARS + 50);
        assert_eq!(
            search_text(&long).unwrap().chars().count(),
            MAX_SEARCH_CHARS
        );
    }

    #[test]
    fn search_plan_uses_substrings_only_for_cjk_or_symbols() {
        let plan = SearchPlan::new("rust \"type system\"");
        assert_eq!(plan.words.as_deref(), Some("rust \"type system\""));
        assert!(plan.include.is_empty());

        let plan = SearchPlan::new("東京 or 天気 -大阪 \"rust\"");
        assert!(plan.words.is_some());
        assert_eq!(plan.include, ["%東京%", "%天気%", "%rust%"]);
        assert_eq!(plan.exclude, ["%大阪%"]);

        // No letters or digits: the parser would find no words.
        let plan = SearchPlan::new("100%_\\");
        assert!(plan.words.is_some());
        let plan = SearchPlan::new("%_\\");
        assert_eq!(plan.words, None);
        assert_eq!(plan.include, ["%\\%\\_\\\\%"]);
    }

    #[sqlx::test(migrator = "crate::MIGRATOR")]
    async fn search_matches_words_and_phrases(pool: sqlx::PgPool) {
        let store = Store::from_pool(pool);
        let (u, feed, _) = setup(&store).await;
        let mut items = vec![
            text_item(1, 1, "The Rust compiler is fast", None, None),
            text_item(
                2,
                2,
                "Compiler notes",
                Some("Written for Rust users."),
                None,
            ),
            text_item(
                3,
                3,
                "Weekly",
                None,
                Some("<p>A deep dive into <b>borrowck</b>&nbsp;internals</p>"),
            ),
            text_item(4, 4, "Hello", None, None),
            text_item(5, 5, "Trust issues", None, None),
        ];
        items[3].author = Some("Ferris Crab".into());
        store.insert_entries(feed, &items).await.unwrap();
        let all = EntryQuery::default;

        // Whole words, any case, in title or summary; "trust" isn't "rust".
        assert_eq!(
            titles(&store, u, "RUST", all()).await,
            ["The Rust compiler is fast", "Compiler notes"]
        );
        // A quoted phrase needs the words together and in order.
        assert_eq!(
            titles(&store, u, "\"rust compiler\"", all()).await,
            ["The Rust compiler is fast"]
        );
        // Several words must all appear; `-word` excludes.
        assert_eq!(
            titles(&store, u, "compiler users", all()).await,
            ["Compiler notes"]
        );
        assert_eq!(
            titles(&store, u, "rust -fast", all()).await,
            ["Compiler notes"]
        );
        assert_eq!(
            titles(&store, u, "fast or notes", all()).await,
            ["The Rust compiler is fast", "Compiler notes"]
        );
        // Content text counts, without its tags or entities; so does the author.
        assert_eq!(titles(&store, u, "borrowck", all()).await, ["Weekly"]);
        assert_eq!(titles(&store, u, "internals", all()).await, ["Weekly"]);
        assert!(titles(&store, u, "nbsp", all()).await.is_empty());
        assert!(titles(&store, u, "p b", all()).await.is_empty());
        assert_eq!(titles(&store, u, "ferris", all()).await, ["Hello"]);
        // No prefix matching (websearch syntax has no prefix operator).
        assert!(titles(&store, u, "rus", all()).await.is_empty());
        // Operators and stray syntax are just text, never an error.
        assert_eq!(
            titles(&store, u, "rust:* & !(fast <-> ''", all()).await,
            ["The Rust compiler is fast"]
        );
        assert!(titles(&store, u, "!(&:* <->", all()).await.is_empty());
        assert!(titles(&store, u, "%", all()).await.is_empty());
        // Blank search is no search.
        assert_eq!(titles(&store, u, "  ", all()).await.len(), 5);
    }

    #[sqlx::test(migrator = "crate::MIGRATOR")]
    async fn search_finds_chinese_and_japanese_substrings(pool: sqlx::PgPool) {
        let store = Store::from_pool(pool);
        let (u, feed, _) = setup(&store).await;
        let items = [
            text_item(1, 1, "今天的天气很好", None, None),
            text_item(2, 2, "Weekly", Some("東京の天気予報です"), None),
            text_item(3, 3, "Rust 入門", None, None),
            text_item(4, 4, "プログラミング言語の比較", None, None),
            text_item(5, 5, "News", None, Some("<p>机器学习的最新进展</p>")),
        ];
        store.insert_entries(feed, &items).await.unwrap();
        let all = EntryQuery::default;

        // Chinese (two characters, shorter than a trigram) inside a title.
        assert_eq!(titles(&store, u, "天气", all()).await, ["今天的天气很好"]);
        // Japanese inside a summary; terms are all required.
        assert_eq!(titles(&store, u, "天気", all()).await, ["Weekly"]);
        assert_eq!(titles(&store, u, "東京 天気", all()).await, ["Weekly"]);
        assert!(titles(&store, u, "大阪 天気", all()).await.is_empty());
        assert_eq!(
            titles(&store, u, "言語", all()).await,
            ["プログラミング言語の比較"]
        );
        assert_eq!(
            titles(&store, u, "プログラミング", all()).await,
            ["プログラミング言語の比較"]
        );
        // Mixed with Latin words; `-term` excludes.
        assert_eq!(titles(&store, u, "rust 入門", all()).await, ["Rust 入門"]);
        assert!(titles(&store, u, "天气 -今天", all()).await.is_empty());
        // Substrings come from title and summary only, not the body (see
        // migration 0003); a whole token of the body is still found.
        assert!(titles(&store, u, "学习", all()).await.is_empty());
        assert_eq!(
            titles(&store, u, "机器学习的最新进展", all()).await,
            ["News"]
        );
    }

    #[sqlx::test(migrator = "crate::MIGRATOR")]
    async fn cjk_exclusions_apply_to_word_matches_too(pool: sqlx::PgPool) {
        let store = Store::from_pool(pool);
        let (u, feed, _) = setup(&store).await;
        // "苹果" is a word of both titles; "手机" only a substring of the
        // first summary (one token "新款手机发布" to the word parser).
        let items = [
            text_item(1, 1, "苹果 新闻", Some("新款手机发布"), None),
            text_item(2, 2, "苹果 价格", Some("水果市场"), None),
        ];
        store.insert_entries(feed, &items).await.unwrap();
        let all = EntryQuery::default;
        assert_eq!(
            titles(&store, u, "苹果", all()).await,
            ["苹果 新闻", "苹果 价格"]
        );
        assert_eq!(titles(&store, u, "苹果 -手机", all()).await, ["苹果 价格"]);
        assert!(titles(&store, u, "苹果 -苹果", all()).await.is_empty());
    }

    #[sqlx::test(migrator = "crate::MIGRATOR")]
    async fn search_follows_the_list(pool: sqlx::PgPool) {
        let store = Store::from_pool(pool);
        let (a, feed, _) = setup(&store).await;
        let b = user(&store, "bravo").await.id;
        let folder = store.create_folder(a, None, "F", Some(2)).await.unwrap();
        let child = store
            .create_folder(a, Some(folder.id), "C", None)
            .await
            .unwrap();
        let nested = store
            .upsert_feed("https://nested.example/feed")
            .await
            .unwrap();
        store
            .subscribe(
                a,
                nested.id,
                &NewSubscription {
                    folder_id: Some(child.id),
                    view_type: 2,
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        // Only b follows this feed.
        let private = store.upsert_feed("https://b.example/feed").await.unwrap();
        store
            .subscribe(b, private.id, &NewSubscription::default())
            .await
            .unwrap();

        let top = store
            .insert_entries(feed, &[text_item(1, 1, "Rust at the top", None, None)])
            .await
            .unwrap();
        store
            .insert_entries(
                nested.id,
                &[text_item(2, 2, "Rust 入門 nested", None, None)],
            )
            .await
            .unwrap();
        store
            .insert_entries(
                private.id,
                &[text_item(3, 3, "Rust 入門 for b", None, None)],
            )
            .await
            .unwrap();

        let all = EntryQuery::default;
        assert_eq!(
            titles(&store, a, "rust", all()).await,
            ["Rust at the top", "Rust 入門 nested"]
        );
        assert_eq!(titles(&store, a, "入門", all()).await, ["Rust 入門 nested"]);
        // b sees only b's feed, by words and by substring.
        assert_eq!(titles(&store, b, "rust", all()).await, ["Rust 入門 for b"]);
        assert_eq!(titles(&store, b, "入門", all()).await, ["Rust 入門 for b"]);

        let by_feed = EntryQuery {
            feed_id: Some(feed),
            ..all()
        };
        assert_eq!(
            titles(&store, a, "rust", by_feed).await,
            ["Rust at the top"]
        );
        // a can't reach b's feed by naming it.
        let foreign = EntryQuery {
            feed_id: Some(private.id),
            ..all()
        };
        assert!(titles(&store, a, "rust", foreign).await.is_empty());
        // A folder covers its subfolders.
        let by_folder = EntryQuery {
            folder_id: Some(folder.id),
            ..all()
        };
        assert_eq!(
            titles(&store, a, "rust", by_folder).await,
            ["Rust 入門 nested"]
        );
        let by_view = EntryQuery {
            view_type: Some(2),
            ..all()
        };
        assert_eq!(
            titles(&store, a, "rust", by_view).await,
            ["Rust 入門 nested"]
        );

        let star = EntryStatePatch {
            starred: Some(true),
            ..Default::default()
        };
        store.set_entry_state(a, &top, star, true).await.unwrap();
        let starred = EntryQuery {
            starred_only: true,
            ..all()
        };
        assert_eq!(
            titles(&store, a, "rust", starred).await,
            ["Rust at the top"]
        );
        let later = EntryQuery {
            read_later_only: true,
            ..all()
        };
        assert!(titles(&store, a, "rust", later).await.is_empty());
    }

    #[sqlx::test(migrator = "crate::MIGRATOR")]
    async fn search_pages_with_the_cursor(pool: sqlx::PgPool) {
        let store = Store::from_pool(pool);
        let (u, feed, _) = setup(&store).await;
        let items: Vec<NewEntry> = (0..9)
            .map(|n| {
                let title = if n % 2 == 0 {
                    "Rust news"
                } else {
                    "Other news"
                };
                text_item(n, i64::from(n), &format!("{title} {n}"), None, None)
            })
            .collect();
        store.insert_entries(feed, &items).await.unwrap();

        let mut seen = Vec::new();
        let mut before = None;
        loop {
            let page = store
                .entries(
                    u,
                    &EntryQuery {
                        search: Some("rust".into()),
                        before,
                        limit: 2,
                        ..Default::default()
                    },
                )
                .await
                .unwrap();
            let Some(last) = page.last() else { break };
            before = Some((last.sort_at, last.id));
            seen.extend(page.into_iter().map(|e| e.title.unwrap()));
        }
        assert_eq!(
            seen,
            [
                "Rust news 0",
                "Rust news 2",
                "Rust news 4",
                "Rust news 6",
                "Rust news 8"
            ]
        );
    }

    #[sqlx::test(migrator = "crate::MIGRATOR")]
    async fn rule_effects_and_hidden_entries(pool: sqlx::PgPool) {
        let store = Store::from_pool(pool);
        let (a, feed, sub) = setup(&store).await;
        let b = user(&store, "bravo").await.id;
        store
            .subscribe(b, feed, &NewSubscription::default())
            .await
            .unwrap();
        let now = Utc::now();
        let ids = store
            .insert_entries(feed, &[item(1, now), item(2, now), item(3, now)])
            .await
            .unwrap();

        // a's rules: read + star the first, hide the second (listed twice,
        // merged into one row).
        let written = store
            .apply_rule_effects(
                a,
                &[
                    RuleEffect {
                        entry_id: ids[0],
                        read: true,
                        star: true,
                        ..Default::default()
                    },
                    RuleEffect {
                        entry_id: ids[1],
                        hide: true,
                        ..Default::default()
                    },
                    RuleEffect {
                        entry_id: ids[1],
                        read_later: true,
                        ..Default::default()
                    },
                    RuleEffect {
                        entry_id: ids[2],
                        ..Default::default()
                    },
                ],
            )
            .await
            .unwrap();
        assert_eq!(written, vec![ids[0], ids[1]]);
        let all = EntryQuery {
            limit: 10,
            ..Default::default()
        };
        let listed: Vec<i64> = store
            .entries(a, &all)
            .await
            .unwrap()
            .iter()
            .map(|e| e.id)
            .collect();
        assert!(!listed.contains(&ids[1]), "hidden entries leave the list");
        assert_eq!(listed.len(), 2);
        // Hidden and read entries don't count as unread.
        assert_eq!(store.subscription(a, sub).await.unwrap().unread_count, 1);
        // Still readable by id, with the hidden time.
        let hidden = store.entry(a, ids[1]).await.unwrap();
        assert!(hidden.hidden_at.is_some());
        assert!(hidden.summary.read_later_at.is_some());
        // Mark all as read leaves hidden entries alone.
        assert_eq!(
            store
                .mark_read(
                    a,
                    MarkReadScope::All,
                    MarkReadBounds::default(),
                    HiddenFeeds::Exclude
                )
                .await
                .unwrap(),
            vec![ids[2]]
        );

        // b's state is untouched.
        assert_eq!(store.entries(b, &all).await.unwrap().len(), 3);
        let b_sub = store.subscription_for_feed(b, feed).await.unwrap().unwrap();
        assert_eq!(b_sub.unread_count, 3);

        // Scans skip hidden entries and honour filters and cursors.
        let scan = ScanQuery {
            limit: 10,
            ..Default::default()
        };
        assert_eq!(store.scan_entries(a, &scan).await.unwrap().len(), 2);
        let feed_b = ScanQuery {
            feed_id: Some(feed),
            limit: 2,
            ..Default::default()
        };
        let page = store.scan_entries(b, &feed_b).await.unwrap();
        assert_eq!(page.len(), 2);
        assert!(page[0].content_html.is_none());
        let last = &page[1].summary;
        let rest = store
            .scan_entries(
                b,
                &ScanQuery {
                    before: Some((last.sort_at, last.id)),
                    ..feed_b.clone()
                },
            )
            .await
            .unwrap();
        assert_eq!(rest.len(), 1);

        // A stranger can't touch any of it; a can un-hide.
        let c = user(&store, "charlie").await.id;
        assert!(
            store
                .set_hidden(c, &ids, true, true)
                .await
                .unwrap()
                .is_empty()
        );
        assert!(
            store
                .apply_rule_effects(
                    c,
                    &[RuleEffect {
                        entry_id: ids[0],
                        read: true,
                        ..Default::default()
                    }]
                )
                .await
                .unwrap()
                .is_empty()
        );
        assert_eq!(
            store.set_hidden(a, &[ids[1]], false, true).await.unwrap(),
            vec![ids[1]]
        );
        assert_eq!(store.entries(a, &all).await.unwrap().len(), 3);

        // Rule data is loaded once for all users.
        let data = store.rule_entries(&ids).await.unwrap();
        assert_eq!(data.len(), 3);
        assert_eq!(data[0].title.as_deref(), Some("Item 1"));
    }
}
