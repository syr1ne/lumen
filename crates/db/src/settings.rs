//! Typed application settings stored as key/value JSON rows.
//!
//! Only server-side settings needed by the engine live here for now; UI settings
//! (appearance, reading, shortcuts…) are added per milestone, each as a typed
//! struct so nothing opaque is ever stored.

use serde::{Deserialize, Serialize, de::DeserializeOwned};
use utoipa::ToSchema;

use crate::{Db, DbResult, now_ms};

/// Feed fetching / refresh behaviour.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(default, deny_unknown_fields)]
pub struct FetchSettings {
    /// Default refresh interval in seconds when nothing better is known.
    pub default_interval_secs: i64,
    /// Lower bound for adaptive intervals, in seconds.
    pub min_interval_secs: i64,
    /// Upper bound for adaptive intervals and error backoff, in seconds.
    pub max_interval_secs: i64,
    /// Global number of feeds fetched in parallel.
    pub concurrency: usize,
    /// Parallel requests allowed to a single host.
    pub per_host_concurrency: usize,
    pub request_timeout_secs: u64,
    /// `None` uses the built-in Lumen user agent.
    pub user_agent: Option<String>,
    /// Optional HTTP(S)/SOCKS proxy URL for feed requests.
    pub proxy: Option<String>,
    /// Base URL of the RSSHub instance used for `rsshub://` routes.
    pub rsshub_url: String,
    /// Keep read entries for this many days (`None` = forever). Starred and
    /// read-later entries are always kept.
    pub retention_days: Option<i64>,
}

impl Default for FetchSettings {
    fn default() -> Self {
        Self {
            default_interval_secs: 30 * 60,
            min_interval_secs: 5 * 60,
            max_interval_secs: 24 * 60 * 60,
            concurrency: 16,
            per_host_concurrency: 2,
            request_timeout_secs: 30,
            user_agent: None,
            proxy: None,
            rsshub_url: "https://rsshub.app".into(),
            retention_days: None,
        }
    }
}

/// Images and media handling.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(default, deny_unknown_fields)]
pub struct MediaSettings {
    /// Compute image dimensions for new entries (needed for stable gallery layouts).
    pub probe_dimensions: bool,
    /// Compute a blurhash placeholder for each entry's first image.
    pub blurhash: bool,
    /// Serve feed images through Lumen's proxy (hides your IP and referrer from
    /// image hosts, works around hotlink protection, caches on disk).
    pub proxy_images: bool,
    /// Disk cache size for proxied images, in MB. 0 disables caching.
    pub image_cache_mb: u64,
}

impl Default for MediaSettings {
    fn default() -> Self {
        Self {
            probe_dimensions: true,
            blurhash: true,
            proxy_images: true,
            image_cache_mb: 256,
        }
    }
}

impl SettingsGroup for MediaSettings {
    const KEY: &'static str = "media";
}

/// A settings group with a fixed storage key.
pub trait SettingsGroup: Serialize + DeserializeOwned + Default {
    const KEY: &'static str;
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
