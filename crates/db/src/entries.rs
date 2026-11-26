//! Entry repository: dedupe-on-insert, timeline queries with keyset pagination,
//! read/star/read-later state, scoped mark-as-read, and FTS5 search.

use serde::Serialize;
use sha2::{Digest, Sha256};
use sqlx::{AssertSqlSafe, QueryBuilder, Sqlite};

pub use lumen_types::{
    EntryPage, EntryQuery, EntryStatePatch, Filter, MarkReadRequest, Scope, SearchHit,
};

use crate::{Db, DbError, DbResult, Entry, EntrySummary, NewEntry, SortOrder, now_ms};

/// Leaves out short vertical videos; the SQL twin of
/// `lumen_types::is_short_video` (keep them in step). The `LIKE` on the
/// media column skips the JSON walk for entries without a duration.
const SHORTS_SQL: &str = " AND NOT (
    LOWER(COALESCE(e.url, '')) LIKE '%youtube.com/shorts/%'
    OR LOWER(COALESCE(e.url, '')) LIKE '%youtu.be/shorts/%'
    OR (e.media_json LIKE '%\"duration_secs\"%' AND EXISTS (
        SELECT 1 FROM json_each(e.media_json) m
        WHERE json_extract(m.value, '$.kind') = 'video'
          AND json_extract(m.value, '$.height') > json_extract(m.value, '$.width')
          AND json_extract(m.value, '$.duration_secs') <= 180)))";

const SUMMARY_COLS: &str = "e.id, e.feed_id, e.inbox_id, e.url, e.title, e.author, e.author_avatar,
    e.description, e.published_at, e.inserted_at, e.media_json AS media,
    e.attachments_json AS attachments, NULL AS content, e.read_at, e.starred_at, e.read_later_at,
    pb.position_secs AS play_position, pb.completed_at AS play_completed_at";

/// Joined wherever `SUMMARY_COLS` is selected.
const PLAYBACK_JOIN: &str = "LEFT JOIN playback pb ON pb.entry_id = e.id";

/// The entry's feed (`f`) and inbox (`i`), which listing conditions read.
const SOURCE_JOINS: &str =
    "LEFT JOIN feeds f ON f.id = e.feed_id LEFT JOIN inboxes i ON i.id = e.inbox_id";

/// Which entries a search may return.
#[derive(Debug, Clone, PartialEq)]
pub enum SearchScope {
    /// Every visible entry the user has.
    Library,
    /// The entries [`Db::list_entries`] lists for this query (its paging and
    /// sort don't apply). Smart folders are resolved by the engine into
    /// [`SearchScope::Among`].
    Listing(EntryQuery),
    /// Only these entries.
    Among(Vec<i64>),
}

impl SearchScope {
    pub(crate) fn joins(&self) -> &'static str {
        match self {
            Self::Listing(_) => SOURCE_JOINS,
            Self::Library | Self::Among(_) => "",
        }
    }
}

/// Appends `AND <col> IN <entries matching text>`, if the text has any terms.
fn push_fts_match(qb: &mut QueryBuilder<Sqlite>, col: &str, text: &str) {
    if let Some(fts) = to_fts_query(text) {
        qb.push(format!(
            " AND {col} IN (SELECT rowid FROM entries_fts WHERE entries_fts MATCH "
        ))
        .push_bind(fts)
        .push(")");
    }
}

/// Appends `AND e.id IN (ids)`; `ids` must not be empty.
fn push_ids(qb: &mut QueryBuilder<Sqlite>, ids: &[i64]) {
    debug_assert!(!ids.is_empty());
    qb.push(" AND e.id IN (");
    let mut sep = qb.separated(", ");
    for id in ids {
        sep.push_bind(*id);
    }
    qb.push(")");
}

const ENTRY_COLS: &str = "id, feed_id, inbox_id, guid, url, title, author, author_url,
    author_avatar, language, description,
    content_html, content_readable, published_at, inserted_at, media_json AS media,
    attachments_json AS attachments, categories_json AS categories,
    extra_links_json AS extra_links, read_at, starred_at,
    read_later_at, hidden, ai_summary, extracted_at, open_mode,
    (SELECT position_secs FROM playback WHERE entry_id = entries.id) AS play_position,
    (SELECT completed_at FROM playback WHERE entry_id = entries.id) AS play_completed_at";

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
struct SearchRow {
    #[sqlx(flatten)]
    entry: EntrySummary,
    snippet: String,
}

/// Result of inserting a batch of parsed entries.
#[derive(Debug, Clone, Default)]
pub struct InsertOutcome {
    pub inserted: Vec<i64>,
    pub updated: usize,
}

pub fn dedupe_hash(url: Option<&str>, title: Option<&str>) -> String {
    let mut h = Sha256::new();
    h.update(url.unwrap_or("").trim().as_bytes());
    h.update([0u8]);
    h.update(title.unwrap_or("").trim().as_bytes());
    hex::encode(h.finalize())
}

/// Set (`on`) or clear one of the timestamp flags (`read_at`, `starred_at`,
/// `read_later_at`) on the user's entries among `ids`.
async fn set_flag(
    tx: &mut sqlx::Transaction<'_, Sqlite>,
    uid: i64,
    col: &'static str,
    on: bool,
    now: i64,
    ids: &[i64],
) -> DbResult<u64> {
    debug_assert!(["read_at", "starred_at", "read_later_at"].contains(&col));
    let mut qb: QueryBuilder<Sqlite> = QueryBuilder::new(format!("UPDATE entries SET {col} = "));
    if on {
        qb.push(format!("COALESCE({col}, "))
            .push_bind(now)
            .push(")");
    } else {
        qb.push("NULL");
    }
    qb.push(" WHERE user_id = ")
        .push_bind(uid)
        .push(" AND id IN (");
    let mut sep = qb.separated(", ");
    for id in ids {
        sep.push_bind(*id);
    }
    qb.push(")");
    Ok(qb.build().execute(&mut **tx).await?.rows_affected())
}

pub fn encode_cursor(ts: i64, id: i64) -> String {
    format!("{ts}_{id}")
}
pub fn decode_cursor(s: &str) -> DbResult<(i64, i64)> {
    let (a, b) = s
        .split_once('_')
        .ok_or_else(|| DbError::Invalid("bad cursor".into()))?;
    Ok((
        a.parse()
            .map_err(|_| DbError::Invalid("bad cursor".into()))?,
        b.parse()
            .map_err(|_| DbError::Invalid("bad cursor".into()))?,
    ))
}

/// Appends `AND <scope condition>` for a query aliased `e` (entries) joined to `f` (feeds).
fn push_scope(qb: &mut QueryBuilder<Sqlite>, scope: Scope) {
    match scope {
        Scope::All => {}
        Scope::Feed(id) => {
            qb.push(" AND e.feed_id = ").push_bind(id);
        }
        Scope::Inbox(id) => {
            qb.push(" AND e.inbox_id = ").push_bind(id);
        }
        Scope::Folder(id) => {
            qb.push(
                " AND e.feed_id IN (SELECT fd.id FROM feeds fd WHERE fd.folder_id IN (
                    WITH RECURSIVE sub(id) AS (SELECT ",
            )
            .push_bind(id)
            .push(
                " UNION ALL SELECT fo.id FROM folders fo JOIN sub ON fo.parent_id = sub.id)
                  SELECT id FROM sub))",
            );
        }
        Scope::View(v) => {
            qb.push(" AND COALESCE(f.view_type, i.view_type) = ")
                .push_bind(v.as_i64());
        }
        Scope::List(id) => {
            qb.push(" AND e.feed_id IN (SELECT lf.feed_id FROM list_feeds lf WHERE lf.list_id = ")
                .push_bind(id)
                .push(")");
        }
    }
}

impl Db {
    /// Insert parsed entries for a feed, skipping duplicates by GUID and by
    /// URL+title hash. Existing entries whose content changed are updated in place
    /// (read/star state is preserved).
    pub async fn insert_feed_entries(
        &self,
        feed_id: i64,
        entries: &[NewEntry],
    ) -> DbResult<InsertOutcome> {
        self.insert_entries(Some(feed_id), None, entries).await
    }

    pub async fn insert_inbox_entries(
        &self,
        inbox_id: i64,
        entries: &[NewEntry],
    ) -> DbResult<InsertOutcome> {
        self.insert_entries(None, Some(inbox_id), entries).await
    }

    async fn insert_entries(
        &self,
        feed_id: Option<i64>,
        inbox_id: Option<i64>,
        entries: &[NewEntry],
    ) -> DbResult<InsertOutcome> {
        let now = now_ms();
        let mut out = InsertOutcome::default();
        let mut tx = self.pool.begin().await?;
        // Entries belong to the owner of their feed or inbox.
        let owner: Option<i64> = match (feed_id, inbox_id) {
            (Some(f), _) => sqlx::query_scalar("SELECT user_id FROM feeds WHERE id = ?")
                .bind(f)
                .fetch_optional(&mut *tx)
                .await?
                .flatten(),
            (None, Some(i)) => sqlx::query_scalar("SELECT user_id FROM inboxes WHERE id = ?")
                .bind(i)
                .fetch_optional(&mut *tx)
                .await?
                .flatten(),
            _ => None,
        };
        for e in entries {
            let hash = dedupe_hash(e.url.as_deref(), e.title.as_deref());
            let existing: Option<(i64, Option<String>, Option<String>)> = sqlx::query_as(
                "SELECT id, title, content_html FROM entries
                 WHERE feed_id IS ?1 AND inbox_id IS ?2 AND (guid = ?3 OR dedupe_hash = ?4)
                 LIMIT 1",
            )
            .bind(feed_id)
            .bind(inbox_id)
            .bind(&e.guid)
            .bind(&hash)
            .fetch_optional(&mut *tx)
            .await?;
            match existing {
                Some((id, title, content)) => {
                    if title != e.title || (e.content_html.is_some() && content != e.content_html) {
                        sqlx::query(
                            "UPDATE entries SET title = ?, description = ?, content_html = ?,
                                 author = COALESCE(?, author), media_json = ?, attachments_json = ?,
                                 extra_links_json = ?, media_probed_at = NULL
                             WHERE id = ?",
                        )
                        .bind(&e.title)
                        .bind(&e.description)
                        .bind(&e.content_html)
                        .bind(&e.author)
                        .bind(serde_json::to_string(&e.media)?)
                        .bind(serde_json::to_string(&e.attachments)?)
                        .bind(serde_json::to_string(&e.extra_links)?)
                        .bind(id)
                        .execute(&mut *tx)
                        .await?;
                        out.updated += 1;
                    }
                }
                None => {
                    let id = sqlx::query(
                        "INSERT INTO entries (user_id, feed_id, inbox_id, guid, dedupe_hash, url, title,
                             author, description, content_html, published_at, inserted_at,
                             media_json, attachments_json, categories_json, author_url,
                             author_avatar, language, extra_links_json)
                         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
                    )
                    .bind(owner)
                    .bind(feed_id)
                    .bind(inbox_id)
                    .bind(&e.guid)
                    .bind(&hash)
                    .bind(&e.url)
                    .bind(&e.title)
                    .bind(&e.author)
                    .bind(&e.description)
                    .bind(&e.content_html)
                    .bind(e.published_at)
                    .bind(now)
                    .bind(serde_json::to_string(&e.media)?)
                    .bind(serde_json::to_string(&e.attachments)?)
                    .bind(serde_json::to_string(&e.categories)?)
                    .bind(&e.author_url)
                    .bind(&e.author_avatar)
                    .bind(&e.language)
                    .bind(serde_json::to_string(&e.extra_links)?)
                    .execute(&mut *tx)
                    .await?
                    .last_insert_rowid();
                    out.inserted.push(id);
                }
            }
        }
        tx.commit().await?;
        Ok(out)
    }

    pub async fn entry(&self, id: i64) -> DbResult<Entry> {
        sqlx::query_as::<_, Entry>(AssertSqlSafe(format!(
            "SELECT {ENTRY_COLS} FROM entries WHERE id = ?"
        )))
        .bind(id)
        .fetch_optional(&self.pool)
        .await?
        .ok_or(DbError::NotFound)
    }

    /// The most recent entries (by id), including hidden ones, for rules.
    pub async fn latest_entries(&self, uid: i64, limit: i64) -> DbResult<Vec<Entry>> {
        Ok(sqlx::query_as(AssertSqlSafe(format!(
            "SELECT {ENTRY_COLS} FROM entries WHERE user_id = ? ORDER BY id DESC LIMIT ?"
        )))
        .bind(uid)
        .bind(limit.clamp(1, 100_000))
        .fetch_all(&self.pool)
        .await?)
    }

    /// Candidate entries for a smart folder, in timeline order after `cursor`.
    /// Rule conditions are applied by the caller; this narrows by unread,
    /// age, view, folder and full-text search (the folder's words and also
    /// `search`, when given). Returns (entry, sort ts).
    pub async fn smart_candidates(
        &self,
        uid: i64,
        sq: &lumen_types::SmartQuery,
        search: Option<&str>,
        sort: SortOrder,
        cursor: Option<(i64, i64)>,
        limit: i64,
    ) -> DbResult<Vec<(Entry, i64)>> {
        let ts = "COALESCE(entries.published_at, entries.inserted_at)";
        let desc = sort == SortOrder::Newest;
        let mut qb: QueryBuilder<Sqlite> = QueryBuilder::new(format!(
            "SELECT {ENTRY_COLS}, {ts} AS sort_ts FROM entries
             WHERE entries.hidden = 0 AND (entries.feed_id IS NULL OR NOT EXISTS
                (SELECT 1 FROM feeds f WHERE f.id = entries.feed_id AND f.unsubscribed_at IS NOT NULL))
             AND entries.user_id = "
        ));
        qb.push_bind(uid);
        if sq.unread_only {
            qb.push(" AND entries.read_at IS NULL");
        }
        if let Some(days) = sq.max_age_days {
            qb.push(format!(" AND {ts} >= "))
                .push_bind(now_ms() - days as i64 * 86_400_000);
        }
        if let Some(v) = sq.view {
            qb.push(
                " AND COALESCE((SELECT f.view_type FROM feeds f WHERE f.id = entries.feed_id),
                    (SELECT i.view_type FROM inboxes i WHERE i.id = entries.inbox_id)) = ",
            )
            .push_bind(v.as_i64());
        }
        if let Some(fid) = sq.folder_id {
            qb.push(
                " AND entries.feed_id IN (SELECT fd.id FROM feeds fd WHERE fd.folder_id IN (
                    WITH RECURSIVE sub(id) AS (SELECT ",
            )
            .push_bind(fid)
            .push(" UNION ALL SELECT fo.id FROM folders fo JOIN sub ON fo.parent_id = sub.id) SELECT id FROM sub))");
        }
        for text in [sq.search.as_deref(), search].into_iter().flatten() {
            push_fts_match(&mut qb, "entries.id", text);
        }
        if let Some((cts, cid)) = cursor {
            let op = if desc { "<" } else { ">" };
            // The plain bound lets SQLite seek on the sort index; the
            // row-value comparison breaks ties.
            qb.push(format!(" AND {ts} {op}= "))
                .push_bind(cts)
                .push(format!(" AND ({ts}, entries.id) {op} ("))
                .push_bind(cts)
                .push(", ")
                .push_bind(cid)
                .push(")");
        }
        let dir = if desc { "DESC" } else { "ASC" };
        qb.push(format!(" ORDER BY sort_ts {dir}, entries.id {dir} LIMIT "))
            .push_bind(limit);
        #[derive(sqlx::FromRow)]
        struct Row {
            #[sqlx(flatten)]
            entry: Entry,
            sort_ts: i64,
        }
        let rows: Vec<Row> = qb.build_query_as().fetch_all(&self.pool).await?;
        Ok(rows.into_iter().map(|r| (r.entry, r.sort_ts)).collect())
    }

    /// Appends the conditions that pick the entries `q` lists: its source,
    /// view, shorts and filter. The query is aliased `e` with `SOURCE_JOINS`.
    async fn push_listing(
        &self,
        qb: &mut QueryBuilder<Sqlite>,
        uid: i64,
        q: &EntryQuery,
    ) -> DbResult<()> {
        let scope = q.scope();
        push_scope(qb, scope);
        // A view combined with a feed/folder scope narrows that scope further.
        if let (Some(v), false) = (q.view, matches!(scope, Scope::View(_))) {
            qb.push(" AND COALESCE(f.view_type, i.view_type) = ")
                .push_bind(v.as_i64());
        }
        if q.hide_shorts {
            qb.push(SHORTS_SQL);
        }
        match q.filter {
            Filter::All | Filter::Unread => {
                if q.filter == Filter::Unread {
                    qb.push(" AND e.read_at IS NULL");
                }
                if !matches!(scope, Scope::Feed(_)) {
                    qb.push(" AND (f.id IS NULL OR f.unsubscribed_at IS NULL)");
                }
                // "Hide from timeline" (feed or inherited from a folder) applies to
                // the All timeline; opening the feed or folder still shows them.
                if matches!(scope, Scope::All | Scope::View(_)) {
                    let hidden = self.timeline_hidden_feed_ids(uid).await?;
                    if !hidden.is_empty() {
                        qb.push(" AND (e.feed_id IS NULL OR e.feed_id NOT IN (");
                        let mut sep = qb.separated(", ");
                        for id in hidden {
                            sep.push_bind(id);
                        }
                        qb.push("))");
                    }
                }
            }
            Filter::Starred => {
                qb.push(" AND e.starred_at IS NOT NULL");
            }
            Filter::ReadLater => {
                qb.push(" AND e.read_later_at IS NOT NULL");
            }
            Filter::History => {
                qb.push(" AND e.read_at IS NOT NULL");
            }
        }
        Ok(())
    }

    /// Appends the conditions of a search scope, for a query aliased `e`
    /// with `scope.joins()`. Returns `false` if the scope is empty.
    pub(crate) async fn push_search_scope(
        &self,
        qb: &mut QueryBuilder<Sqlite>,
        uid: i64,
        scope: &SearchScope,
    ) -> DbResult<bool> {
        match scope {
            SearchScope::Library => {}
            SearchScope::Listing(q) => self.push_listing(qb, uid, q).await?,
            SearchScope::Among(ids) if ids.is_empty() => return Ok(false),
            SearchScope::Among(ids) => push_ids(qb, ids),
        }
        Ok(true)
    }

    /// Timeline page. Uses keyset pagination on (sort timestamp, id) so deep
    /// pages stay O(log n).
    pub async fn list_entries(&self, uid: i64, q: &EntryQuery) -> DbResult<EntryPage> {
        let limit = q.limit.unwrap_or(50).clamp(1, 500);
        let ts_expr = match q.filter {
            Filter::Starred => "e.starred_at",
            Filter::ReadLater => "e.read_later_at",
            Filter::History => "e.read_at",
            _ => "COALESCE(e.published_at, e.inserted_at)",
        };
        // History is always newest-read first; otherwise honour the requested sort.
        let desc = q.filter == Filter::History || q.sort == SortOrder::Newest;

        let cols = if q.include_content {
            SUMMARY_COLS.replace(
                "NULL AS content",
                "COALESCE(e.content_html, e.content_readable) AS content",
            )
        } else {
            SUMMARY_COLS.to_string()
        };
        let mut qb: QueryBuilder<Sqlite> = QueryBuilder::new(format!(
            "SELECT {cols}, {ts_expr} AS sort_ts FROM entries e
             {PLAYBACK_JOIN} {SOURCE_JOINS}
             WHERE e.hidden = 0 AND e.user_id = "
        ));
        qb.push_bind(uid);
        self.push_listing(&mut qb, uid, q).await?;
        if let Some(c) = &q.cursor {
            let (ts, id) = decode_cursor(c)?;
            let op = if desc { "<" } else { ">" };
            // The plain bound lets SQLite seek on the sort index; the
            // row-value comparison breaks ties.
            qb.push(format!(" AND {ts_expr} {op}= "))
                .push_bind(ts)
                .push(format!(" AND ({ts_expr}, e.id) {op} ("))
                .push_bind(ts)
                .push(", ")
                .push_bind(id)
                .push(")");
        }
        let dir = if desc { "DESC" } else { "ASC" };
        qb.push(format!(" ORDER BY sort_ts {dir}, e.id {dir} LIMIT "))
            .push_bind(limit + 1);

        #[derive(sqlx::FromRow)]
        struct Row {
            #[sqlx(flatten)]
            entry: EntrySummary,
            sort_ts: i64,
        }
        let mut rows: Vec<Row> = qb.build_query_as().fetch_all(&self.pool).await?;
        let next_cursor = if rows.len() as i64 > limit {
            rows.truncate(limit as usize);
            rows.last().map(|r| encode_cursor(r.sort_ts, r.entry.id))
        } else {
            None
        };
        Ok(EntryPage {
            entries: rows.into_iter().map(|r| r.entry).collect(),
            next_cursor,
        })
    }

    /// Apply read / star / read-later changes. Returns the number of rows touched.
    pub async fn set_entry_state(&self, uid: i64, p: &EntryStatePatch) -> DbResult<u64> {
        if p.ids.is_empty() {
            return Ok(0);
        }
        let now = now_ms();
        let mut total = 0;
        let mut tx = self.pool.begin().await?;
        for (col, val) in [
            ("read_at", p.read),
            ("starred_at", p.starred),
            ("read_later_at", p.read_later),
        ] {
            let Some(on) = val else { continue };
            for chunk in p.ids.chunks(500) {
                total = total.max(set_flag(&mut tx, uid, col, on, now, chunk).await?);
            }
        }
        tx.commit().await?;
        Ok(total)
    }

    /// Mark everything unread in `scope` as read. Returns the affected ids so the
    /// caller can offer an undo.
    pub async fn mark_scope_read(&self, uid: i64, req: &MarkReadRequest) -> DbResult<Vec<i64>> {
        let mut qb: QueryBuilder<Sqlite> = QueryBuilder::new(format!(
            "SELECT e.id FROM entries e {SOURCE_JOINS}
             WHERE e.read_at IS NULL AND e.hidden = 0 AND e.user_id = "
        ));
        qb.push_bind(uid);
        push_scope(&mut qb, req.scope);
        if let Some(t) = req.older_than {
            qb.push(" AND COALESCE(e.published_at, e.inserted_at) < ")
                .push_bind(t);
        }
        if let Some(t) = req.newer_than {
            qb.push(" AND COALESCE(e.published_at, e.inserted_at) > ")
                .push_bind(t);
        }
        let ids: Vec<i64> = qb.build_query_scalar().fetch_all(&self.pool).await?;
        // One transaction for the whole scope: one commit instead of one per
        // chunk.
        let now = now_ms();
        let mut tx = self.pool.begin().await?;
        for chunk in ids.chunks(500) {
            set_flag(&mut tx, uid, "read_at", true, now, chunk).await?;
        }
        tx.commit().await?;
        Ok(ids)
    }

    pub async fn set_readable_content(&self, id: i64, html: &str) -> DbResult<()> {
        sqlx::query("UPDATE entries SET content_readable = ?, extracted_at = ? WHERE id = ?")
            .bind(html)
            .bind(now_ms())
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// Full-text search within `scope`, best match first. `query` is user
    /// text; it is turned into a safe FTS5 prefix query (each term quoted,
    /// last term prefix-matched).
    pub async fn search_entries(
        &self,
        uid: i64,
        query: &str,
        scope: &SearchScope,
        limit: i64,
    ) -> DbResult<Vec<SearchHit>> {
        let Some(fts) = to_fts_query(query) else {
            return Ok(vec![]);
        };
        let mut qb: QueryBuilder<Sqlite> = QueryBuilder::new(format!(
            "SELECT {SUMMARY_COLS},
                    snippet(entries_fts, -1, '<mark>', '</mark>', '…', 24) AS snippet
             FROM entries_fts JOIN entries e ON e.id = entries_fts.rowid
             {PLAYBACK_JOIN} {}
             WHERE entries_fts MATCH ",
            scope.joins()
        ));
        qb.push_bind(fts)
            .push(" AND e.hidden = 0 AND e.user_id = ")
            .push_bind(uid);
        if !self.push_search_scope(&mut qb, uid, scope).await? {
            return Ok(vec![]);
        }
        qb.push(" ORDER BY bm25(entries_fts, 10.0, 2.0, 4.0, 1.0, 3.0) LIMIT ")
            .push_bind(limit.clamp(1, 200));
        let rows: Vec<SearchRow> = qb.build_query_as().fetch_all(&self.pool).await?;
        Ok(rows
            .into_iter()
            .map(|r| SearchHit {
                entry: r.entry,
                snippet: r.snippet,
            })
            .collect())
    }

    /// Delete read, unstarred, non-read-later entries older than `cutoff_ms`.
    pub async fn purge_read_entries(&self, cutoff_ms: i64) -> DbResult<u64> {
        Ok(sqlx::query(
            "DELETE FROM entries WHERE read_at IS NOT NULL AND starred_at IS NULL
                 AND read_later_at IS NULL AND COALESCE(published_at, inserted_at) < ?",
        )
        .bind(cutoff_ms)
        .execute(&self.pool)
        .await?
        .rows_affected())
    }
}

/// Convert free text into a safe FTS5 query: every token is double-quoted
/// (so FTS syntax characters can't inject operators) and the last one gets a
/// prefix `*` for search-as-you-type.
pub fn to_fts_query(input: &str) -> Option<String> {
    let terms: Vec<String> = input
        .split_whitespace()
        .map(|t| {
            t.chars()
                .filter(|c| c.is_alphanumeric())
                .collect::<String>()
        })
        .filter(|t| !t.is_empty())
        .map(|t| format!("\"{t}\""))
        .collect();
    if terms.is_empty() {
        return None;
    }
    let mut q = terms.join(" ");
    q.push('*');
    Some(q)
}

impl Db {
    /// Clean up after unsubscribes: drop entries of unsubscribed feeds that are
    /// no longer starred or saved for later, then feeds with nothing left.
    pub async fn purge_unsubscribed(&self) -> DbResult<u64> {
        let mut tx = self.pool.begin().await?;
        let n = sqlx::query(
            "DELETE FROM entries WHERE starred_at IS NULL AND read_later_at IS NULL
                 AND feed_id IN (SELECT id FROM feeds WHERE unsubscribed_at IS NOT NULL)",
        )
        .execute(&mut *tx)
        .await?
        .rows_affected();
        sqlx::query(
            "DELETE FROM feeds WHERE unsubscribed_at IS NOT NULL
                 AND NOT EXISTS (SELECT 1 FROM entries e WHERE e.feed_id = feeds.id)",
        )
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(n)
    }
}

impl Db {
    /// Replace an entry's media list after probing (dimensions / blurhash).
    pub async fn set_probed_media(&self, id: i64, media: &[crate::Media]) -> DbResult<()> {
        sqlx::query("UPDATE entries SET media_json = ?, media_probed_at = ? WHERE id = ?")
            .bind(serde_json::to_string(media)?)
            .bind(now_ms())
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }
}
