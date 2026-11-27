//! Key/value settings stored as JSON: server-wide (admin) and per user. The
//! API layer owns the typed structs and their defaults; the store only moves
//! JSON.

use serde::{Serialize, de::DeserializeOwned};

use crate::{Store, StoreError, StoreResult};

impl Store {
    /// Reads a server setting; `None` when it was never set.
    pub async fn server_setting<T: DeserializeOwned>(&self, key: &str) -> StoreResult<Option<T>> {
        let value: Option<serde_json::Value> =
            sqlx::query_scalar("SELECT value FROM server_settings WHERE key = $1")
                .bind(key)
                .fetch_optional(&self.pool)
                .await?;
        decode(value)
    }

    pub async fn set_server_setting<T: Serialize>(&self, key: &str, value: &T) -> StoreResult<()> {
        sqlx::query(
            "INSERT INTO server_settings (key, value) VALUES ($1, $2)
             ON CONFLICT (key) DO UPDATE SET value = EXCLUDED.value, updated_at = now()",
        )
        .bind(key)
        .bind(encode(value)?)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Reads one of a user's settings; `None` when it was never set.
    pub async fn user_setting<T: DeserializeOwned>(
        &self,
        user_id: i64,
        key: &str,
    ) -> StoreResult<Option<T>> {
        let value: Option<serde_json::Value> =
            sqlx::query_scalar("SELECT value FROM user_settings WHERE user_id = $1 AND key = $2")
                .bind(user_id)
                .bind(key)
                .fetch_optional(&self.pool)
                .await?;
        decode(value)
    }

    pub async fn set_user_setting<T: Serialize>(
        &self,
        user_id: i64,
        key: &str,
        value: &T,
    ) -> StoreResult<()> {
        sqlx::query(
            "INSERT INTO user_settings (user_id, key, value) VALUES ($1, $2, $3)
             ON CONFLICT (user_id, key) DO UPDATE SET value = EXCLUDED.value, updated_at = now()",
        )
        .bind(user_id)
        .bind(key)
        .bind(encode(value)?)
        .execute(&self.pool)
        .await?;
        Ok(())
    }
}

fn encode<T: Serialize>(value: &T) -> StoreResult<serde_json::Value> {
    serde_json::to_value(value).map_err(|e| StoreError::Invalid(format!("setting: {e}")))
}

fn decode<T: DeserializeOwned>(value: Option<serde_json::Value>) -> StoreResult<Option<T>> {
    value
        .map(serde_json::from_value)
        .transpose()
        .map_err(|e| StoreError::Invalid(format!("stored setting: {e}")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::user;

    #[sqlx::test(migrator = "crate::MIGRATOR")]
    async fn round_trip(pool: sqlx::PgPool) {
        let store = Store::from_pool(pool);
        assert_eq!(store.server_setting::<String>("mode").await.unwrap(), None);
        store.set_server_setting("mode", &"open").await.unwrap();
        store.set_server_setting("mode", &"closed").await.unwrap();
        assert_eq!(
            store.server_setting::<String>("mode").await.unwrap(),
            Some("closed".to_owned())
        );

        let u = user(&store, "a@example.com").await;
        store
            .set_user_setting(u.id, "theme", &"dark")
            .await
            .unwrap();
        assert_eq!(
            store.user_setting::<String>(u.id, "theme").await.unwrap(),
            Some("dark".to_owned())
        );
    }
}
