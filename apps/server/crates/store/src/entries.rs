//! Entries (shared per feed) and each user's read / starred / read-later
//! state.
//!
//! A user can see an entry when they subscribe to its feed, or when they
//! starred it or saved it for later (so saved items survive unsubscribing).

use chrono::{DateTime, Utc};
use serde::Serialize;
use sqlx::{Postgres, QueryBuilder};

use crate::{Store, StoreResult};

/// An item to insert, already parsed and sanitised by `lumen-core`.
#[derive(Debug, Clone, Default)]
pub struct NewEntry {
    pub guid: String,
    /// A hash of the URL and title, used to skip items whose guid changed.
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
    /// are read in the list there); otherwise absent.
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
    /// Keyset cursor: only entries strictly after this `(sort_at, id)` in
    /// timeline order (that is, older).
    pub before: Option<(DateTime<Utc>, i64)>,
    pub limit: i64,
}

/// Which state flags to change; `None` leaves a flag as it is.
#[derive(Debug, Clone, Copy, Default)]
pub struct EntryStatePatch {
    pub read: Option<bool>,
    pub starred: Option<bool>,
    pub read_later: Option<bool>,
}

/// What "mark all as read" covers.
#[derive(Debug, Clone, Copy)]
pub enum MarkReadScope {
    All,
    Feed(i64),
    Folder(i64),
    View(i16),
}

const SUMMARY_COLUMNS: &str = "e.id, e.feed_id, s.id AS subscription_id,
    COALESCE(NULLIF(s.custom_title, ''), NULLIF(f.title, ''), f.url) AS feed_title,
    e.url, e.title, e.author, e.author_url, e.author_avatar, e.summary,
    CASE WHEN s.view_type = 1 THEN e.content_html END AS inline_html,
    e.published_at, e.sort_at, e.media,
    st.read_at, st.starred_at, st.read_later_at";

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
        .push(" WHERE (s.id IS NOT NULL OR st.starred_at IS NOT NULL OR st.read_later_at IS NOT NULL)");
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
    /// their timeline position. Returns the ids that were inserted.
    pub async fn insert_entries(
        &self,
        feed_id: i64,
        entries: &[NewEntry],
    ) -> StoreResult<Vec<i64>> {
        let mut tx = self.pool.begin().await?;
        let mut inserted = Vec::new();
        for entry in entries {
            let row: Option<(i64, bool)> = sqlx::query_as(
                "INSERT INTO entries AS e (feed_id, guid, dedupe_hash, url, title, author, summary,
                                      content_html, published_at, sort_at, media, attachments,
                                      categories, author_url, author_avatar, language, extra_links)
                 SELECT $1, $2, $3, $4, $5, $6, $7, $8, $9,
                        LEAST(COALESCE($9, now()), now()), $10, $11, $12, $13, $14, $15, $16
                 WHERE NOT EXISTS (SELECT 1 FROM entries
                                   WHERE feed_id = $1 AND dedupe_hash = $3 AND guid <> $2)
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
        tx.commit().await?;
        Ok(inserted)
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

    /// The user's timeline, newest first.
    pub async fn entries(&self, user_id: i64, q: &EntryQuery) -> StoreResult<Vec<EntrySummary>> {
        let saved = q.starred_only || q.read_later_only;
        let mut qb = QueryBuilder::new("SELECT ");
        qb.push(SUMMARY_COLUMNS);
        from_visible(&mut qb, user_id, !saved);
        if let Some(feed_id) = q.feed_id {
            qb.push(" AND e.feed_id = ").push_bind(feed_id);
        }
        if let Some(folder_id) = q.folder_id {
            push_folder_filter(&mut qb, user_id, folder_id);
        }
        if let Some(view) = q.view_type {
            qb.push(" AND s.view_type = ").push_bind(view);
        }
        if q.unread_only {
            qb.push(" AND st.read_at IS NULL");
        }
        if q.starred_only {
            qb.push(" AND st.starred_at IS NOT NULL");
        }
        if q.read_later_only {
            qb.push(" AND st.read_later_at IS NOT NULL");
        }
        if let Some((at, id)) = q.before {
            qb.push(" AND (e.sort_at, e.id) < (")
                .push_bind(at)
                .push(", ")
                .push_bind(id)
                .push(")");
        }
        qb.push(" ORDER BY e.sort_at DESC, e.id DESC LIMIT ")
            .push_bind(q.limit.clamp(1, 500));
        Ok(qb.build_query_as().fetch_all(&self.pool).await?)
    }

    /// One entry with its content, if the user can see it.
    pub async fn entry(&self, user_id: i64, id: i64) -> StoreResult<Entry> {
        let mut qb = QueryBuilder::new("SELECT ");
        qb.push(SUMMARY_COLUMNS).push(
            ", e.content_html, e.content_full, e.attachments, e.extra_links, e.categories,
                 e.language",
        );
        from_visible(&mut qb, user_id, false);
        qb.push(" AND e.id = ").push_bind(id);
        Ok(qb.build_query_as().fetch_one(&self.pool).await?)
    }

    /// Changes read / starred / read-later flags on entries the user can see.
    /// Returns the ids that were updated (unknown or hidden ids are skipped).
    pub async fn set_entry_state(
        &self,
        user_id: i64,
        ids: &[i64],
        patch: EntryStatePatch,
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
                                 AND (x.starred_at IS NOT NULL OR x.read_later_at IS NOT NULL)))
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
        .fetch_all(&self.pool)
        .await?)
    }

    /// Marks every unread entry in `scope` as read, up to `until` (default
    /// now), so entries that arrive while the user looks aren't swept up.
    /// Returns how many entries changed.
    pub async fn mark_read(
        &self,
        user_id: i64,
        scope: MarkReadScope,
        until: Option<DateTime<Utc>>,
    ) -> StoreResult<u64> {
        let mut qb = QueryBuilder::new(
            "INSERT INTO entry_states AS st (user_id, entry_id, read_at) SELECT ",
        );
        qb.push_bind(user_id)
            .push(", e.id, now() FROM entries e JOIN subscriptions s ON s.feed_id = e.feed_id AND s.user_id = ")
            .push_bind(user_id)
            .push(" WHERE e.sort_at <= COALESCE(")
            .push_bind(until)
            .push("::TIMESTAMPTZ, now()) AND NOT EXISTS (SELECT 1 FROM entry_states x WHERE x.entry_id = e.id AND x.user_id = ")
            .push_bind(user_id)
            .push(" AND x.read_at IS NOT NULL)");
        match scope {
            MarkReadScope::All => {}
            MarkReadScope::Feed(feed_id) => {
                qb.push(" AND e.feed_id = ").push_bind(feed_id);
            }
            MarkReadScope::Folder(folder_id) => push_folder_filter(&mut qb, user_id, folder_id),
            MarkReadScope::View(view) => {
                qb.push(" AND s.view_type = ").push_bind(view);
            }
        }
        qb.push(
            " ON CONFLICT (user_id, entry_id) DO UPDATE SET read_at = COALESCE(st.read_at, now())",
        );
        Ok(qb.build().execute(&self.pool).await?.rows_affected())
    }
}

fn json_or_empty(value: &serde_json::Value) -> serde_json::Value {
    if value.is_null() {
        serde_json::Value::Array(Vec::new())
    } else {
        value.clone()
    }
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
        let a = user(store, "a@example.com").await;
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

    #[sqlx::test(migrator = "crate::MIGRATOR")]
    async fn social_subscriptions_get_inline_content(pool: sqlx::PgPool) {
        let store = Store::from_pool(pool);
        let (u, feed, sub) = setup(&store).await;
        let mut post = item(1, Utc::now());
        post.content_html = Some("<p>Hello</p>".into());
        store.insert_entries(feed, &[post]).await.unwrap();
        let q = EntryQuery {
            limit: 10,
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
        let b = user(&store, "b@example.com").await.id;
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
                .set_entry_state(b, &ids, read)
                .await
                .unwrap()
                .is_empty()
        );

        store.set_entry_state(a, &ids[..1], read).await.unwrap();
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
        store.set_entry_state(a, &ids[..1], star).await.unwrap();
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
        assert_eq!(store.delete_orphan_feeds().await.unwrap(), 0);
    }

    #[sqlx::test(migrator = "crate::MIGRATOR")]
    async fn mark_read_scopes(pool: sqlx::PgPool) {
        let store = Store::from_pool(pool);
        let (a, feed, sub) = setup(&store).await;
        let folder = store.create_folder(a, None, "F").await.unwrap();
        let child = store.create_folder(a, Some(folder.id), "C").await.unwrap();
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
                .mark_read(a, MarkReadScope::Folder(folder.id), None)
                .await
                .unwrap(),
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
        let past = now - Duration::hours(1);
        assert_eq!(
            store
                .mark_read(a, MarkReadScope::All, Some(past))
                .await
                .unwrap(),
            0
        );
        assert_eq!(
            store.mark_read(a, MarkReadScope::All, None).await.unwrap(),
            1
        );
    }
}
