//! Browser sessions and per-device bearer tokens. Both are a random secret
//! held by the client; the store keeps only its SHA-256.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::{Store, StoreResult, User, expect_one};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum SessionKind {
    /// A web browser, authenticated by an HttpOnly cookie.
    Browser,
    /// A desktop or mobile app, authenticated by a bearer token.
    Device,
    /// An API token made in Settings for scripts or another reader: a
    /// named bearer token with full access, until revoked.
    Token,
}

impl SessionKind {
    fn as_str(self) -> &'static str {
        match self {
            SessionKind::Browser => "browser",
            SessionKind::Device => "device",
            SessionKind::Token => "token",
        }
    }

    fn parse(s: &str) -> Self {
        match s {
            "device" => SessionKind::Device,
            "token" => SessionKind::Token,
            _ => SessionKind::Browser,
        }
    }
}

/// A signed-in browser or device, as listed in Settings.
#[derive(Debug, Clone, Serialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Session {
    pub id: i64,
    pub kind: SessionKind,
    pub name: String,
    pub user_agent: Option<String>,
    pub created_at: DateTime<Utc>,
    pub last_used_at: DateTime<Utc>,
    pub expires_at: Option<DateTime<Utc>>,
}

/// A resolved session: who is signed in, and whether this request renewed
/// the session's idle expiry (browsers then get a fresh cookie).
#[derive(Debug, Clone)]
pub struct SessionAuth {
    pub session: Session,
    pub user: User,
    pub renewed: bool,
    /// Hidden feeds are unlocked for this session (and this request moved
    /// the end of the idle window).
    pub hidden_unlocked: bool,
}

#[derive(sqlx::FromRow)]
struct AuthRow {
    id: i64,
    kind: String,
    name: String,
    user_agent: Option<String>,
    created_at: DateTime<Utc>,
    last_used_at: DateTime<Utc>,
    expires_at: Option<DateTime<Utc>>,
    idle_timeout_secs: Option<i32>,
    stale: bool,
    hidden_unlocked: bool,
    hidden_stale: bool,
    u_id: i64,
    u_email: String,
    u_name: String,
    u_is_admin: bool,
    u_disabled: bool,
    u_created_at: DateTime<Utc>,
    u_last_login_at: Option<DateTime<Utc>>,
}

#[derive(sqlx::FromRow)]
struct SessionRow {
    id: i64,
    kind: String,
    name: String,
    user_agent: Option<String>,
    created_at: DateTime<Utc>,
    last_used_at: DateTime<Utc>,
    expires_at: Option<DateTime<Utc>>,
}

impl From<SessionRow> for Session {
    fn from(r: SessionRow) -> Self {
        Session {
            id: r.id,
            kind: SessionKind::parse(&r.kind),
            name: r.name,
            user_agent: r.user_agent,
            created_at: r.created_at,
            last_used_at: r.last_used_at,
            expires_at: r.expires_at,
        }
    }
}

const SESSION_COLUMNS: &str = "id, kind, name, user_agent, created_at, last_used_at, expires_at";

impl Store {
    /// Records a new session or device token and returns it. With an
    /// `idle_timeout`, the session expires that long after its last use;
    /// without one it lasts until revoked.
    pub async fn create_session(
        &self,
        user_id: i64,
        token_hash: &[u8],
        kind: SessionKind,
        name: &str,
        user_agent: Option<&str>,
        idle_timeout: Option<std::time::Duration>,
    ) -> StoreResult<Session> {
        let idle_secs = idle_timeout.map(|d| i32::try_from(d.as_secs()).unwrap_or(i32::MAX));
        let row: SessionRow = sqlx::query_as(sql!(
            "INSERT INTO sessions (user_id, token_hash, kind, name, user_agent,
                                   idle_timeout_secs, expires_at)
             VALUES ($1, $2, $3, $4, $5, $6, now() + make_interval(secs => $6))
             RETURNING {SESSION_COLUMNS}"
        ))
        .bind(user_id)
        .bind(token_hash)
        .bind(kind.as_str())
        .bind(name)
        .bind(user_agent)
        .bind(idle_secs)
        .fetch_one(&self.pool)
        .await?;
        Ok(row.into())
    }

    /// Resolves a token hash to its session and enabled, unexpired account.
    /// One read; a write only when the session was last refreshed over a
    /// minute ago (then `last_used_at` moves, and so does the expiry of a
    /// session with an idle timeout: [`SessionAuth::renewed`]), or when
    /// hidden feeds are unlocked and their idle window last moved over 30
    /// seconds ago (it then starts again: [`HIDDEN_IDLE_SECS`]).
    ///
    /// [`HIDDEN_IDLE_SECS`]: crate::HIDDEN_IDLE_SECS
    pub async fn session_user(&self, token_hash: &[u8]) -> StoreResult<Option<SessionAuth>> {
        let row: Option<AuthRow> = sqlx::query_as(
            "SELECT s.id, s.kind, s.name, s.user_agent, s.created_at, s.last_used_at,
                    s.expires_at, s.idle_timeout_secs,
                    s.last_used_at < now() - interval '1 minute' AS stale,
                    COALESCE(s.hidden_until > now(), false) AS hidden_unlocked,
                    COALESCE(s.hidden_until > now()
                             AND s.hidden_until < now() + make_interval(secs => $2 - 30),
                             false) AS hidden_stale,
                    u.id AS u_id, u.email AS u_email, u.name AS u_name, u.is_admin AS u_is_admin,
                    u.disabled AS u_disabled, u.created_at AS u_created_at,
                    u.last_login_at AS u_last_login_at
             FROM sessions s JOIN users u ON u.id = s.user_id
             WHERE s.token_hash = $1 AND NOT u.disabled
               AND (s.expires_at IS NULL OR s.expires_at > now())",
        )
        .bind(token_hash)
        .bind(crate::HIDDEN_IDLE_SECS)
        .fetch_optional(&self.pool)
        .await?;
        let Some(row) = row else {
            return Ok(None);
        };
        if row.stale || row.hidden_stale {
            sqlx::query(
                "UPDATE sessions SET last_used_at = now(),
                     expires_at = CASE WHEN idle_timeout_secs IS NOT NULL
                                       THEN now() + make_interval(secs => idle_timeout_secs)
                                       ELSE expires_at END,
                     hidden_until = CASE WHEN hidden_until > now()
                                         THEN now() + make_interval(secs => $2)
                                         END
                 WHERE id = $1",
            )
            .bind(row.id)
            .bind(crate::HIDDEN_IDLE_SECS)
            .execute(&self.pool)
            .await?;
        }
        let renewed = (row.stale || row.hidden_stale) && row.idle_timeout_secs.is_some();
        Ok(Some(SessionAuth {
            session: SessionRow {
                id: row.id,
                kind: row.kind,
                name: row.name,
                user_agent: row.user_agent,
                created_at: row.created_at,
                last_used_at: row.last_used_at,
                expires_at: row.expires_at,
            }
            .into(),
            user: User {
                id: row.u_id,
                email: row.u_email,
                name: row.u_name,
                is_admin: row.u_is_admin,
                disabled: row.u_disabled,
                created_at: row.u_created_at,
                last_login_at: row.u_last_login_at,
            },
            renewed,
            hidden_unlocked: row.hidden_unlocked,
        }))
    }

    /// The account's sessions and device tokens, most recently used first.
    pub async fn sessions(&self, user_id: i64) -> StoreResult<Vec<Session>> {
        let rows: Vec<SessionRow> = sqlx::query_as(sql!(
            "SELECT {SESSION_COLUMNS} FROM sessions
             WHERE user_id = $1 AND (expires_at IS NULL OR expires_at > now())
             ORDER BY last_used_at DESC, id DESC"
        ))
        .bind(user_id)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows.into_iter().map(Into::into).collect())
    }

    /// Revokes one of the account's sessions or tokens.
    pub async fn delete_session(&self, user_id: i64, id: i64) -> StoreResult<()> {
        expect_one(
            sqlx::query("DELETE FROM sessions WHERE id = $1 AND user_id = $2")
                .bind(id)
                .bind(user_id)
                .execute(&self.pool)
                .await?,
        )
    }

    /// Revokes all of the account's sessions, except `keep` when given (used
    /// after a password change to sign out everywhere else).
    pub async fn delete_sessions(&self, user_id: i64, keep: Option<i64>) -> StoreResult<u64> {
        let done = sqlx::query(
            "DELETE FROM sessions WHERE user_id = $1 AND ($2::BIGINT IS NULL OR id <> $2)",
        )
        .bind(user_id)
        .bind(keep)
        .execute(&self.pool)
        .await?;
        Ok(done.rows_affected())
    }

    /// Removes expired sessions (a periodic job).
    pub async fn delete_expired_sessions(&self) -> StoreResult<u64> {
        let done = sqlx::query("DELETE FROM sessions WHERE expires_at <= now()")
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
    async fn session_lifecycle(pool: sqlx::PgPool) {
        let store = Store::from_pool(pool);
        let u = user(&store, "a@example.com").await;
        let s = store
            .create_session(u.id, b"h1", SessionKind::Device, "Laptop", None, None)
            .await
            .unwrap();
        let auth = store.session_user(b"h1").await.unwrap().unwrap();
        let (found, owner) = (auth.session, auth.user);
        assert_eq!(found.id, s.id);
        assert_eq!(found.kind, SessionKind::Device);
        assert_eq!(owner.id, u.id);
        assert!(store.session_user(b"nope").await.unwrap().is_none());

        store.delete_session(u.id, s.id).await.unwrap();
        assert!(store.session_user(b"h1").await.unwrap().is_none());
    }

    #[sqlx::test(migrator = "crate::MIGRATOR")]
    async fn expired_and_disabled_do_not_resolve(pool: sqlx::PgPool) {
        let store = Store::from_pool(pool);
        let admin = user(&store, "a@example.com").await;
        let other = user(&store, "b@example.com").await;
        store
            .create_session(
                admin.id,
                b"old",
                SessionKind::Browser,
                "",
                None,
                Some(std::time::Duration::from_secs(3600)),
            )
            .await
            .unwrap();
        assert!(store.session_user(b"old").await.unwrap().is_some());
        sqlx::query("UPDATE sessions SET expires_at = now() - interval '1 second'")
            .execute(store.pool())
            .await
            .unwrap();
        assert!(store.session_user(b"old").await.unwrap().is_none());

        store
            .create_session(other.id, b"b", SessionKind::Browser, "", None, None)
            .await
            .unwrap();
        store.set_user_disabled(other.id, true).await.unwrap();
        assert!(store.session_user(b"b").await.unwrap().is_none());
    }

    #[sqlx::test(migrator = "crate::MIGRATOR")]
    async fn other_users_sessions_are_untouchable(pool: sqlx::PgPool) {
        let store = Store::from_pool(pool);
        let a = user(&store, "a@example.com").await;
        let b = user(&store, "b@example.com").await;
        let s = store
            .create_session(a.id, b"a1", SessionKind::Browser, "", None, None)
            .await
            .unwrap();
        assert!(store.delete_session(b.id, s.id).await.is_err());
        let keep = store
            .create_session(a.id, b"a2", SessionKind::Browser, "", None, None)
            .await
            .unwrap();
        assert_eq!(store.delete_sessions(a.id, Some(keep.id)).await.unwrap(), 1);
        assert_eq!(store.sessions(a.id).await.unwrap().len(), 1);
    }
}
