//! A user following a shared feed: their title, folder, view and order.

use chrono::{DateTime, Utc};
use serde::Serialize;

use crate::{Store, StoreError, StoreResult, expect_one};

/// A subscription with its feed's details and the user's unread count.
#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Subscription {
    pub id: i64,
    pub feed_id: i64,
    pub folder_id: Option<i64>,
    /// The user's title, else the feed's own, else its URL.
    pub title: String,
    pub custom_title: Option<String>,
    pub url: String,
    pub site_url: Option<String>,
    pub image: Option<String>,
    /// 0 articles, 1 social, 2 pictures, 3 videos, 4 audio, 5 notifications.
    pub view_type: i16,
    pub sort_order: f64,
    pub created_at: DateTime<Utc>,
    pub unread_count: i64,
    pub last_success_at: Option<DateTime<Utc>>,
    pub error_count: i32,
    pub last_error: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct NewSubscription {
    pub folder_id: Option<i64>,
    pub custom_title: Option<String>,
    pub view_type: i16,
}

/// A partial update; `None` leaves a field as it is. The nested options set a
/// nullable field to a value (`Some(Some(_))`) or clear it (`Some(None)`).
#[derive(Debug, Clone, Default)]
pub struct SubscriptionPatch {
    pub custom_title: Option<Option<String>>,
    pub folder_id: Option<Option<i64>>,
    pub view_type: Option<i16>,
    pub sort_order: Option<f64>,
}

/// Subscriptions with feed details and unread counts. Callers bind the user
/// id as `$1`. Unread = the feed's entries minus those this user read or
/// hid, counted once per query (grouped) rather than probing every entry's
/// state per subscription: about 40 ms instead of 950 ms for 200 feeds and
/// 100,000 entries.
const SUBSCRIPTION_SELECT: &str = "
    WITH done AS (
        SELECT e.feed_id, count(*) AS n
        FROM entry_states st JOIN entries e ON e.id = st.entry_id
        WHERE st.user_id = $1 AND (st.read_at IS NOT NULL OR st.hidden_at IS NOT NULL)
        GROUP BY e.feed_id)
    SELECT s.id, s.feed_id, s.folder_id,
           COALESCE(NULLIF(s.custom_title, ''), NULLIF(f.title, ''), f.url) AS title,
           s.custom_title, f.url, f.site_url, f.image, s.view_type, s.sort_order, s.created_at,
           GREATEST((SELECT count(*) FROM entries e WHERE e.feed_id = s.feed_id)
                    - COALESCE(d.n, 0), 0) AS unread_count,
           f.last_success_at, f.error_count, f.last_error
    FROM subscriptions s JOIN feeds f ON f.id = s.feed_id
    LEFT JOIN done d ON d.feed_id = s.feed_id";

impl Store {
    /// Subscribes `user_id` to a feed. Fails with `Conflict` when already
    /// subscribed and `Invalid` when the folder isn't the user's.
    pub async fn subscribe(
        &self,
        user_id: i64,
        feed_id: i64,
        new: &NewSubscription,
    ) -> StoreResult<Subscription> {
        self.check_folder(user_id, new.folder_id).await?;
        let id: i64 = sqlx::query_scalar(
            "INSERT INTO subscriptions (user_id, feed_id, folder_id, custom_title, view_type,
                                        sort_order)
             VALUES ($1, $2, $3, NULLIF($4, ''), $5,
                     (SELECT COALESCE(max(sort_order), 0) + 1 FROM subscriptions
                      WHERE user_id = $1))
             RETURNING id",
        )
        .bind(user_id)
        .bind(feed_id)
        .bind(new.folder_id)
        .bind(&new.custom_title)
        .bind(new.view_type)
        .fetch_one(&self.pool)
        .await
        .map_err(|e| match StoreError::from(e) {
            StoreError::Conflict(_) => StoreError::Conflict("subscription".into()),
            other => other,
        })?;
        self.subscription(user_id, id).await
    }

    pub async fn subscription(&self, user_id: i64, id: i64) -> StoreResult<Subscription> {
        Ok(sqlx::query_as(sql!(
            "{SUBSCRIPTION_SELECT} WHERE s.user_id = $1 AND s.id = $2"
        ))
        .bind(user_id)
        .bind(id)
        .fetch_one(&self.pool)
        .await?)
    }

    /// The user's subscriptions in sidebar order.
    pub async fn subscriptions(&self, user_id: i64) -> StoreResult<Vec<Subscription>> {
        Ok(sqlx::query_as(sql!(
            "{SUBSCRIPTION_SELECT} WHERE s.user_id = $1 ORDER BY s.sort_order, s.id"
        ))
        .bind(user_id)
        .fetch_all(&self.pool)
        .await?)
    }

    pub async fn subscription_count(&self, user_id: i64) -> StoreResult<i64> {
        Ok(
            sqlx::query_scalar("SELECT count(*) FROM subscriptions WHERE user_id = $1")
                .bind(user_id)
                .fetch_one(&self.pool)
                .await?,
        )
    }

    /// The user's subscription to `feed_id`, if any.
    pub async fn subscription_for_feed(
        &self,
        user_id: i64,
        feed_id: i64,
    ) -> StoreResult<Option<Subscription>> {
        Ok(sqlx::query_as(sql!(
            "{SUBSCRIPTION_SELECT} WHERE s.user_id = $1 AND s.feed_id = $2"
        ))
        .bind(user_id)
        .bind(feed_id)
        .fetch_optional(&self.pool)
        .await?)
    }

    /// User ids subscribed to a feed (to address live events).
    pub async fn feed_subscribers(&self, feed_id: i64) -> StoreResult<Vec<i64>> {
        Ok(
            sqlx::query_scalar("SELECT user_id FROM subscriptions WHERE feed_id = $1")
                .bind(feed_id)
                .fetch_all(&self.pool)
                .await?,
        )
    }

    pub async fn update_subscription(
        &self,
        user_id: i64,
        id: i64,
        patch: &SubscriptionPatch,
    ) -> StoreResult<Subscription> {
        if let Some(folder) = patch.folder_id {
            self.check_folder(user_id, folder).await?;
        }
        if patch.view_type.is_some_and(|v| !(0..=5).contains(&v)) {
            return Err(StoreError::Invalid("view_type must be 0 to 5".into()));
        }
        expect_one(
            sqlx::query(
                "UPDATE subscriptions SET
                    custom_title = CASE WHEN $3 THEN NULLIF($4, '') ELSE custom_title END,
                    folder_id = CASE WHEN $5 THEN $6 ELSE folder_id END,
                    view_type = COALESCE($7, view_type),
                    sort_order = COALESCE($8, sort_order)
                 WHERE user_id = $1 AND id = $2",
            )
            .bind(user_id)
            .bind(id)
            .bind(patch.custom_title.is_some())
            .bind(patch.custom_title.clone().flatten())
            .bind(patch.folder_id.is_some())
            .bind(patch.folder_id.flatten())
            .bind(patch.view_type)
            .bind(patch.sort_order)
            .execute(&self.pool)
            .await?,
        )?;
        self.subscription(user_id, id).await
    }

    /// Unsubscribes. The shared feed stays until the orphan sweep removes it.
    pub async fn unsubscribe(&self, user_id: i64, id: i64) -> StoreResult<()> {
        expect_one(
            sqlx::query("DELETE FROM subscriptions WHERE user_id = $1 AND id = $2")
                .bind(user_id)
                .bind(id)
                .execute(&self.pool)
                .await?,
        )
    }

    /// Fails with `Invalid` unless `folder_id` is `None` or one of the user's.
    pub async fn check_folder(&self, user_id: i64, folder_id: Option<i64>) -> StoreResult<()> {
        let Some(folder_id) = folder_id else {
            return Ok(());
        };
        let found: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM folders WHERE id = $1 AND user_id = $2)",
        )
        .bind(folder_id)
        .bind(user_id)
        .fetch_one(&self.pool)
        .await?;
        if found {
            Ok(())
        } else {
            Err(StoreError::Invalid("unknown folder".into()))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::user;

    #[sqlx::test(migrator = "crate::MIGRATOR")]
    async fn subscribe_update_unsubscribe(pool: sqlx::PgPool) {
        let store = Store::from_pool(pool);
        let a = user(&store, "a@example.com").await;
        let b = user(&store, "b@example.com").await;
        let feed = store.upsert_feed("https://example.com/feed").await.unwrap();

        let sa = store
            .subscribe(a.id, feed.id, &NewSubscription::default())
            .await
            .unwrap();
        assert_eq!(sa.title, "https://example.com/feed");
        assert!(matches!(
            store
                .subscribe(a.id, feed.id, &NewSubscription::default())
                .await,
            Err(StoreError::Conflict(_))
        ));
        // Another user shares the same feed row.
        let sb = store
            .subscribe(b.id, feed.id, &NewSubscription::default())
            .await
            .unwrap();
        assert_eq!(sb.feed_id, sa.feed_id);

        let folder = store.create_folder(a.id, None, "News").await.unwrap();
        let patch = SubscriptionPatch {
            custom_title: Some(Some("Mine".into())),
            folder_id: Some(Some(folder.id)),
            view_type: Some(2),
            ..Default::default()
        };
        let sa = store
            .update_subscription(a.id, sa.id, &patch)
            .await
            .unwrap();
        assert_eq!(sa.title, "Mine");
        assert_eq!(sa.folder_id, Some(folder.id));
        assert_eq!(sa.view_type, 2);

        // b can't use a's folder or touch a's subscription.
        let steal = SubscriptionPatch {
            folder_id: Some(Some(folder.id)),
            ..Default::default()
        };
        assert!(matches!(
            store.update_subscription(b.id, sb.id, &steal).await,
            Err(StoreError::Invalid(_))
        ));
        assert!(store.unsubscribe(b.id, sa.id).await.is_err());

        store.unsubscribe(a.id, sa.id).await.unwrap();
        assert_eq!(store.subscription_count(a.id).await.unwrap(), 0);
        assert_eq!(store.feed_subscribers(feed.id).await.unwrap(), vec![b.id]);
    }
}
