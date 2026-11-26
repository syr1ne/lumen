//! Users, sessions and API tokens, the first account claiming an existing
//! library, and ownership checks (ADR 0009). Passwords arrive hashed and
//! tokens as their SHA-256; this layer never sees secrets.

pub use lumen_types::{SessionInfo, TokenKind, User};

use crate::{Db, DbError, DbResult, now_ms};

/// Tables with a `user_id` column, by the name callers use.
pub const OWNED_TABLES: &[&str] = &[
    "folders",
    "feeds",
    "entries",
    "inboxes",
    "lists",
    "smart_folders",
    "actions",
    "notifications",
    "notification_channels",
    "integrations",
    "custom_integrations",
    "ai_providers",
    "chat_sessions",
    "chat_files",
    "mcp_servers",
    "ai_tasks",
    "ai_usage",
    "highlights",
];

#[derive(sqlx::FromRow)]
struct UserRow {
    id: i64,
    email: String,
    name: String,
    admin: bool,
    disabled: bool,
    created_at: i64,
    last_login_at: Option<i64>,
}

impl From<UserRow> for User {
    fn from(r: UserRow) -> Self {
        User {
            id: r.id,
            email: r.email,
            name: r.name,
            admin: r.admin,
            disabled: r.disabled,
            created_at: r.created_at,
            last_login_at: r.last_login_at,
        }
    }
}

const USER_COLS: &str = "id, email, name, admin, disabled, created_at, last_login_at";

/// Who a session or token belongs to.
#[derive(Debug, Clone)]
pub struct SessionUser {
    pub session_id: i64,
    pub user: User,
}

impl Db {
    pub async fn user_count(&self) -> DbResult<i64> {
        Ok(sqlx::query_scalar("SELECT COUNT(*) FROM users")
            .fetch_one(&self.pool)
            .await?)
    }

    pub async fn users(&self) -> DbResult<Vec<User>> {
        let rows: Vec<UserRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "SELECT {USER_COLS} FROM users ORDER BY id"
        )))
        .fetch_all(&self.pool)
        .await?;
        Ok(rows.into_iter().map(Into::into).collect())
    }

    pub async fn user(&self, id: i64) -> DbResult<User> {
        let row: Option<UserRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "SELECT {USER_COLS} FROM users WHERE id = ?"
        )))
        .bind(id)
        .fetch_optional(&self.pool)
        .await?;
        row.map(Into::into).ok_or(DbError::NotFound)
    }

    /// The user and password hash for an email.
    pub async fn user_by_email(&self, email: &str) -> DbResult<Option<(User, String)>> {
        let row: Option<(i64, String)> =
            sqlx::query_as("SELECT id, password_hash FROM users WHERE email = ? COLLATE NOCASE")
                .bind(email.trim())
                .fetch_optional(&self.pool)
                .await?;
        match row {
            Some((id, hash)) => Ok(Some((self.user(id).await?, hash))),
            None => Ok(None),
        }
    }

    pub async fn password_hash(&self, id: i64) -> DbResult<String> {
        sqlx::query_scalar("SELECT password_hash FROM users WHERE id = ?")
            .bind(id)
            .fetch_optional(&self.pool)
            .await?
            .ok_or(DbError::NotFound)
    }

    /// Create the first account (an admin) only if there is none yet, in one
    /// statement, so two simultaneous setups can't both succeed.
    pub async fn create_first_user(
        &self,
        email: &str,
        name: &str,
        password_hash: &str,
    ) -> DbResult<Option<User>> {
        let id: Option<i64> = sqlx::query_scalar(
            "INSERT INTO users (email, name, password_hash, admin, created_at)
             SELECT ?, ?, ?, 1, ? WHERE NOT EXISTS (SELECT 1 FROM users)
             RETURNING id",
        )
        .bind(email.trim())
        .bind(name.trim())
        .bind(password_hash)
        .bind(now_ms())
        .fetch_optional(&self.pool)
        .await?;
        match id {
            Some(id) => Ok(Some(self.user(id).await?)),
            None => Ok(None),
        }
    }

    pub async fn create_user(
        &self,
        email: &str,
        name: &str,
        password_hash: &str,
        admin: bool,
    ) -> DbResult<User> {
        let id: i64 = sqlx::query_scalar(
            "INSERT INTO users (email, name, password_hash, admin, created_at) VALUES (?, ?, ?, ?, ?)
             RETURNING id",
        )
        .bind(email.trim())
        .bind(name.trim())
        .bind(password_hash)
        .bind(admin)
        .bind(now_ms())
        .fetch_one(&self.pool)
        .await
        .map_err(|e| match e {
            sqlx::Error::Database(d) if d.message().contains("UNIQUE") => {
                DbError::Conflict("an account with that email already exists".into())
            }
            e => e.into(),
        })?;
        self.user(id).await
    }

    pub async fn update_user(
        &self,
        id: i64,
        name: Option<&str>,
        email: Option<&str>,
        admin: Option<bool>,
        disabled: Option<bool>,
    ) -> DbResult<User> {
        let cur = self.user(id).await?;
        sqlx::query("UPDATE users SET name = ?, email = ?, admin = ?, disabled = ? WHERE id = ?")
            .bind(name.map(str::trim).unwrap_or(&cur.name))
            .bind(email.map(str::trim).unwrap_or(&cur.email))
            .bind(admin.unwrap_or(cur.admin))
            .bind(disabled.unwrap_or(cur.disabled))
            .bind(id)
            .execute(&self.pool)
            .await
            .map_err(|e| match e {
                sqlx::Error::Database(d) if d.message().contains("UNIQUE") => {
                    DbError::Conflict("an account with that email already exists".into())
                }
                e => e.into(),
            })?;
        self.user(id).await
    }

    pub async fn set_password_hash(&self, id: i64, hash: &str) -> DbResult<()> {
        sqlx::query("UPDATE users SET password_hash = ? WHERE id = ?")
            .bind(hash)
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    pub async fn delete_user(&self, id: i64) -> DbResult<()> {
        let n = sqlx::query("DELETE FROM users WHERE id = ?")
            .bind(id)
            .execute(&self.pool)
            .await?
            .rows_affected();
        if n == 0 {
            return Err(DbError::NotFound);
        }
        sqlx::query("DELETE FROM settings WHERE user_id = ?")
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    pub async fn admin_count(&self) -> DbResult<i64> {
        Ok(
            sqlx::query_scalar("SELECT COUNT(*) FROM users WHERE admin = 1 AND disabled = 0")
                .fetch_one(&self.pool)
                .await?,
        )
    }

    /// Give everything without an owner (from installs that had no
    /// accounts) to `uid`.
    pub async fn claim_unowned(&self, uid: i64) -> DbResult<()> {
        let mut tx = self.pool.begin().await?;
        for t in OWNED_TABLES {
            sqlx::query(sqlx::AssertSqlSafe(format!(
                "UPDATE {t} SET user_id = ? WHERE user_id IS NULL"
            )))
            .bind(uid)
            .execute(&mut *tx)
            .await?;
        }
        sqlx::query("UPDATE OR REPLACE settings SET user_id = ? WHERE user_id = -1")
            .bind(uid)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(())
    }

    /// `Ok` if row `id` of `table` belongs to `uid`; `NotFound` otherwise
    /// (whether it's missing or someone else's).
    pub async fn owns(&self, table: &str, id: i64, uid: i64) -> DbResult<()> {
        if !OWNED_TABLES.contains(&table) {
            return Err(DbError::Invalid(format!("{table} has no owner")));
        }
        let ok: Option<i64> = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
            "SELECT 1 FROM {table} WHERE id = ? AND user_id = ?"
        )))
        .bind(id)
        .bind(uid)
        .fetch_optional(&self.pool)
        .await?;
        ok.map(|_| ()).ok_or(DbError::NotFound)
    }

    /// The ids among `ids` that belong to `uid`, in the order given (without
    /// duplicates).
    pub async fn owned_ids(&self, table: &str, ids: &[i64], uid: i64) -> DbResult<Vec<i64>> {
        if !OWNED_TABLES.contains(&table) {
            return Err(DbError::Invalid(format!("{table} has no owner")));
        }
        let mut owned = std::collections::HashSet::new();
        for chunk in ids.chunks(500) {
            let marks = vec!["?"; chunk.len()].join(",");
            let sql = format!("SELECT id FROM {table} WHERE user_id = ? AND id IN ({marks})");
            let mut q = sqlx::query_scalar::<_, i64>(sqlx::AssertSqlSafe(sql)).bind(uid);
            for id in chunk {
                q = q.bind(id);
            }
            owned.extend(q.fetch_all(&self.pool).await?);
        }
        let mut seen = std::collections::HashSet::new();
        Ok(ids
            .iter()
            .copied()
            .filter(|id| owned.contains(id) && seen.insert(*id))
            .collect())
    }

    /// The owner of a row (for background work acting on someone's behalf).
    pub async fn owner_of(&self, table: &str, id: i64) -> DbResult<Option<i64>> {
        if !OWNED_TABLES.contains(&table) {
            return Err(DbError::Invalid(format!("{table} has no owner")));
        }
        Ok(sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
            "SELECT user_id FROM {table} WHERE id = ?"
        )))
        .bind(id)
        .fetch_optional(&self.pool)
        .await?
        .flatten())
    }

    // ── Sessions ───────────────────────────────────────────────────────────

    pub async fn create_session(
        &self,
        uid: i64,
        token_hash: &str,
        kind: TokenKind,
        name: &str,
        user_agent: Option<&str>,
        expires_at: Option<i64>,
    ) -> DbResult<i64> {
        let now = now_ms();
        let id = sqlx::query_scalar(
            "INSERT INTO sessions (user_id, token_hash, kind, name, user_agent, created_at, last_used_at, expires_at)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?) RETURNING id",
        )
        .bind(uid)
        .bind(token_hash)
        .bind(match kind {
            TokenKind::Browser => "browser",
            TokenKind::Token => "token",
        })
        .bind(name.trim())
        .bind(user_agent.map(|u| u.chars().take(300).collect::<String>()))
        .bind(now)
        .bind(now)
        .bind(expires_at)
        .fetch_one(&self.pool)
        .await?;
        sqlx::query("UPDATE users SET last_login_at = ? WHERE id = ?")
            .bind(now)
            .bind(uid)
            .execute(&self.pool)
            .await?;
        Ok(id)
    }

    /// The live session for a token hash; touches it and extends browser
    /// sessions to `extend_to` when given.
    pub async fn session_user(
        &self,
        token_hash: &str,
        extend_to: Option<i64>,
    ) -> DbResult<Option<SessionUser>> {
        let now = now_ms();
        let row: Option<(i64, i64, String, i64)> = sqlx::query_as(
            "SELECT s.id, s.user_id, s.kind, s.last_used_at FROM sessions s JOIN users u ON u.id = s.user_id
             WHERE s.token_hash = ? AND (s.expires_at IS NULL OR s.expires_at > ?) AND u.disabled = 0",
        )
        .bind(token_hash)
        .bind(now)
        .fetch_optional(&self.pool)
        .await?;
        let Some((sid, uid, kind, last_used)) = row else {
            return Ok(None);
        };
        // Write at most once a minute per session.
        if now - last_used > 60_000 {
            let expires = if kind == "browser" { extend_to } else { None };
            sqlx::query(
                "UPDATE sessions SET last_used_at = ?, expires_at = COALESCE(?, expires_at) WHERE id = ?",
            )
            .bind(now)
            .bind(expires)
            .bind(sid)
            .execute(&self.pool)
            .await?;
        }
        Ok(Some(SessionUser {
            session_id: sid,
            user: self.user(uid).await?,
        }))
    }

    pub async fn sessions(&self, uid: i64, current: i64) -> DbResult<Vec<SessionInfo>> {
        #[allow(clippy::type_complexity)]
        let rows: Vec<(i64, String, String, Option<String>, i64, i64, Option<i64>)> = sqlx::query_as(
            "SELECT id, kind, name, user_agent, created_at, last_used_at, expires_at FROM sessions
             WHERE user_id = ? AND (expires_at IS NULL OR expires_at > ?) ORDER BY last_used_at DESC",
        )
        .bind(uid)
        .bind(now_ms())
        .fetch_all(&self.pool)
        .await?;
        Ok(rows
            .into_iter()
            .map(
                |(id, kind, name, user_agent, created_at, last_used_at, expires_at)| SessionInfo {
                    id,
                    kind: if kind == "token" {
                        TokenKind::Token
                    } else {
                        TokenKind::Browser
                    },
                    name,
                    user_agent,
                    created_at,
                    last_used_at,
                    expires_at,
                    current: id == current,
                },
            )
            .collect())
    }

    /// End one of `uid`'s sessions.
    pub async fn delete_session(&self, uid: i64, id: i64) -> DbResult<()> {
        let n = sqlx::query("DELETE FROM sessions WHERE id = ? AND user_id = ?")
            .bind(id)
            .bind(uid)
            .execute(&self.pool)
            .await?
            .rows_affected();
        if n == 0 {
            return Err(DbError::NotFound);
        }
        Ok(())
    }

    /// End all of a user's sessions except `keep`.
    pub async fn delete_sessions(&self, uid: i64, keep: Option<i64>) -> DbResult<()> {
        sqlx::query("DELETE FROM sessions WHERE user_id = ? AND id != COALESCE(?, -1)")
            .bind(uid)
            .bind(keep)
            .execute(&self.pool)
            .await?;
        Ok(())
    }
}
