//! Web Push: the server's VAPID key pair and the browsers that turned push
//! on. Every subscription belongs to a user and to the session that made
//! it (signing out removes it).

use chrono::{DateTime, Utc};
use serde::Serialize;

use crate::{Store, StoreResult, expect_one};

/// A browser that receives pushes, as its owner sees it (no keys).
#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct PushDevice {
    pub id: i64,
    /// "Chrome on macOS".
    pub name: String,
    /// The browser's address at its push service (the client compares it
    /// with its own subscription to find "this browser").
    pub endpoint: String,
    pub created_at: DateTime<Utc>,
    /// When a notification last reached the push service.
    pub last_sent_at: Option<DateTime<Utc>>,
    /// Why the last delivery failed; cleared by the next success.
    pub last_error: Option<String>,
    /// Whether this row belongs to the session asking.
    pub current: bool,
}

/// What sending needs: the endpoint and the keys.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct PushTarget {
    pub id: i64,
    pub endpoint: String,
    pub p256dh: String,
    pub auth: String,
}

/// A browser's subscription to store.
#[derive(Debug, Clone)]
pub struct NewPushSubscription {
    pub endpoint: String,
    pub p256dh: String,
    pub auth: String,
    pub name: String,
}

impl Store {
    /// The stored VAPID key pair `(private, public)`, base64url.
    pub async fn vapid_keys(&self) -> StoreResult<Option<(String, String)>> {
        Ok(
            sqlx::query_as("SELECT private_key, public_key FROM vapid_keys WHERE id = 1")
                .fetch_optional(&self.pool)
                .await?,
        )
    }

    /// Stores a key pair unless one exists; returns the pair in effect, so
    /// two servers starting at once agree on the first one.
    pub async fn init_vapid_keys(
        &self,
        private: &str,
        public: &str,
    ) -> StoreResult<(String, String)> {
        sqlx::query(
            "INSERT INTO vapid_keys (id, private_key, public_key) VALUES (1, $1, $2)
             ON CONFLICT (id) DO NOTHING",
        )
        .bind(private)
        .bind(public)
        .execute(&self.pool)
        .await?;
        Ok(self
            .vapid_keys()
            .await?
            .expect("the row was just inserted or already there"))
    }

    /// Stores (or moves to this user and session) a browser's subscription.
    /// Returns its id.
    pub async fn upsert_push_subscription(
        &self,
        user_id: i64,
        session_id: i64,
        sub: &NewPushSubscription,
    ) -> StoreResult<i64> {
        Ok(sqlx::query_scalar(
            "INSERT INTO push_subscriptions (user_id, session_id, endpoint, p256dh, auth, name)
             VALUES ($1, $2, $3, $4, $5, $6)
             ON CONFLICT (endpoint) DO UPDATE SET
                user_id = EXCLUDED.user_id, session_id = EXCLUDED.session_id,
                p256dh = EXCLUDED.p256dh, auth = EXCLUDED.auth, name = EXCLUDED.name,
                last_error = NULL, failures = 0
             RETURNING id",
        )
        .bind(user_id)
        .bind(session_id)
        .bind(&sub.endpoint)
        .bind(&sub.p256dh)
        .bind(&sub.auth)
        .bind(&sub.name)
        .fetch_one(&self.pool)
        .await?)
    }

    /// The user's push browsers, newest first; `current` marks the ones of
    /// `session_id`.
    pub async fn push_devices(
        &self,
        user_id: i64,
        session_id: i64,
    ) -> StoreResult<Vec<PushDevice>> {
        Ok(sqlx::query_as(
            "SELECT id, name, endpoint, created_at, last_sent_at, last_error,
                    session_id = $2 AS current
             FROM push_subscriptions WHERE user_id = $1 ORDER BY created_at DESC, id DESC",
        )
        .bind(user_id)
        .bind(session_id)
        .fetch_all(&self.pool)
        .await?)
    }

    /// Removes one of the user's push browsers (`NotFound` otherwise).
    pub async fn delete_push_subscription(&self, user_id: i64, id: i64) -> StoreResult<()> {
        expect_one(
            sqlx::query("DELETE FROM push_subscriptions WHERE id = $1 AND user_id = $2")
                .bind(id)
                .bind(user_id)
                .execute(&self.pool)
                .await?,
        )
    }

    /// Removes the user's subscription with this endpoint, if any; returns
    /// whether one was removed.
    pub async fn delete_push_endpoint(&self, user_id: i64, endpoint: &str) -> StoreResult<bool> {
        let done =
            sqlx::query("DELETE FROM push_subscriptions WHERE endpoint = $1 AND user_id = $2")
                .bind(endpoint)
                .bind(user_id)
                .execute(&self.pool)
                .await?;
        Ok(done.rows_affected() > 0)
    }

    /// Where to send a user's notifications (`only`: one subscription).
    /// Browsers whose session expired get nothing, though the hourly
    /// sweep may not have removed them yet.
    pub async fn push_targets(
        &self,
        user_id: i64,
        only: Option<i64>,
    ) -> StoreResult<Vec<PushTarget>> {
        Ok(sqlx::query_as(
            "SELECT p.id, p.endpoint, p.p256dh, p.auth
             FROM push_subscriptions p JOIN sessions s ON s.id = p.session_id
             WHERE p.user_id = $1 AND ($2::BIGINT IS NULL OR p.id = $2)
               AND (s.expires_at IS NULL OR s.expires_at > now())
             ORDER BY p.id",
        )
        .bind(user_id)
        .bind(only)
        .fetch_all(&self.pool)
        .await?)
    }

    /// Records a delivery: success clears the error, failure counts it.
    pub async fn record_push_result(&self, id: i64, error: Option<&str>) -> StoreResult<()> {
        sqlx::query(
            "UPDATE push_subscriptions SET
                last_sent_at = CASE WHEN $2::TEXT IS NULL THEN now() ELSE last_sent_at END,
                last_error = $2,
                failures = CASE WHEN $2::TEXT IS NULL THEN 0 ELSE failures + 1 END
             WHERE id = $1",
        )
        .bind(id)
        .bind(error.map(|e| e.chars().take(300).collect::<String>()))
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Forgets a subscription the push service no longer knows (404/410),
    /// whoever owns it.
    pub async fn drop_push_subscription(&self, id: i64) -> StoreResult<()> {
        sqlx::query("DELETE FROM push_subscriptions WHERE id = $1")
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// Users among `user_ids` who muted notifications for `feed_id`.
    pub async fn muted_subscribers(&self, feed_id: i64, user_ids: &[i64]) -> StoreResult<Vec<i64>> {
        Ok(sqlx::query_scalar(
            "SELECT user_id FROM subscriptions
             WHERE feed_id = $1 AND user_id = ANY($2) AND mute_notifications",
        )
        .bind(feed_id)
        .bind(user_ids)
        .fetch_all(&self.pool)
        .await?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{SessionKind, test_support::user};

    fn sub(endpoint: &str) -> NewPushSubscription {
        NewPushSubscription {
            endpoint: endpoint.into(),
            p256dh: "key".into(),
            auth: "auth".into(),
            name: "Firefox on Linux".into(),
        }
    }

    async fn session(store: &Store, user_id: i64, token: &[u8]) -> i64 {
        store
            .create_session(user_id, token, SessionKind::Browser, "", None, None)
            .await
            .unwrap()
            .id
    }

    #[sqlx::test(migrator = "crate::MIGRATOR")]
    async fn vapid_keys_are_made_once(pool: sqlx::PgPool) {
        let store = Store::from_pool(pool);
        assert!(store.vapid_keys().await.unwrap().is_none());
        let first = store.init_vapid_keys("priv1", "pub1").await.unwrap();
        assert_eq!(first, ("priv1".into(), "pub1".into()));
        // A second start (or a racing server) keeps the first pair.
        let again = store.init_vapid_keys("priv2", "pub2").await.unwrap();
        assert_eq!(again, first);
        assert_eq!(store.vapid_keys().await.unwrap(), Some(first));
    }

    #[sqlx::test(migrator = "crate::MIGRATOR")]
    async fn subscriptions_are_scoped_and_follow_their_session(pool: sqlx::PgPool) {
        let store = Store::from_pool(pool);
        let a = user(&store, "alpha").await;
        let b = user(&store, "bravo").await;
        let sa = session(&store, a.id, b"a1").await;
        let sa2 = session(&store, a.id, b"a2").await;
        let sb = session(&store, b.id, b"b1").await;

        let id = store
            .upsert_push_subscription(a.id, sa, &sub("https://push.example/1"))
            .await
            .unwrap();
        store
            .upsert_push_subscription(a.id, sa2, &sub("https://push.example/2"))
            .await
            .unwrap();
        // Subscribing again updates the same row.
        assert_eq!(
            store
                .upsert_push_subscription(a.id, sa, &sub("https://push.example/1"))
                .await
                .unwrap(),
            id
        );
        let devices = store.push_devices(a.id, sa).await.unwrap();
        assert_eq!(devices.len(), 2);
        assert_eq!(devices.iter().filter(|d| d.current).count(), 1);
        assert!(devices.iter().any(|d| d.current && d.id == id));
        assert!(store.push_devices(b.id, sb).await.unwrap().is_empty());
        assert_eq!(store.push_targets(a.id, None).await.unwrap().len(), 2);
        assert_eq!(store.push_targets(a.id, Some(id)).await.unwrap().len(), 1);
        assert!(store.push_targets(b.id, Some(id)).await.unwrap().is_empty());

        // Someone else can't delete it.
        assert!(matches!(
            store.delete_push_subscription(b.id, id).await,
            Err(crate::StoreError::NotFound)
        ));
        assert!(
            !store
                .delete_push_endpoint(b.id, "https://push.example/1")
                .await
                .unwrap()
        );

        // The same browser signed in as b moves the endpoint to b.
        store
            .upsert_push_subscription(b.id, sb, &sub("https://push.example/1"))
            .await
            .unwrap();
        assert_eq!(store.push_targets(a.id, None).await.unwrap().len(), 1);
        assert_eq!(store.push_targets(b.id, None).await.unwrap().len(), 1);

        // Signing out (the session goes) removes its subscription.
        store.delete_sessions(a.id, None).await.unwrap();
        assert!(store.push_targets(a.id, None).await.unwrap().is_empty());
        assert!(
            store
                .delete_push_endpoint(b.id, "https://push.example/1")
                .await
                .unwrap()
        );
    }

    #[sqlx::test(migrator = "crate::MIGRATOR")]
    async fn results_and_expired_subscriptions(pool: sqlx::PgPool) {
        let store = Store::from_pool(pool);
        let a = user(&store, "alpha").await;
        let s = session(&store, a.id, b"a").await;
        let id = store
            .upsert_push_subscription(a.id, s, &sub("https://push.example/x"))
            .await
            .unwrap();
        store
            .record_push_result(id, Some("the push service answered 500"))
            .await
            .unwrap();
        let d = &store.push_devices(a.id, s).await.unwrap()[0];
        assert_eq!(
            d.last_error.as_deref(),
            Some("the push service answered 500")
        );
        assert!(d.last_sent_at.is_none());
        store.record_push_result(id, None).await.unwrap();
        let d = &store.push_devices(a.id, s).await.unwrap()[0];
        assert!(d.last_error.is_none());
        assert!(d.last_sent_at.is_some());
        store.drop_push_subscription(id).await.unwrap();
        assert!(store.push_devices(a.id, s).await.unwrap().is_empty());
    }

    #[sqlx::test(migrator = "crate::MIGRATOR")]
    async fn an_expired_session_gets_no_pushes(pool: sqlx::PgPool) {
        let store = Store::from_pool(pool);
        let a = user(&store, "alpha").await;
        let idle = Some(std::time::Duration::from_secs(3600));
        let s = store
            .create_session(a.id, b"a", SessionKind::Browser, "", None, idle)
            .await
            .unwrap()
            .id;
        store
            .upsert_push_subscription(a.id, s, &sub("https://push.example/x"))
            .await
            .unwrap();
        assert_eq!(store.push_targets(a.id, None).await.unwrap().len(), 1);
        // Expired, but not swept yet (housekeeping runs hourly).
        sqlx::query("UPDATE sessions SET expires_at = now() - interval '1 second'")
            .execute(store.pool())
            .await
            .unwrap();
        assert!(store.push_targets(a.id, None).await.unwrap().is_empty());
    }
}
