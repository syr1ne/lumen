//! What a user's data export reads that no other query gives: their starred
//! and read-later entries with everything needed to find them again.

use chrono::{DateTime, Utc};
use serde::Serialize;

use crate::{Store, StoreResult};

/// A starred or read-later entry, as exported.
#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct SavedEntry {
    /// The feed's address (`rsshub://` routes as they were followed).
    pub feed_url: String,
    pub feed_title: String,
    pub url: Option<String>,
    pub title: Option<String>,
    pub author: Option<String>,
    pub published_at: Option<DateTime<Utc>>,
    pub starred_at: Option<DateTime<Utc>>,
    pub read_later_at: Option<DateTime<Utc>>,
    pub summary: Option<String>,
    /// The sanitised content, or the full text when it was fetched.
    pub content_html: Option<String>,
}

impl Store {
    /// The user's starred and read-later entries, most recently saved
    /// first, at most `limit`; hidden feeds' entries only with
    /// `include_hidden`.
    pub async fn saved_entries(
        &self,
        user_id: i64,
        limit: i64,
        include_hidden: bool,
    ) -> StoreResult<Vec<SavedEntry>> {
        Ok(sqlx::query_as(
            "SELECT f.url AS feed_url,
                    COALESCE(s.custom_title, f.title, '') AS feed_title,
                    e.url, e.title, e.author, e.published_at,
                    st.starred_at, st.read_later_at, e.summary,
                    COALESCE(e.content_full, e.content_html) AS content_html
             FROM entry_states st
             JOIN entries e ON e.id = st.entry_id
             JOIN feeds f ON f.id = e.feed_id
             LEFT JOIN subscriptions s ON s.user_id = st.user_id AND s.feed_id = f.id
             WHERE st.user_id = $1
               AND (st.starred_at IS NOT NULL OR st.read_later_at IS NOT NULL)
               AND ($3 OR e.feed_id NOT IN (SELECT feed_id FROM hidden_feeds($1)))
             ORDER BY GREATEST(st.starred_at, st.read_later_at) DESC, e.id DESC
             LIMIT $2",
        )
        .bind(user_id)
        .bind(limit)
        .bind(include_hidden)
        .fetch_all(&self.pool)
        .await?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{EntryStatePatch, NewEntry, NewSubscription, test_support::user};

    #[sqlx::test(migrator = "crate::MIGRATOR")]
    async fn only_the_users_saved_entries(pool: sqlx::PgPool) {
        let store = Store::from_pool(pool);
        let a = user(&store, "a@example.com").await;
        let b = user(&store, "b@example.com").await;
        let feed = store.upsert_feed("https://example.com/feed").await.unwrap();
        for u in [a.id, b.id] {
            store
                .subscribe(u, feed.id, &NewSubscription::default())
                .await
                .unwrap();
        }
        let ids = store
            .insert_entries(
                feed.id,
                &(0..3)
                    .map(|i| NewEntry {
                        guid: format!("g{i}"),
                        dedupe_hash: format!("h{i}"),
                        title: Some(format!("t{i}")),
                        ..Default::default()
                    })
                    .collect::<Vec<_>>(),
            )
            .await
            .unwrap();
        let star = EntryStatePatch {
            starred: Some(true),
            ..Default::default()
        };
        let later = EntryStatePatch {
            read_later: Some(true),
            ..Default::default()
        };
        store
            .set_entry_state(a.id, &ids[..1], star, true)
            .await
            .unwrap();
        store
            .set_entry_state(a.id, &ids[1..2], later, true)
            .await
            .unwrap();
        store
            .set_entry_state(b.id, &ids[2..], star, true)
            .await
            .unwrap();
        let saved = store.saved_entries(a.id, 100, false).await.unwrap();
        let titles: Vec<_> = saved.iter().filter_map(|e| e.title.clone()).collect();
        assert_eq!(saved.len(), 2);
        assert!(titles.contains(&"t0".to_owned()) && titles.contains(&"t1".to_owned()));
        assert_eq!(saved[0].feed_url, "https://example.com/feed");
        assert_eq!(store.saved_entries(a.id, 1, false).await.unwrap().len(), 1);
    }
}
