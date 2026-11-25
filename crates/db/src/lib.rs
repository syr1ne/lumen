//! Lumen persistence layer: SQLite (WAL) via sqlx, migrations, repositories and FTS5 search.

pub mod accounts;
pub mod ai;
pub mod channels;
pub mod chat;
pub mod collections;
pub mod entries;
pub mod feeds;
pub mod folders;
pub mod highlights;
pub mod integrations;
pub mod jobs;
pub mod mcp;
pub mod models;
pub mod playback;
pub mod rules;
pub mod settings;

use std::{path::Path, str::FromStr, time::Duration};

pub use sqlx::SqlitePool;
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions, SqliteSynchronous};

pub use models::*;

pub static MIGRATOR: sqlx::migrate::Migrator = sqlx::migrate!("./migrations");

#[derive(Debug, thiserror::Error)]
pub enum DbError {
    #[error("not found")]
    NotFound,
    #[error("conflict: {0}")]
    Conflict(String),
    #[error("invalid: {0}")]
    Invalid(String),
    #[error(transparent)]
    Sqlx(#[from] sqlx::Error),
    #[error(transparent)]
    Migrate(#[from] sqlx::migrate::MigrateError),
    #[error(transparent)]
    Json(#[from] serde_json::Error),
}

pub type DbResult<T> = Result<T, DbError>;

/// Handle to the database. Cheap to clone.
#[derive(Clone, Debug)]
pub struct Db {
    pub pool: SqlitePool,
}

impl Db {
    /// Open (creating if needed) the database file at `path` and run migrations.
    pub async fn open(path: &Path) -> DbResult<Self> {
        let url = format!("sqlite://{}", path.display());
        let opts = SqliteConnectOptions::from_str(&url)?
            .create_if_missing(true)
            .journal_mode(SqliteJournalMode::Wal)
            .synchronous(SqliteSynchronous::Normal)
            .foreign_keys(true)
            .busy_timeout(Duration::from_secs(10))
            .pragma("temp_store", "memory")
            .pragma("mmap_size", "268435456")
            .pragma("cache_size", "-32000");
        let pool = SqlitePoolOptions::new()
            .max_connections(8)
            .min_connections(1)
            .connect_with(opts)
            .await?;
        Self::from_pool(pool).await
    }

    /// In-memory database for tests. A single connection keeps the DB alive.
    pub async fn open_in_memory() -> DbResult<Self> {
        let opts = SqliteConnectOptions::from_str("sqlite::memory:")?.foreign_keys(true);
        let pool = SqlitePoolOptions::new()
            .max_connections(1)
            .idle_timeout(None)
            .max_lifetime(None)
            .connect_with(opts)
            .await?;
        Self::from_pool(pool).await
    }

    async fn from_pool(pool: SqlitePool) -> DbResult<Self> {
        MIGRATOR.run(&pool).await?;
        Ok(Self { pool })
    }

    /// Run `VACUUM` and `PRAGMA optimize`.
    pub async fn vacuum(&self) -> DbResult<()> {
        sqlx::query("PRAGMA optimize").execute(&self.pool).await?;
        sqlx::query("VACUUM").execute(&self.pool).await?;
        Ok(())
    }

    /// A consistent copy of the whole database at `path` (`VACUUM INTO`),
    /// safe while the server keeps running.
    pub async fn backup_to(&self, path: &std::path::Path) -> DbResult<()> {
        sqlx::query("VACUUM INTO ?")
            .bind(path.to_string_lossy().to_string())
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// Rebuild the FTS index from the entries table.
    pub async fn rebuild_search_index(&self) -> DbResult<()> {
        sqlx::query("INSERT INTO entries_fts(entries_fts) VALUES('rebuild')")
            .execute(&self.pool)
            .await?;
        Ok(())
    }
}

/// Current time in unix milliseconds.
pub fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}
