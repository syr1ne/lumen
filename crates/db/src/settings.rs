//! Typed application settings stored as key/value JSON rows.
//!
//! Groups are either server-wide (`fetch`, `media`, `server`; stored with
//! `user_id = 0`, changed by admins) or per user (`ui`, `ai`). The two kinds
//! are separate traits, so code can't read a user's group without saying
//! whose.

use serde::{Serialize, de::DeserializeOwned};

pub use lumen_types::{FetchSettings, MediaSettings, ServerSettings, UiSettings};

use crate::{Db, DbResult, now_ms};

/// A settings group with a fixed storage key.
pub trait SettingsGroup: Serialize + DeserializeOwned + Default {
    const KEY: &'static str;
}

/// One value for the whole server.
pub trait GlobalSettings: SettingsGroup {}

/// One value per user.
pub trait UserSettings: SettingsGroup {}

impl SettingsGroup for MediaSettings {
    const KEY: &'static str = "media";
}
impl GlobalSettings for MediaSettings {}

impl SettingsGroup for FetchSettings {
    const KEY: &'static str = "fetch";
}
impl GlobalSettings for FetchSettings {}

impl SettingsGroup for ServerSettings {
    const KEY: &'static str = "server";
}
impl GlobalSettings for ServerSettings {}

impl SettingsGroup for UiSettings {
    const KEY: &'static str = "ui";
}
impl UserSettings for UiSettings {}

/// Rows of server-wide groups.
const SERVER: i64 = 0;

impl Db {
    async fn load_group<T: SettingsGroup>(&self, uid: i64) -> DbResult<T> {
        let raw: Option<String> =
            sqlx::query_scalar("SELECT value_json FROM settings WHERE user_id = ? AND key = ?")
                .bind(uid)
                .bind(T::KEY)
                .fetch_optional(&self.pool)
                .await?;
        Ok(match raw {
            Some(s) => serde_json::from_str(&s).unwrap_or_else(|e| {
                tracing::warn!(key = T::KEY, error = %e, "invalid stored settings; using defaults");
                T::default()
            }),
            None => T::default(),
        })
    }

    async fn store_group<T: SettingsGroup>(&self, uid: i64, value: &T) -> DbResult<()> {
        sqlx::query(
            "INSERT INTO settings (user_id, key, value_json, updated_at) VALUES (?, ?, ?, ?)
             ON CONFLICT(user_id, key) DO UPDATE SET value_json = excluded.value_json,
                updated_at = excluded.updated_at",
        )
        .bind(uid)
        .bind(T::KEY)
        .bind(serde_json::to_string(value)?)
        .bind(now_ms())
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    async fn delete_group<T: SettingsGroup>(&self, uid: i64) -> DbResult<()> {
        sqlx::query("DELETE FROM settings WHERE user_id = ? AND key = ?")
            .bind(uid)
            .bind(T::KEY)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// A server-wide group, falling back to defaults (and for invalid stored
    /// JSON, logging and falling back rather than failing).
    pub async fn settings<T: GlobalSettings>(&self) -> DbResult<T> {
        self.load_group(SERVER).await
    }

    pub async fn save_settings<T: GlobalSettings>(&self, value: &T) -> DbResult<()> {
        self.store_group(SERVER, value).await
    }

    pub async fn reset_settings<T: GlobalSettings>(&self) -> DbResult<()> {
        self.delete_group::<T>(SERVER).await
    }

    /// A user's group.
    pub async fn user_settings<T: UserSettings>(&self, uid: i64) -> DbResult<T> {
        self.load_group(uid).await
    }

    pub async fn save_user_settings<T: UserSettings>(&self, uid: i64, value: &T) -> DbResult<()> {
        self.store_group(uid, value).await
    }

    pub async fn reset_user_settings<T: UserSettings>(&self, uid: i64) -> DbResult<()> {
        self.delete_group::<T>(uid).await
    }
}
