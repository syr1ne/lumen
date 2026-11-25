//! Notification channels and server-wide secrets. Secret values arrive
//! already encrypted (see `lumen_core::secrets`); this layer only stores bytes.

pub use lumen_types::{Channel, ChannelConfig, ChannelInput, ChannelKind};

use crate::{Db, DbError, DbResult, now_ms};

/// What to do with a channel's stored secret on update.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SecretChange {
    Keep,
    Set(Vec<u8>),
    Clear,
}

#[derive(sqlx::FromRow)]
struct Row {
    id: i64,
    kind: String,
    name: String,
    enabled: bool,
    config_json: String,
    has_secret: bool,
    last_sent_at: Option<i64>,
    last_error: Option<String>,
    created_at: i64,
}

impl Row {
    fn into_channel(self) -> Option<Channel> {
        Some(Channel {
            id: self.id,
            kind: serde_json::from_value(serde_json::Value::String(self.kind)).ok()?,
            name: self.name,
            enabled: self.enabled,
            config: serde_json::from_str(&self.config_json).unwrap_or_default(),
            has_secret: self.has_secret,
            last_sent_at: self.last_sent_at,
            last_error: self.last_error,
            created_at: self.created_at,
        })
    }
}

const SELECT: &str =
    "SELECT id, kind, name, enabled, config_json, secret_enc IS NOT NULL AS has_secret,
    last_sent_at, last_error, created_at FROM notification_channels";

impl Db {
    pub async fn channels(&self, uid: i64) -> DbResult<Vec<Channel>> {
        let rows: Vec<Row> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "{SELECT} WHERE user_id = ? ORDER BY id"
        )))
        .bind(uid)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows.into_iter().filter_map(Row::into_channel).collect())
    }

    pub async fn channel(&self, id: i64) -> DbResult<Channel> {
        let row: Option<Row> =
            sqlx::query_as(sqlx::AssertSqlSafe(format!("{SELECT} WHERE id = ?")))
                .bind(id)
                .fetch_optional(&self.pool)
                .await?;
        row.and_then(Row::into_channel).ok_or(DbError::NotFound)
    }

    pub async fn channel_secret(&self, id: i64) -> DbResult<Option<Vec<u8>>> {
        Ok(
            sqlx::query_scalar("SELECT secret_enc FROM notification_channels WHERE id = ?")
                .bind(id)
                .fetch_optional(&self.pool)
                .await?
                .flatten(),
        )
    }

    pub async fn create_channel(
        &self,
        uid: i64,
        c: &ChannelInput,
        secret: Option<Vec<u8>>,
    ) -> DbResult<Channel> {
        let id: i64 = sqlx::query_scalar(
            "INSERT INTO notification_channels (user_id, kind, name, enabled, config_json, secret_enc, created_at)
             VALUES (?, ?, ?, ?, ?, ?, ?) RETURNING id",
        )
        .bind(uid)
        .bind(c.kind.as_str())
        .bind(c.name.trim())
        .bind(c.enabled)
        .bind(serde_json::to_string(&c.config)?)
        .bind(secret)
        .bind(now_ms())
        .fetch_one(&self.pool)
        .await?;
        self.channel(id).await
    }

    pub async fn update_channel(
        &self,
        id: i64,
        c: &ChannelInput,
        secret: SecretChange,
    ) -> DbResult<Channel> {
        self.channel(id).await?;
        sqlx::query(
            "UPDATE notification_channels SET name = ?, enabled = ?, config_json = ? WHERE id = ?",
        )
        .bind(c.name.trim())
        .bind(c.enabled)
        .bind(serde_json::to_string(&c.config)?)
        .bind(id)
        .execute(&self.pool)
        .await?;
        match secret {
            SecretChange::Keep => {}
            SecretChange::Set(b) => {
                sqlx::query("UPDATE notification_channels SET secret_enc = ? WHERE id = ?")
                    .bind(b)
                    .bind(id)
                    .execute(&self.pool)
                    .await?;
            }
            SecretChange::Clear => {
                sqlx::query("UPDATE notification_channels SET secret_enc = NULL WHERE id = ?")
                    .bind(id)
                    .execute(&self.pool)
                    .await?;
            }
        }
        self.channel(id).await
    }

    pub async fn delete_channel(&self, id: i64) -> DbResult<()> {
        let n = sqlx::query("DELETE FROM notification_channels WHERE id = ?")
            .bind(id)
            .execute(&self.pool)
            .await?
            .rows_affected();
        if n == 0 {
            return Err(DbError::NotFound);
        }
        Ok(())
    }

    /// Remember the outcome of the last delivery.
    pub async fn record_channel_result(&self, id: i64, error: Option<&str>) -> DbResult<()> {
        sqlx::query(
            "UPDATE notification_channels SET last_error = ?,
                last_sent_at = CASE WHEN ? IS NULL THEN ? ELSE last_sent_at END WHERE id = ?",
        )
        .bind(error)
        .bind(error)
        .bind(now_ms())
        .bind(id)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn secret(&self, key: &str) -> DbResult<Option<Vec<u8>>> {
        Ok(
            sqlx::query_scalar("SELECT value_enc FROM secrets WHERE key = ?")
                .bind(key)
                .fetch_optional(&self.pool)
                .await?,
        )
    }

    pub async fn set_secret(&self, key: &str, value: &[u8]) -> DbResult<()> {
        sqlx::query(
            "INSERT INTO secrets (key, value_enc, updated_at) VALUES (?, ?, ?)
             ON CONFLICT(key) DO UPDATE SET value_enc = excluded.value_enc, updated_at = excluded.updated_at",
        )
        .bind(key)
        .bind(value)
        .bind(now_ms())
        .execute(&self.pool)
        .await?;
        Ok(())
    }
}
