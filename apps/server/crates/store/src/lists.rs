//! Lists: a user's named collections of feeds, each with its own timeline,
//! optionally shared read-only at a public link (`share_slug`).
//!
//! A feed can only be added while the owner follows it; that is checked in
//! the INSERT itself. Unsubscribing later keeps the feed in the list (and the
//! orphan sweep keeps the feed row). The public queries take only the slug
//! and return only data that came from the feeds themselves.

use chrono::{DateTime, Utc};
use serde::Serialize;
use sqlx::{Postgres, QueryBuilder};

use crate::{Store, StoreError, StoreResult, expect_one};

/// Most lists one account may have.
pub const MAX_LISTS_PER_USER: i64 = 200;
/// Most feeds one list may hold.
pub const MAX_FEEDS_PER_LIST: i64 = 1000;
/// Longest list title, in characters.
const TITLE_MAX: usize = 200;
/// Longest list description, in characters.
const DESCRIPTION_MAX: usize = 2000;

/// A list as its owner sees it.
#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct List {
    pub id: i64,
    pub title: String,
    pub description: String,
    /// The view its timeline opens in: 0 articles, 1 social, 2 pictures,
    /// 3 videos, 4 audio, 5 notifications.
    pub view_type: i16,
    /// Whether the public pages (`/api/v1/public/lists/{share_slug}`) answer.
    pub is_public: bool,
    /// The random token in the public link. Regenerating it retires the old
    /// link.
    pub share_slug: String,
    /// The address the owner chose (`/l/{custom_slug}`), which works next to
    /// the random one while the list is public.
    pub custom_slug: Option<String>,
    /// A picture for the public page and its feeds (https).
    pub image_url: Option<String>,
    pub sort_order: f64,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    /// The list's feeds (`feeds.id`, a subscription's `feed_id`) in order.
    pub feed_ids: Vec<i64>,
}

#[derive(Debug, Clone, Default)]
pub struct NewList {
    pub title: String,
    pub description: String,
    pub view_type: i16,
    pub is_public: bool,
    /// Checked by the caller (an https URL).
    pub image_url: Option<String>,
}

/// A partial update; `None` leaves a field as it is.
#[derive(Debug, Clone, Default)]
pub struct ListPatch {
    pub title: Option<String>,
    pub description: Option<String>,
    pub view_type: Option<i16>,
    pub is_public: Option<bool>,
    pub sort_order: Option<f64>,
    /// `Some(None)` removes the picture.
    pub image_url: Option<Option<String>>,
}

/// A public list, looked up by its slug.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct PublicList {
    pub id: i64,
    pub title: String,
    pub description: String,
    pub view_type: i16,
    pub image_url: Option<String>,
    /// The owner's chosen address, if any (the canonical one to link to).
    pub custom_slug: Option<String>,
    pub updated_at: DateTime<Utc>,
}

/// A feed in a public list: only the feed's own data.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct PublicListFeed {
    pub feed_id: i64,
    /// The stored address (may be an `rsshub://` route).
    pub url: String,
    pub site_url: Option<String>,
    /// The feed's own title (never a subscriber's custom title).
    pub title: Option<String>,
    pub last_checked_at: Option<DateTime<Utc>>,
}

/// An entry in a public list's timeline: no per-user state.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct PublicListEntry {
    pub id: i64,
    pub feed_id: i64,
    pub url: Option<String>,
    pub title: Option<String>,
    pub summary: Option<String>,
    pub published_at: Option<DateTime<Utc>>,
    pub sort_at: DateTime<Utc>,
}

const LIST_COLUMNS: &str = "l.id, l.title, l.description, l.view_type, l.is_public, l.share_slug,
    l.custom_slug, l.image_url, l.sort_order, l.created_at, l.updated_at,
    ARRAY(SELECT lf.feed_id FROM list_feeds lf WHERE lf.list_id = l.id
          ORDER BY lf.sort_order, lf.feed_id) AS feed_ids";

fn check_title(title: &str) -> StoreResult<&str> {
    let title = title.trim();
    if title.is_empty() || title.chars().count() > TITLE_MAX {
        return Err(StoreError::Invalid(format!(
            "list title must be 1 to {TITLE_MAX} characters"
        )));
    }
    Ok(title)
}

fn check_description(description: &str) -> StoreResult<&str> {
    let description = description.trim();
    if description.chars().count() > DESCRIPTION_MAX {
        return Err(StoreError::Invalid(format!(
            "list description must be at most {DESCRIPTION_MAX} characters"
        )));
    }
    Ok(description)
}

fn check_view(view: i16) -> StoreResult<()> {
    if (0..=5).contains(&view) {
        Ok(())
    } else {
        Err(StoreError::Invalid("view_type must be 0 to 5".into()))
    }
}

impl Store {
    /// Creates a list with the given (server-generated) share slug.
    pub async fn create_list(
        &self,
        user_id: i64,
        new: &NewList,
        share_slug: &str,
    ) -> StoreResult<List> {
        let title = check_title(&new.title)?;
        let description = check_description(&new.description)?;
        check_view(new.view_type)?;
        let mut tx = self.pool.begin().await?;
        // Serialise this user's creations so the count check holds.
        sqlx::query("SELECT id FROM users WHERE id = $1 FOR UPDATE")
            .bind(user_id)
            .fetch_one(&mut *tx)
            .await?;
        let count: i64 = sqlx::query_scalar("SELECT count(*) FROM lists WHERE user_id = $1")
            .bind(user_id)
            .fetch_one(&mut *tx)
            .await?;
        if count >= MAX_LISTS_PER_USER {
            return Err(StoreError::Invalid(format!(
                "an account can have at most {MAX_LISTS_PER_USER} lists"
            )));
        }
        let id: i64 = sqlx::query_scalar(
            "INSERT INTO lists (user_id, title, description, view_type, is_public, share_slug,
                                image_url, sort_order)
             VALUES ($1, $2, $3, $4, $5, $6, $7,
                     (SELECT COALESCE(max(sort_order), 0) + 1 FROM lists WHERE user_id = $1))
             RETURNING id",
        )
        .bind(user_id)
        .bind(title)
        .bind(description)
        .bind(new.view_type)
        .bind(new.is_public)
        .bind(share_slug)
        .bind(&new.image_url)
        .fetch_one(&mut *tx)
        .await?;
        tx.commit().await?;
        self.list(user_id, id).await
    }

    /// One of the user's lists.
    pub async fn list(&self, user_id: i64, id: i64) -> StoreResult<List> {
        Ok(sqlx::query_as(sql!(
            "SELECT {LIST_COLUMNS} FROM lists l WHERE l.user_id = $1 AND l.id = $2"
        ))
        .bind(user_id)
        .bind(id)
        .fetch_one(&self.pool)
        .await?)
    }

    /// The user's lists in sidebar order.
    pub async fn lists(&self, user_id: i64) -> StoreResult<Vec<List>> {
        Ok(sqlx::query_as(sql!(
            "SELECT {LIST_COLUMNS} FROM lists l WHERE l.user_id = $1 ORDER BY l.sort_order, l.id"
        ))
        .bind(user_id)
        .fetch_all(&self.pool)
        .await?)
    }

    pub async fn update_list(&self, user_id: i64, id: i64, patch: &ListPatch) -> StoreResult<List> {
        let title = patch.title.as_deref().map(check_title).transpose()?;
        let description = patch
            .description
            .as_deref()
            .map(check_description)
            .transpose()?;
        if let Some(view) = patch.view_type {
            check_view(view)?;
        }
        expect_one(
            sqlx::query(
                "UPDATE lists SET
                    title = COALESCE($3, title),
                    description = COALESCE($4, description),
                    view_type = COALESCE($5, view_type),
                    is_public = COALESCE($6, is_public),
                    sort_order = COALESCE($7, sort_order),
                    image_url = CASE WHEN $8 THEN $9 ELSE image_url END,
                    updated_at = now()
                 WHERE user_id = $1 AND id = $2",
            )
            .bind(user_id)
            .bind(id)
            .bind(title)
            .bind(description)
            .bind(patch.view_type)
            .bind(patch.is_public)
            .bind(patch.sort_order)
            .bind(patch.image_url.is_some())
            .bind(patch.image_url.clone().flatten())
            .execute(&self.pool)
            .await?,
        )?;
        self.list(user_id, id).await
    }

    /// Replaces the list's share slug; the old public link stops working.
    pub async fn set_list_slug(
        &self,
        user_id: i64,
        id: i64,
        share_slug: &str,
    ) -> StoreResult<List> {
        expect_one(
            sqlx::query(
                "UPDATE lists SET share_slug = $3, updated_at = now()
                 WHERE user_id = $1 AND id = $2",
            )
            .bind(user_id)
            .bind(id)
            .bind(share_slug)
            .execute(&self.pool)
            .await?,
        )?;
        self.list(user_id, id).await
    }

    /// Sets (or with `None` clears) the address the owner chose; the old
    /// one stops working at once. `slug` must already be checked for shape
    /// and reserved words. Fails with `Conflict` when another list uses it,
    /// as its chosen address or as its random one.
    pub async fn set_list_custom_slug(
        &self,
        user_id: i64,
        id: i64,
        slug: Option<&str>,
    ) -> StoreResult<List> {
        let mut tx = self.pool.begin().await?;
        // Lock the list (and prove it is the user's).
        sqlx::query("SELECT id FROM lists WHERE user_id = $1 AND id = $2 FOR UPDATE")
            .bind(user_id)
            .bind(id)
            .fetch_one(&mut *tx)
            .await?;
        if let Some(slug) = slug {
            // An address names one list: not another list's random link
            // either (the unique index covers chosen addresses).
            let taken: bool = sqlx::query_scalar(
                "SELECT EXISTS (SELECT 1 FROM lists WHERE share_slug = $1
                                 OR (custom_slug = $1 AND id <> $2))",
            )
            .bind(slug)
            .bind(id)
            .fetch_one(&mut *tx)
            .await?;
            if taken {
                return Err(StoreError::Conflict("lists_custom_slug".into()));
            }
        }
        sqlx::query(
            "UPDATE lists SET custom_slug = $3, updated_at = now()
             WHERE user_id = $1 AND id = $2",
        )
        .bind(user_id)
        .bind(id)
        .bind(slug)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        self.list(user_id, id).await
    }

    pub async fn delete_list(&self, user_id: i64, id: i64) -> StoreResult<()> {
        expect_one(
            sqlx::query("DELETE FROM lists WHERE user_id = $1 AND id = $2")
                .bind(user_id)
                .bind(id)
                .execute(&self.pool)
                .await?,
        )
    }

    /// Adds feeds to the end of a list, in the order given. Every feed must be
    /// one the user follows right now (`Invalid` otherwise, and nothing is
    /// added); feeds already in the list are skipped.
    pub async fn add_list_feeds(
        &self,
        user_id: i64,
        list_id: i64,
        feed_ids: &[i64],
    ) -> StoreResult<List> {
        let mut tx = self.pool.begin().await?;
        // Locks the list (and proves it is the user's) for the checks below.
        sqlx::query("SELECT id FROM lists WHERE user_id = $1 AND id = $2 FOR UPDATE")
            .bind(user_id)
            .bind(list_id)
            .fetch_one(&mut *tx)
            .await?;
        let mut wanted = feed_ids.to_vec();
        let mut seen = std::collections::HashSet::new();
        wanted.retain(|id| seen.insert(*id));
        // The subscription check is part of the INSERT, so a feed the user
        // stopped following a moment ago can't slip in.
        let inserted = sqlx::query(
            "INSERT INTO list_feeds (list_id, feed_id, sort_order)
             SELECT $1, t.feed_id,
                    (SELECT COALESCE(max(sort_order), 0) FROM list_feeds WHERE list_id = $1)
                    + t.ord
             FROM unnest($2::BIGINT[]) WITH ORDINALITY AS t(feed_id, ord)
             WHERE EXISTS (SELECT 1 FROM subscriptions s
                           WHERE s.user_id = $3 AND s.feed_id = t.feed_id)
             ON CONFLICT (list_id, feed_id) DO NOTHING",
        )
        .bind(list_id)
        .bind(&wanted)
        .bind(user_id)
        .execute(&mut *tx)
        .await?;
        let followed: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM subscriptions WHERE user_id = $1 AND feed_id = ANY($2)",
        )
        .bind(user_id)
        .bind(&wanted)
        .fetch_one(&mut *tx)
        .await?;
        if followed != wanted.len() as i64 {
            return Err(StoreError::Invalid(
                "you can only add feeds you follow to a list".into(),
            ));
        }
        let size: i64 = sqlx::query_scalar("SELECT count(*) FROM list_feeds WHERE list_id = $1")
            .bind(list_id)
            .fetch_one(&mut *tx)
            .await?;
        if size > MAX_FEEDS_PER_LIST {
            return Err(StoreError::Invalid(format!(
                "a list can hold at most {MAX_FEEDS_PER_LIST} feeds"
            )));
        }
        if inserted.rows_affected() > 0 {
            sqlx::query("UPDATE lists SET updated_at = now() WHERE id = $1")
                .bind(list_id)
                .execute(&mut *tx)
                .await?;
        }
        tx.commit().await?;
        self.list(user_id, list_id).await
    }

    /// Removes a feed from one of the user's lists.
    pub async fn remove_list_feed(
        &self,
        user_id: i64,
        list_id: i64,
        feed_id: i64,
    ) -> StoreResult<()> {
        expect_one(
            sqlx::query(
                "DELETE FROM list_feeds lf USING lists l
                 WHERE lf.list_id = l.id AND l.user_id = $1 AND l.id = $2 AND lf.feed_id = $3",
            )
            .bind(user_id)
            .bind(list_id)
            .bind(feed_id)
            .execute(&self.pool)
            .await?,
        )?;
        sqlx::query("UPDATE lists SET updated_at = now() WHERE id = $1")
            .bind(list_id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// Puts the named feeds first, in the order given; the list's other feeds
    /// follow in their current order. Ids not in the list are ignored.
    pub async fn reorder_list_feeds(
        &self,
        user_id: i64,
        list_id: i64,
        feed_ids: &[i64],
    ) -> StoreResult<List> {
        let current = self.list(user_id, list_id).await?.feed_ids;
        let mut order: Vec<i64> = Vec::with_capacity(current.len());
        for id in feed_ids {
            if current.contains(id) && !order.contains(id) {
                order.push(*id);
            }
        }
        for id in &current {
            if !order.contains(id) {
                order.push(*id);
            }
        }
        sqlx::query(
            "UPDATE list_feeds lf SET sort_order = t.ord
             FROM unnest($2::BIGINT[]) WITH ORDINALITY AS t(feed_id, ord), lists l
             WHERE lf.list_id = $1 AND lf.feed_id = t.feed_id
               AND l.id = lf.list_id AND l.user_id = $3",
        )
        .bind(list_id)
        .bind(&order)
        .bind(user_id)
        .execute(&self.pool)
        .await?;
        self.update_list(user_id, list_id, &ListPatch::default())
            .await
    }

    // ── Public pages: looked up by slug, only while public ────────────────

    /// The public list at this address (its random slug, or the one its
    /// owner chose, matched without regard to case); `None` when there is
    /// none or it isn't public (callers answer both the same way).
    pub async fn public_list(&self, slug: &str) -> StoreResult<Option<PublicList>> {
        Ok(sqlx::query_as(
            "SELECT id, title, description, view_type, image_url, custom_slug, updated_at
             FROM lists
             WHERE (share_slug = $1 OR custom_slug = lower($1)) AND is_public
             -- A chosen address wins over a random one (they can't collide,
             -- but be definite).
             ORDER BY (custom_slug = lower($1)) DESC NULLS LAST
             LIMIT 1",
        )
        .bind(slug)
        .fetch_optional(&self.pool)
        .await?)
    }

    /// A list's feeds in order (for public pages and "subscribe to all").
    pub async fn public_list_feeds(&self, list_id: i64) -> StoreResult<Vec<PublicListFeed>> {
        Ok(sqlx::query_as(
            "SELECT f.id AS feed_id, f.url, f.site_url, f.title, f.last_checked_at
             FROM list_feeds lf JOIN feeds f ON f.id = lf.feed_id
             WHERE lf.list_id = $1
             ORDER BY lf.sort_order, f.id",
        )
        .bind(list_id)
        .fetch_all(&self.pool)
        .await?)
    }

    /// The newest entries of a list's feeds, keyset-paginated like the
    /// timeline (`before` is `(sort_at, id)`).
    pub async fn public_list_entries(
        &self,
        list_id: i64,
        before: Option<(DateTime<Utc>, i64)>,
        limit: i64,
    ) -> StoreResult<Vec<PublicListEntry>> {
        let mut qb = QueryBuilder::<Postgres>::new(
            "SELECT e.id, e.feed_id, e.url, e.title, e.summary, e.published_at, e.sort_at
             FROM entries e
             WHERE e.feed_id IN (SELECT feed_id FROM list_feeds WHERE list_id = ",
        );
        qb.push_bind(list_id).push(")");
        if let Some((at, id)) = before {
            qb.push(" AND (e.sort_at, e.id) < (")
                .push_bind(at)
                .push(", ")
                .push_bind(id)
                .push(")");
        }
        qb.push(" ORDER BY e.sort_at DESC, e.id DESC LIMIT ")
            .push_bind(limit.clamp(1, 200));
        Ok(qb.build_query_as().fetch_all(&self.pool).await?)
    }

    /// Of `feed_ids`, the ones the user already follows.
    pub async fn followed_feed_ids(&self, user_id: i64, feed_ids: &[i64]) -> StoreResult<Vec<i64>> {
        Ok(sqlx::query_scalar(
            "SELECT feed_id FROM subscriptions WHERE user_id = $1 AND feed_id = ANY($2)",
        )
        .bind(user_id)
        .bind(feed_ids)
        .fetch_all(&self.pool)
        .await?)
    }
}

#[cfg(test)]
mod tests {
    use chrono::Duration;

    use super::*;
    use crate::{EntryQuery, NewEntry, NewSubscription, test_support::user};

    fn named(title: &str) -> NewList {
        NewList {
            title: title.into(),
            ..Default::default()
        }
    }

    async fn followed_feed(store: &Store, user_id: i64, url: &str) -> (i64, i64) {
        let feed = store.upsert_feed(url).await.unwrap();
        let sub = store
            .subscribe(user_id, feed.id, &NewSubscription::default())
            .await
            .unwrap();
        (feed.id, sub.id)
    }

    #[sqlx::test(migrator = "crate::MIGRATOR")]
    async fn crud_is_scoped_by_owner(pool: sqlx::PgPool) {
        let store = Store::from_pool(pool);
        let a = user(&store, "a@example.com").await.id;
        let b = user(&store, "b@example.com").await.id;
        let list = store
            .create_list(a, &named(" Reads "), "slug-a")
            .await
            .unwrap();
        assert_eq!(list.title, "Reads");
        assert!(!list.is_public);
        assert!(list.feed_ids.is_empty());
        let second = store.create_list(a, &named("Two"), "slug-b").await.unwrap();
        assert!(second.sort_order > list.sort_order);
        assert!(matches!(
            store.create_list(a, &named("Dup"), "slug-a").await,
            Err(StoreError::Conflict(_))
        ));
        assert!(matches!(
            store.create_list(a, &named("  "), "slug-c").await,
            Err(StoreError::Invalid(_))
        ));

        // b can't see, change or delete a's list.
        assert!(matches!(
            store.list(b, list.id).await,
            Err(StoreError::NotFound)
        ));
        assert!(store.lists(b).await.unwrap().is_empty());
        let rename = ListPatch {
            title: Some("Stolen".into()),
            ..Default::default()
        };
        assert!(matches!(
            store.update_list(b, list.id, &rename).await,
            Err(StoreError::NotFound)
        ));
        assert!(store.set_list_slug(b, list.id, "x").await.is_err());
        assert!(store.delete_list(b, list.id).await.is_err());

        let patch = ListPatch {
            title: Some("Morning".into()),
            description: Some("What I read first".into()),
            view_type: Some(1),
            is_public: Some(true),
            ..Default::default()
        };
        let updated = store.update_list(a, list.id, &patch).await.unwrap();
        assert_eq!(updated.title, "Morning");
        assert_eq!(updated.description, "What I read first");
        assert_eq!(updated.view_type, 1);
        assert!(updated.is_public);
        assert!(updated.updated_at >= list.updated_at);
        let bad_view = ListPatch {
            view_type: Some(9),
            ..Default::default()
        };
        assert!(store.update_list(a, list.id, &bad_view).await.is_err());

        assert_eq!(store.lists(a).await.unwrap().len(), 2);
        store.delete_list(a, second.id).await.unwrap();
        assert_eq!(store.lists(a).await.unwrap().len(), 1);
    }

    #[sqlx::test(migrator = "crate::MIGRATOR")]
    async fn only_followed_feeds_can_be_added_and_membership_outlives_unsubscribing(
        pool: sqlx::PgPool,
    ) {
        let store = Store::from_pool(pool);
        let a = user(&store, "a@example.com").await.id;
        let b = user(&store, "b@example.com").await.id;
        let (f1, s1) = followed_feed(&store, a, "https://one.example/feed").await;
        let (f2, _) = followed_feed(&store, a, "https://two.example/feed").await;
        let (f3, _) = followed_feed(&store, b, "https://three.example/feed").await;
        let list = store.create_list(a, &named("L"), "slug").await.unwrap();

        // A feed a doesn't follow is refused, and nothing is added.
        assert!(matches!(
            store.add_list_feeds(a, list.id, &[f1, f3]).await,
            Err(StoreError::Invalid(_))
        ));
        assert!(store.list(a, list.id).await.unwrap().feed_ids.is_empty());
        // b can't add to a's list, even feeds b follows.
        assert!(matches!(
            store.add_list_feeds(b, list.id, &[f3]).await,
            Err(StoreError::NotFound)
        ));

        let list = store
            .add_list_feeds(a, list.id, &[f2, f1, f2])
            .await
            .unwrap();
        assert_eq!(list.feed_ids, vec![f2, f1]);
        // Adding again is a no-op.
        let list = store.add_list_feeds(a, list.id, &[f1]).await.unwrap();
        assert_eq!(list.feed_ids, vec![f2, f1]);

        let list = store
            .reorder_list_feeds(a, list.id, &[f1, 999])
            .await
            .unwrap();
        assert_eq!(list.feed_ids, vec![f1, f2]);
        assert!(store.reorder_list_feeds(b, list.id, &[f2]).await.is_err());

        // Unsubscribing keeps the membership, and the sweep keeps the feed.
        store.unsubscribe(a, s1).await.unwrap();
        assert_eq!(store.list(a, list.id).await.unwrap().feed_ids, vec![f1, f2]);
        assert_eq!(store.delete_orphan_feeds().await.unwrap(), 0);
        assert!(store.feed(f1).await.is_ok());

        assert!(matches!(
            store.remove_list_feed(b, list.id, f1).await,
            Err(StoreError::NotFound)
        ));
        store.remove_list_feed(a, list.id, f1).await.unwrap();
        assert!(store.remove_list_feed(a, list.id, f1).await.is_err());
        assert_eq!(store.list(a, list.id).await.unwrap().feed_ids, vec![f2]);
        // Now nothing holds f1: the sweep removes it.
        assert_eq!(store.delete_orphan_feeds().await.unwrap(), 1);
    }

    #[sqlx::test(migrator = "crate::MIGRATOR")]
    async fn list_timeline_and_public_queries(pool: sqlx::PgPool) {
        let store = Store::from_pool(pool);
        let a = user(&store, "a@example.com").await.id;
        let b = user(&store, "b@example.com").await.id;
        let (f1, _) = followed_feed(&store, a, "https://one.example/feed").await;
        let (f2, _) = followed_feed(&store, a, "https://two.example/feed").await;
        let now = Utc::now();
        for feed in [f1, f2] {
            let items: Vec<NewEntry> = (0..3)
                .map(|n| NewEntry {
                    guid: format!("{feed}-{n}"),
                    dedupe_hash: format!("{feed}-{n}"),
                    title: Some(format!("Item {n}")),
                    published_at: Some(now - Duration::minutes(n)),
                    ..Default::default()
                })
                .collect();
            store.insert_entries(feed, &items).await.unwrap();
        }
        let list = store.create_list(a, &named("L"), "slug").await.unwrap();
        store.add_list_feeds(a, list.id, &[f1]).await.unwrap();

        // The owner's list timeline holds only the list's feeds, paginated.
        let q = EntryQuery {
            list_id: Some(list.id),
            limit: 2,
            ..Default::default()
        };
        let page = store.entries(a, &q).await.unwrap();
        assert_eq!(page.len(), 2);
        assert!(page.iter().all(|e| e.feed_id == f1));
        let last = page.last().unwrap();
        let rest = store
            .entries(
                a,
                &EntryQuery {
                    before: Some((last.sort_at, last.id)),
                    limit: 10,
                    ..q.clone()
                },
            )
            .await
            .unwrap();
        assert_eq!(rest.len(), 1);
        // Someone else's list id narrows b's timeline to nothing.
        assert!(store.entries(b, &q).await.unwrap().is_empty());

        // Private: no public view.
        assert!(store.public_list("slug").await.unwrap().is_none());
        let public = ListPatch {
            is_public: Some(true),
            ..Default::default()
        };
        store.update_list(a, list.id, &public).await.unwrap();
        let found = store.public_list("slug").await.unwrap().unwrap();
        assert_eq!(found.id, list.id);
        assert!(store.public_list("other").await.unwrap().is_none());
        let feeds = store.public_list_feeds(list.id).await.unwrap();
        assert_eq!(feeds.len(), 1);
        assert_eq!(feeds[0].url, "https://one.example/feed");
        let entries = store.public_list_entries(list.id, None, 2).await.unwrap();
        assert_eq!(entries.len(), 2);
        let last = entries.last().unwrap();
        let more = store
            .public_list_entries(list.id, Some((last.sort_at, last.id)), 10)
            .await
            .unwrap();
        assert_eq!(more.len(), 1);

        // A new slug retires the old one.
        store.set_list_slug(a, list.id, "fresh").await.unwrap();
        assert!(store.public_list("slug").await.unwrap().is_none());
        assert!(store.public_list("fresh").await.unwrap().is_some());

        assert_eq!(
            store.followed_feed_ids(b, &[f1, f2]).await.unwrap(),
            Vec::<i64>::new()
        );
        let mut followed = store.followed_feed_ids(a, &[f1, f2, 999]).await.unwrap();
        followed.sort_unstable();
        assert_eq!(followed, vec![f1, f2]);
    }

    #[sqlx::test(migrator = "crate::MIGRATOR")]
    async fn chosen_addresses_are_unique_and_replace_the_old_one(pool: sqlx::PgPool) {
        let store = Store::from_pool(pool);
        let a = user(&store, "a@example.com").await.id;
        let b = user(&store, "b@example.com").await.id;
        let public = |title: &str| NewList {
            title: title.into(),
            is_public: true,
            ..Default::default()
        };
        let one = store
            .create_list(a, &public("One"), "Aa0Aa0Aa0Aa0Aa0Aa0Aa0A")
            .await
            .unwrap();
        let two = store
            .create_list(b, &public("Two"), "random-two-slug")
            .await
            .unwrap();
        assert_eq!(one.custom_slug, None);

        let set = store
            .set_list_custom_slug(a, one.id, Some("my-picks"))
            .await
            .unwrap();
        assert_eq!(set.custom_slug.as_deref(), Some("my-picks"));
        let found = |slug: &'static str| {
            let store = store.clone();
            async move { store.public_list(slug).await.unwrap().map(|l| l.id) }
        };
        assert_eq!(found("my-picks").await, Some(one.id));
        assert_eq!(found("My-Picks").await, Some(one.id), "any case");
        assert_eq!(
            found("Aa0Aa0Aa0Aa0Aa0Aa0Aa0A").await,
            Some(one.id),
            "random link too"
        );

        // Taken: by another list's chosen address, or its random one.
        assert!(matches!(
            store
                .set_list_custom_slug(b, two.id, Some("my-picks"))
                .await,
            Err(StoreError::Conflict(_))
        ));
        assert!(matches!(
            store
                .set_list_custom_slug(a, one.id, Some("random-two-slug"))
                .await,
            Err(StoreError::Conflict(_))
        ));
        // Setting your own address again is fine; someone else's list isn't.
        store
            .set_list_custom_slug(a, one.id, Some("my-picks"))
            .await
            .unwrap();
        assert!(matches!(
            store.set_list_custom_slug(b, one.id, Some("mine")).await,
            Err(StoreError::NotFound)
        ));
        // The database refuses malformed addresses whatever the caller does.
        for bad in [
            "Bad",
            "a b c",
            "-abc",
            "abc-",
            "a--b",
            "ab",
            &"x".repeat(41),
        ] {
            assert!(
                store
                    .set_list_custom_slug(a, one.id, Some(bad))
                    .await
                    .is_err(),
                "{bad}"
            );
        }

        // A new address retires the old one; clearing keeps the random link.
        store
            .set_list_custom_slug(a, one.id, Some("new-picks"))
            .await
            .unwrap();
        assert_eq!(found("my-picks").await, None);
        assert_eq!(found("new-picks").await, Some(one.id));
        let cleared = store.set_list_custom_slug(a, one.id, None).await.unwrap();
        assert_eq!(cleared.custom_slug, None);
        assert_eq!(found("new-picks").await, None);
        assert_eq!(found("Aa0Aa0Aa0Aa0Aa0Aa0Aa0A").await, Some(one.id));
        // A private list answers at no address.
        store
            .set_list_custom_slug(b, two.id, Some("two-picks"))
            .await
            .unwrap();
        let private = ListPatch {
            is_public: Some(false),
            ..Default::default()
        };
        store.update_list(b, two.id, &private).await.unwrap();
        assert_eq!(found("two-picks").await, None);

        // The picture: set, left alone, removed.
        let pic = ListPatch {
            image_url: Some(Some("https://img.example/p.png".into())),
            ..Default::default()
        };
        let with = store.update_list(a, one.id, &pic).await.unwrap();
        assert_eq!(with.image_url.as_deref(), Some("https://img.example/p.png"));
        let rename = ListPatch {
            title: Some("Renamed".into()),
            ..Default::default()
        };
        let kept = store.update_list(a, one.id, &rename).await.unwrap();
        assert_eq!(kept.image_url, with.image_url);
        let unset = ListPatch {
            image_url: Some(None),
            ..Default::default()
        };
        assert_eq!(
            store
                .update_list(a, one.id, &unset)
                .await
                .unwrap()
                .image_url,
            None
        );
    }
}
