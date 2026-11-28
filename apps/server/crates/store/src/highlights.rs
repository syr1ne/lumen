//! Highlights: passages a user marked in an entry, with a colour and an
//! optional note. Every method is scoped to one user; a user can highlight
//! only entries they can see, and a highlight keeps its entry visible to them
//! (see `entries::VISIBLE_TO_USER_1`).
//!
//! The server stores the anchor the client sends (quote, context, offsets,
//! which text it was made on) and never interprets it: finding the passage
//! again in the article is the client's job.

use chrono::{DateTime, Utc};
use serde::Serialize;
use sqlx::{Postgres, QueryBuilder};

use crate::{HiddenFeeds, Store, StoreError, StoreResult};

/// The colours a highlight can have; the first is the default.
pub const HIGHLIGHT_COLORS: [&str; 5] = ["yellow", "green", "blue", "pink", "purple"];
/// The longest passage, in characters.
pub const MAX_QUOTE_CHARS: usize = 5_000;
/// Context kept before and after a passage, in characters.
pub const MAX_CONTEXT_CHARS: usize = 64;
/// The longest note, in characters.
pub const MAX_NOTE_CHARS: usize = 10_000;
/// Most highlights in one entry.
pub const MAX_PER_ENTRY: i64 = 500;
/// Most highlights one user may keep.
pub const MAX_PER_USER: i64 = 50_000;

/// Which text of the entry a highlight was made on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, serde::Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum HighlightBody {
    /// The text the feed sent.
    Feed,
    /// The full text fetched from the website.
    Full,
}

impl HighlightBody {
    fn as_str(self) -> &'static str {
        match self {
            HighlightBody::Feed => "feed",
            HighlightBody::Full => "full",
        }
    }
}

impl TryFrom<String> for HighlightBody {
    type Error = StoreError;

    fn try_from(s: String) -> Result<Self, StoreError> {
        match s.as_str() {
            "feed" => Ok(HighlightBody::Feed),
            "full" => Ok(HighlightBody::Full),
            other => Err(StoreError::Invalid(format!(
                "unknown highlight body {other}"
            ))),
        }
    }
}

/// One highlight.
#[derive(Debug, Clone, PartialEq, Serialize, sqlx::FromRow)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Highlight {
    pub id: i64,
    pub entry_id: i64,
    /// The text it was made on.
    #[sqlx(try_from = "String")]
    pub body: HighlightBody,
    /// The passage, whitespace collapsed.
    pub quote: String,
    /// Up to 64 characters of text just before the passage.
    pub prefix: String,
    /// Up to 64 characters of text just after it.
    pub suffix: String,
    /// Where the passage starts in the article's text (whitespace collapsed,
    /// UTF-16 units).
    pub start_offset: i32,
    /// Where it ends (exclusive).
    pub end_offset: i32,
    /// `yellow`, `green`, `blue`, `pink` or `purple`.
    pub color: String,
    /// The note; empty when there is none.
    pub note: String,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// A highlight with the entry it belongs to (the Highlights view).
#[derive(Debug, Clone, PartialEq, Serialize, sqlx::FromRow)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct ListedHighlight {
    #[sqlx(flatten)]
    #[serde(flatten)]
    pub highlight: Highlight,
    pub feed_id: i64,
    /// Your name for the feed (its own title, or its address).
    pub feed_title: String,
    pub entry_title: Option<String>,
    pub entry_url: Option<String>,
    pub published_at: Option<DateTime<Utc>>,
}

/// A new highlight, already checked by the API.
#[derive(Debug, Clone)]
pub struct NewHighlight {
    pub body: HighlightBody,
    pub quote: String,
    pub prefix: String,
    pub suffix: String,
    pub start_offset: i32,
    pub end_offset: i32,
    pub color: String,
    pub note: String,
}

/// What a change sets; `None` keeps the current value.
#[derive(Debug, Clone, Default)]
pub struct HighlightPatch {
    pub color: Option<String>,
    pub note: Option<String>,
}

/// Which highlights to list, newest first.
#[derive(Debug, Clone, Default)]
pub struct HighlightQuery {
    /// Words in the passage, the note or the entry's title (all must
    /// appear, in any case).
    pub search: Option<String>,
    pub feed_id: Option<i64>,
    /// Only highlights in entries of the user's subscriptions of this
    /// category (`view_type`); an entry of a feed they no longer follow
    /// has no category and is left out.
    pub view: Option<i16>,
    /// Only highlights older than this one (the cursor).
    pub before_id: Option<i64>,
    pub limit: i64,
    /// Highlights in hidden feeds' entries (left out unless unlocked).
    pub hidden: HiddenFeeds,
}

const COLUMNS: &str = "h.id, h.entry_id, h.body, h.quote, h.prefix, h.suffix, h.start_offset,
    h.end_offset, h.color, h.note, h.created_at, h.updated_at";

/// `%term%` for ILIKE, with the pattern characters escaped.
fn like_pattern(term: &str) -> String {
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

/// Most words a search uses.
const MAX_SEARCH_WORDS: usize = 8;

impl Store {
    /// The user's highlights in an entry they can see, in reading order.
    pub async fn entry_highlights(
        &self,
        user_id: i64,
        entry_id: i64,
    ) -> StoreResult<Vec<Highlight>> {
        self.ensure_visible(user_id, entry_id).await?;
        Ok(sqlx::query_as(sql!(
            "SELECT {COLUMNS} FROM highlights h WHERE h.user_id = $1 AND h.entry_id = $2
             ORDER BY h.start_offset, h.id"
        ))
        .bind(user_id)
        .bind(entry_id)
        .fetch_all(&self.pool)
        .await?)
    }

    /// Highlights a passage of an entry the user can see. Fails with
    /// [`StoreError::Invalid`] past [`MAX_PER_ENTRY`] or [`MAX_PER_USER`].
    pub async fn create_highlight(
        &self,
        user_id: i64,
        entry_id: i64,
        new: &NewHighlight,
    ) -> StoreResult<Highlight> {
        self.ensure_visible(user_id, entry_id).await?;
        // The counts are checked in the INSERT itself, so parallel requests
        // can't go far past them.
        let row: Option<Highlight> = sqlx::query_as(sql!(
            "INSERT INTO highlights AS h
                 (user_id, entry_id, body, quote, prefix, suffix, start_offset, end_offset,
                  color, note)
             SELECT $1, $2, $3, $4, $5, $6, $7, $8, $9, $10
             WHERE (SELECT count(*) FROM highlights WHERE user_id = $1 AND entry_id = $2) < $11
               AND (SELECT count(*) FROM highlights WHERE user_id = $1) < $12
             RETURNING {COLUMNS}"
        ))
        .bind(user_id)
        .bind(entry_id)
        .bind(new.body.as_str())
        .bind(&new.quote)
        .bind(&new.prefix)
        .bind(&new.suffix)
        .bind(new.start_offset)
        .bind(new.end_offset)
        .bind(&new.color)
        .bind(&new.note)
        .bind(MAX_PER_ENTRY)
        .bind(MAX_PER_USER)
        .fetch_optional(&self.pool)
        .await?;
        row.ok_or_else(|| {
            StoreError::Invalid(format!(
                "at most {MAX_PER_ENTRY} highlights in an entry and {MAX_PER_USER} in all"
            ))
        })
    }

    /// The entry a highlight of the user's is on.
    pub async fn highlight_entry_id(&self, user_id: i64, id: i64) -> StoreResult<i64> {
        sqlx::query_scalar("SELECT entry_id FROM highlights WHERE id = $2 AND user_id = $1")
            .bind(user_id)
            .bind(id)
            .fetch_optional(&self.pool)
            .await?
            .ok_or(StoreError::NotFound)
    }

    /// Changes a highlight's colour or note.
    pub async fn update_highlight(
        &self,
        user_id: i64,
        id: i64,
        patch: &HighlightPatch,
    ) -> StoreResult<Highlight> {
        Ok(sqlx::query_as(sql!(
            "UPDATE highlights AS h SET
                 color = COALESCE($3, h.color),
                 note = COALESCE($4, h.note),
                 updated_at = now()
             WHERE h.id = $2 AND h.user_id = $1
             RETURNING {COLUMNS}"
        ))
        .bind(user_id)
        .bind(id)
        .bind(patch.color.as_deref())
        .bind(patch.note.as_deref())
        .fetch_one(&self.pool)
        .await?)
    }

    /// Deletes a highlight; returns its entry's id.
    pub async fn delete_highlight(&self, user_id: i64, id: i64) -> StoreResult<i64> {
        Ok(sqlx::query_scalar(
            "DELETE FROM highlights WHERE id = $2 AND user_id = $1 RETURNING entry_id",
        )
        .bind(user_id)
        .bind(id)
        .fetch_one(&self.pool)
        .await?)
    }

    /// The user's highlights with their entries, newest first.
    pub async fn highlights(
        &self,
        user_id: i64,
        q: &HighlightQuery,
    ) -> StoreResult<Vec<ListedHighlight>> {
        let mut qb = QueryBuilder::<Postgres>::new("SELECT ");
        qb.push(COLUMNS).push(
            ", e.feed_id,
             COALESCE(NULLIF(s.custom_title, ''), NULLIF(f.title, ''), f.url) AS feed_title,
             e.title AS entry_title, e.url AS entry_url, e.published_at
             FROM highlights h
             JOIN entries e ON e.id = h.entry_id
             JOIN feeds f ON f.id = e.feed_id
             LEFT JOIN subscriptions s ON s.feed_id = e.feed_id AND s.user_id = h.user_id
             WHERE h.user_id = ",
        );
        qb.push_bind(user_id);
        q.hidden.push(&mut qb, user_id);
        if let Some(feed_id) = q.feed_id {
            qb.push(" AND e.feed_id = ").push_bind(feed_id);
        }
        if let Some(view) = q.view {
            qb.push(" AND s.view_type = ").push_bind(view);
        }
        if let Some(before) = q.before_id {
            qb.push(" AND h.id < ").push_bind(before);
        }
        if let Some(search) = q.search.as_deref() {
            for word in search.split_whitespace().take(MAX_SEARCH_WORDS) {
                let pattern = like_pattern(word);
                qb.push(" AND (h.quote ILIKE ")
                    .push_bind(pattern.clone())
                    .push(" OR h.note ILIKE ")
                    .push_bind(pattern.clone())
                    .push(" OR COALESCE(e.title, '') ILIKE ")
                    .push_bind(pattern)
                    .push(")");
            }
        }
        qb.push(" ORDER BY h.id DESC LIMIT ")
            .push_bind(q.limit.clamp(1, MAX_PER_USER));
        Ok(qb.build_query_as().fetch_all(&self.pool).await?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{NewEntry, NewSubscription, test_support::user};

    async fn setup(store: &Store) -> (i64, i64, i64, Vec<i64>) {
        let a = user(store, "a@example.com").await.id;
        let b = user(store, "b@example.com").await.id;
        let feed = store.upsert_feed("https://example.com/feed").await.unwrap();
        store
            .subscribe(a, feed.id, &NewSubscription::default())
            .await
            .unwrap();
        let items: Vec<NewEntry> = (1..=2)
            .map(|n| NewEntry {
                guid: format!("e-{n}"),
                dedupe_hash: format!("e-{n}"),
                title: Some(format!("Story {n}")),
                published_at: Some(Utc::now()),
                ..Default::default()
            })
            .collect();
        let ids = store.insert_entries(feed.id, &items).await.unwrap();
        (a, b, feed.id, ids)
    }

    fn new(quote: &str, start: i32) -> NewHighlight {
        NewHighlight {
            body: HighlightBody::Feed,
            quote: quote.into(),
            prefix: "before ".into(),
            suffix: " after".into(),
            start_offset: start,
            end_offset: start + quote.encode_utf16().count() as i32,
            color: "yellow".into(),
            note: String::new(),
        }
    }

    #[sqlx::test(migrator = "crate::MIGRATOR")]
    async fn create_list_update_delete(pool: sqlx::PgPool) {
        let store = Store::from_pool(pool);
        let (a, _, feed, ids) = setup(&store).await;
        let second = store
            .create_highlight(a, ids[0], &new("second passage", 40))
            .await
            .unwrap();
        let first = store
            .create_highlight(a, ids[0], &new("first passage", 3))
            .await
            .unwrap();
        assert_eq!(first.body, HighlightBody::Feed);
        assert_eq!(first.prefix, "before ");

        // Reading order in an entry.
        let list = store.entry_highlights(a, ids[0]).await.unwrap();
        assert_eq!(
            list.iter().map(|h| h.id).collect::<Vec<_>>(),
            vec![first.id, second.id]
        );

        let changed = store
            .update_highlight(
                a,
                first.id,
                &HighlightPatch {
                    color: Some("blue".into()),
                    note: Some("A note".into()),
                },
            )
            .await
            .unwrap();
        assert_eq!(
            (changed.color.as_str(), changed.note.as_str()),
            ("blue", "A note")
        );
        assert!(changed.updated_at >= first.updated_at);
        // Only the note: the colour stays.
        let noted = store
            .update_highlight(
                a,
                first.id,
                &HighlightPatch {
                    note: Some(String::new()),
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        assert_eq!((noted.color.as_str(), noted.note.as_str()), ("blue", ""));

        // Everything, newest first, with the entry.
        let all = store
            .highlights(
                a,
                &HighlightQuery {
                    limit: 10,
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        assert_eq!(all.len(), 2);
        assert_eq!(all[0].highlight.id, first.id);
        assert_eq!(all[0].feed_id, feed);
        assert_eq!(all[0].entry_title.as_deref(), Some("Story 1"));
        assert_eq!(all[0].feed_title, "https://example.com/feed");
        // Paging by id.
        let older = store
            .highlights(
                a,
                &HighlightQuery {
                    before_id: Some(first.id),
                    limit: 10,
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        assert_eq!(older.len(), 1);
        assert_eq!(older[0].highlight.id, second.id);

        assert_eq!(store.delete_highlight(a, first.id).await.unwrap(), ids[0]);
        assert!(matches!(
            store.delete_highlight(a, first.id).await,
            Err(StoreError::NotFound)
        ));
        assert_eq!(store.entry_highlights(a, ids[0]).await.unwrap().len(), 1);
    }

    #[sqlx::test(migrator = "crate::MIGRATOR")]
    async fn search_and_feed_filter(pool: sqlx::PgPool) {
        let store = Store::from_pool(pool);
        let (a, _, feed, ids) = setup(&store).await;
        let other = store
            .upsert_feed("https://example.org/other")
            .await
            .unwrap();
        store
            .subscribe(
                a,
                other.id,
                &NewSubscription {
                    view_type: 3,
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        let elsewhere = store
            .insert_entries(
                other.id,
                &[NewEntry {
                    guid: "o".into(),
                    dedupe_hash: "o".into(),
                    title: Some("Elsewhere".into()),
                    ..Default::default()
                }],
            )
            .await
            .unwrap();
        let mut noted = new("The quick brown fox", 0);
        noted.note = "remember 100% of this".into();
        store.create_highlight(a, ids[0], &noted).await.unwrap();
        store
            .create_highlight(a, ids[1], &new("lazy dog", 0))
            .await
            .unwrap();
        store
            .create_highlight(a, elsewhere[0], &new("another fox", 0))
            .await
            .unwrap();
        let find = |search: &str, feed_id: Option<i64>| {
            let store = store.clone();
            let search = search.to_owned();
            async move {
                store
                    .highlights(
                        a,
                        &HighlightQuery {
                            search: Some(search),
                            feed_id,
                            limit: 10,
                            ..Default::default()
                        },
                    )
                    .await
                    .unwrap()
                    .into_iter()
                    .map(|h| h.highlight.quote)
                    .collect::<Vec<_>>()
            }
        };
        assert_eq!(find("FOX", None).await.len(), 2);
        assert_eq!(find("fox", Some(feed)).await, vec!["The quick brown fox"]);
        // Notes and entry titles count; every word must appear.
        assert_eq!(find("100%", None).await, vec!["The quick brown fox"]);
        assert_eq!(find("story 2", None).await, vec!["lazy dog"]);
        assert_eq!(find("fox elsewhere", None).await, vec!["another fox"]);
        // Pattern characters are literal.
        assert!(find("_", None).await.is_empty());
        assert_eq!(find("", None).await.len(), 3);
        // A category: the videos feed's highlight only, or the articles'.
        let in_view = |view: i16| {
            let store = store.clone();
            async move {
                store
                    .highlights(
                        a,
                        &HighlightQuery {
                            view: Some(view),
                            limit: 10,
                            ..Default::default()
                        },
                    )
                    .await
                    .unwrap()
                    .into_iter()
                    .map(|h| h.highlight.quote)
                    .collect::<Vec<_>>()
            }
        };
        assert_eq!(in_view(3).await, vec!["another fox"]);
        assert_eq!(in_view(0).await.len(), 2);
        assert!(in_view(2).await.is_empty());
    }

    #[sqlx::test(migrator = "crate::MIGRATOR")]
    async fn scoped_to_the_user(pool: sqlx::PgPool) {
        let store = Store::from_pool(pool);
        let (a, b, _, ids) = setup(&store).await;
        let h = store
            .create_highlight(a, ids[0], &new("mine", 0))
            .await
            .unwrap();
        // b doesn't follow the feed: can't see or highlight its entries.
        assert!(matches!(
            store.entry_highlights(b, ids[0]).await,
            Err(StoreError::NotFound)
        ));
        assert!(matches!(
            store.create_highlight(b, ids[0], &new("theirs", 0)).await,
            Err(StoreError::NotFound)
        ));
        assert!(matches!(
            store.create_highlight(a, 999_999, &new("nowhere", 0)).await,
            Err(StoreError::NotFound)
        ));
        // Nor change or delete a's.
        assert!(matches!(
            store
                .update_highlight(b, h.id, &HighlightPatch::default())
                .await,
            Err(StoreError::NotFound)
        ));
        assert!(matches!(
            store.delete_highlight(b, h.id).await,
            Err(StoreError::NotFound)
        ));
        let none = store
            .highlights(
                b,
                &HighlightQuery {
                    limit: 10,
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        assert!(none.is_empty());

        // Once b follows the feed they see only their own.
        let feed = store.upsert_feed("https://example.com/feed").await.unwrap();
        store
            .subscribe(b, feed.id, &NewSubscription::default())
            .await
            .unwrap();
        assert!(store.entry_highlights(b, ids[0]).await.unwrap().is_empty());
    }

    #[sqlx::test(migrator = "crate::MIGRATOR")]
    async fn per_entry_limit(pool: sqlx::PgPool) {
        let store = Store::from_pool(pool);
        let (a, _, _, ids) = setup(&store).await;
        sqlx::query(
            "INSERT INTO highlights (user_id, entry_id, quote, start_offset, end_offset)
             SELECT $1, $2, 'x', n, n + 1 FROM generate_series(1, $3) n",
        )
        .bind(a)
        .bind(ids[0])
        .bind(MAX_PER_ENTRY as i32)
        .execute(store.pool())
        .await
        .unwrap();
        assert!(matches!(
            store.create_highlight(a, ids[0], &new("one more", 0)).await,
            Err(StoreError::Invalid(_))
        ));
        // Another entry still takes them.
        store
            .create_highlight(a, ids[1], &new("fine", 0))
            .await
            .unwrap();
    }

    #[sqlx::test(migrator = "crate::MIGRATOR")]
    async fn highlights_keep_entries_after_unsubscribing(pool: sqlx::PgPool) {
        let store = Store::from_pool(pool);
        let (a, _, feed, ids) = setup(&store).await;
        store
            .create_highlight(a, ids[0], &new("keep me", 0))
            .await
            .unwrap();
        let sub: i64 =
            sqlx::query_scalar("SELECT id FROM subscriptions WHERE user_id = $1 AND feed_id = $2")
                .bind(a)
                .bind(feed)
                .fetch_one(store.pool())
                .await
                .unwrap();
        store.unsubscribe(a, sub).await.unwrap();
        // Nobody follows the feed, but a highlight keeps it and the entry.
        assert_eq!(store.delete_orphan_feeds().await.unwrap(), 0);
        let entry = store.entry(a, ids[0]).await.unwrap();
        assert_eq!(entry.summary.subscription_id, None);
        assert_eq!(store.entry_highlights(a, ids[0]).await.unwrap().len(), 1);
        // The entry without highlights is gone from view.
        assert!(matches!(
            store.entry(a, ids[1]).await,
            Err(StoreError::NotFound)
        ));
    }

    #[sqlx::test(migrator = "crate::MIGRATOR")]
    async fn retention_keeps_highlighted_entries(pool: sqlx::PgPool) {
        use chrono::Duration;

        use crate::{EntryStatePatch, retention::KEEP_PER_FEED};

        let store = Store::from_pool(pool);
        let a = user(&store, "a@example.com").await.id;
        let feed = store.upsert_feed("https://example.com/feed").await.unwrap();
        store
            .subscribe(a, feed.id, &NewSubscription::default())
            .await
            .unwrap();
        // Old, read entries past the newest KEEP_PER_FEED: all may go.
        let items: Vec<NewEntry> = (0..KEEP_PER_FEED + 3)
            .map(|i| NewEntry {
                guid: format!("g{i}"),
                dedupe_hash: format!("h{i}"),
                published_at: Some(Utc::now() - Duration::days(400) - Duration::minutes(i)),
                ..Default::default()
            })
            .collect();
        let ids = store.insert_entries(feed.id, &items).await.unwrap();
        sqlx::query("UPDATE entries SET inserted_at = sort_at WHERE id = ANY($1)")
            .bind(&ids)
            .execute(store.pool())
            .await
            .unwrap();
        store
            .set_entry_state(
                a,
                &ids,
                EntryStatePatch {
                    read: Some(true),
                    ..Default::default()
                },
                true,
            )
            .await
            .unwrap();
        let oldest = *ids.last().unwrap();
        store
            .create_highlight(a, oldest, &new("worth keeping", 0))
            .await
            .unwrap();
        let gone = store
            .purge_read_entries(Utc::now() - Duration::days(30), 10_000)
            .await
            .unwrap();
        assert_eq!(gone, 2, "the highlighted one stays");
        assert_eq!(store.entry_highlights(a, oldest).await.unwrap().len(), 1);
    }
}
