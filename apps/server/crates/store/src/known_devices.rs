//! Known devices: browsers and apps that have signed in to an account
//! before. Each holds a random key; only its SHA-256 is stored. Sign-in uses
//! them to tell the owner from strangers when an account is under attack.

use crate::{Store, StoreResult};

/// Most known devices kept per account; signing in on another one forgets
/// the one used longest ago.
pub const MAX_KNOWN_DEVICES: i64 = 20;

/// Known devices unused this long are forgotten (the cookie is gone by
/// then too).
const KNOWN_DEVICE_DAYS: i32 = 400;

impl Store {
    /// Whether this key belongs to a known device of the account; marks it
    /// used when it does.
    pub async fn is_known_device(&self, user_id: i64, key_hash: &[u8]) -> StoreResult<bool> {
        let done = sqlx::query(
            "UPDATE known_devices SET last_used_at = now()
             WHERE user_id = $1 AND key_hash = $2",
        )
        .bind(user_id)
        .bind(key_hash)
        .execute(&self.pool)
        .await?;
        Ok(done.rows_affected() > 0)
    }

    /// Remembers a device after a successful sign-in, forgetting the
    /// account's least recently used ones past [`MAX_KNOWN_DEVICES`].
    pub async fn remember_device(&self, user_id: i64, key_hash: &[u8]) -> StoreResult<()> {
        let mut tx = self.pool.begin().await?;
        sqlx::query("INSERT INTO known_devices (user_id, key_hash) VALUES ($1, $2)")
            .bind(user_id)
            .bind(key_hash)
            .execute(&mut *tx)
            .await?;
        sqlx::query(
            "DELETE FROM known_devices WHERE user_id = $1 AND id NOT IN (
                 SELECT id FROM known_devices WHERE user_id = $1
                 ORDER BY last_used_at DESC, id DESC LIMIT $2)",
        )
        .bind(user_id)
        .bind(MAX_KNOWN_DEVICES)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(())
    }

    /// Forgets an account's known devices (a password change or reset), all
    /// but `keep` when given.
    pub async fn forget_devices(&self, user_id: i64, keep: Option<&[u8]>) -> StoreResult<u64> {
        let done = sqlx::query(
            "DELETE FROM known_devices
             WHERE user_id = $1 AND ($2::BYTEA IS NULL OR key_hash <> $2)",
        )
        .bind(user_id)
        .bind(keep)
        .execute(&self.pool)
        .await?;
        Ok(done.rows_affected())
    }

    /// Forgets devices unused for longer than a browser keeps the cookie.
    pub async fn delete_stale_known_devices(&self) -> StoreResult<u64> {
        let done = sqlx::query(
            "DELETE FROM known_devices WHERE last_used_at < now() - make_interval(days => $1)",
        )
        .bind(KNOWN_DEVICE_DAYS)
        .execute(&self.pool)
        .await?;
        Ok(done.rows_affected())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::user;

    #[sqlx::test(migrator = "crate::MIGRATOR")]
    async fn known_devices_are_per_account_capped_and_forgettable(pool: sqlx::PgPool) {
        let store = Store::from_pool(pool.clone());
        let a = user(&store, "alpha").await;
        let b = user(&store, "bravo").await;
        store.remember_device(a.id, b"key-a").await.unwrap();
        assert!(store.is_known_device(a.id, b"key-a").await.unwrap());
        // Another account's key, or an unknown one, isn't known.
        assert!(!store.is_known_device(b.id, b"key-a").await.unwrap());
        assert!(!store.is_known_device(a.id, b"other").await.unwrap());

        // Past the cap the least recently used go.
        for i in 0..MAX_KNOWN_DEVICES {
            store
                .remember_device(a.id, format!("k{i}").as_bytes())
                .await
                .unwrap();
        }
        let n: i64 = sqlx::query_scalar("SELECT count(*) FROM known_devices WHERE user_id = $1")
            .bind(a.id)
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(n, MAX_KNOWN_DEVICES);
        assert!(!store.is_known_device(a.id, b"key-a").await.unwrap());

        // Forget all but one.
        store.forget_devices(a.id, Some(b"k3")).await.unwrap();
        assert!(store.is_known_device(a.id, b"k3").await.unwrap());
        assert!(!store.is_known_device(a.id, b"k4").await.unwrap());
        store.forget_devices(a.id, None).await.unwrap();
        assert!(!store.is_known_device(a.id, b"k3").await.unwrap());

        // Stale ones are swept.
        store.remember_device(b.id, b"old").await.unwrap();
        sqlx::query("UPDATE known_devices SET last_used_at = now() - interval '401 days'")
            .execute(&pool)
            .await
            .unwrap();
        assert_eq!(store.delete_stale_known_devices().await.unwrap(), 1);
    }
}
