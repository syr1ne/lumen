//! Typed application settings stored as key/value JSON rows.
//!
//! Only server-side settings needed by the engine live here for now; UI settings
//! (appearance, reading, shortcuts…) are added per milestone, each as a typed
//! struct so nothing opaque is ever stored.

use serde::{Serialize, de::DeserializeOwned};

pub use lumen_types::{FetchSettings, MediaSettings, UiSettings};

use crate::{Db, DbResult, now_ms};

impl SettingsGroup for MediaSettings {
    const KEY: &'static str = "media";
}

/// A settings group with a fixed storage key.
pub trait SettingsGroup: Serialize + DeserializeOwned + Default {
    const KEY: &'static str;
}

impl SettingsGroup for UiSettings {
    const KEY: &'static str = "ui";
}

impl SettingsGroup for FetchSettings {
    const KEY: &'static str = "fetch";
}

impl Db {
    /// Load a settings group, falling back to defaults (and for unknown/invalid
    /// stored JSON, logging and falling back rather than failing).
    pub async fn settings<T: SettingsGroup>(&self) -> DbResult<T> {
        let raw: Option<String> =
            sqlx::query_scalar("SELECT value_json FROM settings WHERE key = ?")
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

    pub async fn save_settings<T: SettingsGroup>(&self, value: &T) -> DbResult<()> {
        sqlx::query(
            "INSERT INTO settings (key, value_json, updated_at) VALUES (?, ?, ?)
             ON CONFLICT(key) DO UPDATE SET value_json = excluded.value_json, updated_at = excluded.updated_at",
        )
        .bind(T::KEY)
        .bind(serde_json::to_string(value)?)
        .bind(now_ms())
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn reset_settings<T: SettingsGroup>(&self) -> DbResult<()> {
        sqlx::query("DELETE FROM settings WHERE key = ?")
            .bind(T::KEY)
            .execute(&self.pool)
            .await?;
        Ok(())
    }
}
