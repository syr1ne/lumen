//! PostgreSQL storage: migrations and every SQL query. No other crate writes
//! SQL.
//!
//! [`Store`] wraps a connection pool; each area (users, sessions, feeds, …)
//! adds its methods in its own module. Methods that act for a user take the
//! user id and only touch that user's rows, so ownership checks live here, in
//! the query, rather than in every caller.

use std::time::Duration;

use sqlx::{
    PgPool,
    postgres::{PgConnectOptions, PgPoolOptions},
};

/// `format!` for SQL text built only from this crate's constant column lists;
/// values are always bound, never formatted in.
macro_rules! sql {
    ($($t:tt)*) => {
        sqlx::AssertSqlSafe(format!($($t)*))
    };
}

pub mod entries;
pub mod export;
pub mod feeds;
pub mod folders;
pub mod hidden;
pub mod highlights;
pub mod invites;
pub mod jobs;
pub mod known_devices;
pub mod playback;
pub mod preferences;
pub mod push;
pub mod retention;
pub mod rules;
pub mod sessions;
pub mod settings;
pub mod subscriptions;
pub mod users;

pub use chrono::{DateTime, Utc};
pub use entries::{
    Entry, EntryBatch, EntryQuery, EntryStatePatch, EntrySummary, MAX_SEARCH_CHARS, MarkReadBounds,
    MarkReadScope, NewEntry, OpenMode, RuleEffect, RuleEntry, ScanQuery, search_text,
};
pub use export::SavedEntry;
pub use feeds::{Feed, FetchError, FetchSuccess, refresh_job_key};
pub use folders::{
    CATEGORIES, FOLDER_COLORS, Folder, FolderSettingsPatch, FolderUpdate, RestoredFolder,
    RestoredParent,
};
pub use hidden::{HIDDEN_IDLE_SECS, HiddenFeeds};
pub use highlights::{
    HIGHLIGHT_COLORS, Highlight, HighlightBody, HighlightPatch, HighlightQuery, ListedHighlight,
    NewHighlight,
};
pub use invites::Invite;
pub use jobs::Job;
pub use playback::{Playback, PlaybackSave};
pub use preferences::Preferences;
pub use push::{NewPushSubscription, PushDevice, PushTarget};
pub use rules::{Rule, RuleInput, RuleSource};
pub use sessions::{Session, SessionAuth, SessionKind};
pub use subscriptions::{
    MAX_BULK, NewSubscription, REFRESH_INTERVAL_SECS, RefreshOverride, RestoredSubscription,
    Subscription, SubscriptionPatch, SubscriptionStats,
};
pub use users::{AdminUser, NewUser, User, UserCounts};

/// The embedded migrations (`crates/store/migrations`).
pub static MIGRATOR: sqlx::migrate::Migrator = sqlx::migrate!("./migrations");

/// Errors from the store. Database errors that callers can act on are mapped
/// to their own variants; the rest stay as [`StoreError::Db`].
#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    /// The row does not exist, or it belongs to another user.
    #[error("not found")]
    NotFound,
    /// A unique constraint was violated (for example a duplicate username).
    #[error("already exists: {0}")]
    Conflict(String),
    /// The request is well formed but not allowed by the data (for example a
    /// folder moved into its own descendant, or a used invite code).
    #[error("{0}")]
    Invalid(String),
    /// An update named a version (`updated_at`) that is no longer current:
    /// the row changed since the client loaded it.
    #[error("{0}")]
    Stale(String),
    #[error("database: {0}")]
    Db(sqlx::Error),
    #[error("migration: {0}")]
    Migrate(#[from] sqlx::migrate::MigrateError),
}

impl From<sqlx::Error> for StoreError {
    fn from(err: sqlx::Error) -> Self {
        match &err {
            sqlx::Error::RowNotFound => StoreError::NotFound,
            sqlx::Error::Database(db) if db.code().as_deref() == Some("23505") => {
                StoreError::Conflict(db.constraint().unwrap_or("unique").to_owned())
            }
            // Lumen's own checks in the database (the category invariant,
            // migration 0017): the message says what was refused.
            sqlx::Error::Database(db) if db.code().as_deref() == Some("LU001") => {
                StoreError::Invalid(db.message().to_owned())
            }
            // character_not_in_repertoire / untranslatable_character: a NUL
            // character in text or JSON, which PostgreSQL can't store.
            sqlx::Error::Database(db)
                if matches!(db.code().as_deref(), Some("22021" | "22P05")) =>
            {
                StoreError::Invalid("text can't contain NUL characters".into())
            }
            _ => StoreError::Db(err),
        }
    }
}

pub type StoreResult<T> = Result<T, StoreError>;

/// The longest any single statement may run.
const STATEMENT_TIMEOUT: &str = "15s";

/// Connection settings for [`Store::connect`].
#[derive(Debug, Clone)]
pub struct StoreOptions {
    pub max_connections: u32,
    pub acquire_timeout: Duration,
}

impl Default for StoreOptions {
    fn default() -> Self {
        Self {
            max_connections: 16,
            acquire_timeout: Duration::from_secs(10),
        }
    }
}

/// The database handle. Cheap to clone.
#[derive(Debug, Clone)]
pub struct Store {
    pool: PgPool,
}

impl Store {
    /// Connects to `database_url` (a `postgres://` URL).
    pub async fn connect(database_url: &str, options: &StoreOptions) -> StoreResult<Self> {
        let connect: PgConnectOptions = database_url.parse()?;
        let pool = PgPoolOptions::new()
            .max_connections(options.max_connections)
            .acquire_timeout(options.acquire_timeout)
            // No query runs longer than this: a slow one (a search the
            // index can't serve) can't hold the pool.
            .connect_with(
                connect
                    .application_name("lumen-server")
                    .options([("statement_timeout", STATEMENT_TIMEOUT)]),
            )
            .await?;
        Ok(Self { pool })
    }

    /// Wraps an existing pool (tests use this with `#[sqlx::test]`).
    pub fn from_pool(pool: PgPool) -> Self {
        Self { pool }
    }

    /// Applies pending migrations. Safe to run on every start; concurrent
    /// servers serialise on sqlx's advisory lock.
    ///
    /// Runs on a connection of its own without the pool's statement
    /// timeout: building an index on a large library can take longer than a
    /// query may, and a migration cut off half-way would stop the server
    /// from starting. The connection is closed afterwards rather than
    /// returned to the pool with the timeout off.
    pub async fn migrate(&self) -> StoreResult<()> {
        let mut conn = self.pool.acquire().await?.detach();
        let result = async {
            sqlx::query("SET statement_timeout = 0")
                .execute(&mut conn)
                .await?;
            MIGRATOR.run(&mut conn).await?;
            Ok(())
        }
        .await;
        let _ = sqlx::Connection::close(conn).await;
        result
    }

    /// Checks the database answers (used by the health endpoint).
    pub async fn ping(&self) -> StoreResult<()> {
        sqlx::query("SELECT 1").execute(&self.pool).await?;
        Ok(())
    }

    pub fn pool(&self) -> &PgPool {
        &self.pool
    }
}

/// Fails with [`StoreError::NotFound`] when an UPDATE or DELETE touched no row.
pub(crate) fn expect_one(result: sqlx::postgres::PgQueryResult) -> StoreResult<()> {
    if result.rows_affected() == 0 {
        Err(StoreError::NotFound)
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod migration_tests;

#[cfg(test)]
mod migrate_tests {
    use sqlx::postgres::{PgConnectOptions, PgPoolOptions};

    use super::*;

    /// Migrations aren't held to the statement timeout queries get: one that
    /// builds an index on a large library must not be cut off at startup.
    /// (1 ms: every migration of any size goes over it.)
    #[sqlx::test(migrations = false)]
    async fn migrations_ignore_the_statement_timeout(
        pool_options: PgPoolOptions,
        connect: PgConnectOptions,
    ) {
        let strict = pool_options
            .clone()
            .max_connections(2)
            .connect_with(connect.clone().options([("statement_timeout", "1ms")]))
            .await
            .unwrap();
        Store::from_pool(strict).migrate().await.unwrap();
        // 0018: the cross-feed timeline order has its index.
        let pool = pool_options.connect_with(connect).await.unwrap();
        let indexed: bool = sqlx::query_scalar("SELECT to_regclass('entries_time') IS NOT NULL")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert!(indexed);
    }
}

#[cfg(test)]
pub(crate) mod test_support {
    use super::*;

    /// Creates a user directly, for tests that need an owner.
    pub async fn user(store: &Store, username: &str) -> User {
        store
            .create_user(NewUser {
                username: username.to_owned(),
                name: String::new(),
                password_hash: "x".to_owned(),
                invite_code_hash: None,
                first_only: false,
            })
            .await
            .unwrap()
    }

    /// Makes every feed older than the orphan sweep's grace period.
    pub async fn age_feeds(store: &Store) {
        sqlx::query("UPDATE feeds SET created_at = created_at - interval '1 day'")
            .execute(store.pool())
            .await
            .unwrap();
    }
}
