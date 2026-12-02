//! Accounts. The first account created becomes the admin.

use chrono::{DateTime, Utc};
use serde::Serialize;

use crate::{Store, StoreError, StoreResult, expect_one};

/// An account, without its password hash.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, sqlx::FromRow)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct User {
    pub id: i64,
    pub username: String,
    pub name: String,
    pub is_admin: bool,
    pub disabled: bool,
    pub created_at: DateTime<Utc>,
    pub last_login_at: Option<DateTime<Utc>>,
}

/// Input for [`Store::create_user`].
#[derive(Debug, Clone)]
pub struct NewUser {
    pub username: String,
    pub name: String,
    /// An argon2id PHC string; hashing happens in the API layer.
    pub password_hash: String,
    /// SHA-256 of an invite code. When set, the invite is redeemed in the same
    /// transaction, and creation fails if it is unknown, used or expired.
    pub invite_code_hash: Option<Vec<u8>>,
    /// Create it only as the server's first account (which needs no invite):
    /// decided under the table lock, so two sign-ups racing on a new server
    /// can't both skip registration rules. Fails with
    /// `Conflict("first_account")` otherwise.
    pub first_only: bool,
}

/// An account as the admin's user list shows it.
#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct AdminUser {
    #[sqlx(flatten)]
    #[serde(flatten)]
    pub user: User,
    /// Feeds the account follows.
    pub subscriptions: i64,
    /// Signed-in browsers, apps and API tokens.
    pub sessions: i64,
    /// When any of its sessions or tokens was last used.
    pub last_active_at: Option<DateTime<Utc>>,
}

/// Every account, counted (the user list's header).
#[derive(Debug, Clone, Copy, Default, Serialize, sqlx::FromRow)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct UserCounts {
    pub total: i64,
    pub admins: i64,
    pub disabled: i64,
}

const USER_COLUMNS: &str = "id, username, name, is_admin, disabled, created_at, last_login_at";

impl Store {
    /// Creates an account. The first account on the server is made admin; a
    /// table lock makes that decision safe against concurrent sign-ups.
    pub async fn create_user(&self, new: NewUser) -> StoreResult<User> {
        let mut tx = self.pool.begin().await?;
        sqlx::query("LOCK TABLE users IN SHARE ROW EXCLUSIVE MODE")
            .execute(&mut *tx)
            .await?;
        let existing: i64 = sqlx::query_scalar("SELECT count(*) FROM users")
            .fetch_one(&mut *tx)
            .await?;
        if new.first_only && existing > 0 {
            return Err(StoreError::Conflict("first_account".to_owned()));
        }
        // The invite first: an unknown, used or expired code fails the same
        // way whether or not the username is taken, so sign-up can't tell
        // someone without an invite which usernames exist. The row lock
        // keeps the invite for this sign-up until it commits.
        let invite: Option<i64> = match &new.invite_code_hash {
            Some(code_hash) => {
                let id = sqlx::query_scalar(
                    "SELECT id FROM invites
                     WHERE code_hash = $1 AND used_at IS NULL
                       AND (expires_at IS NULL OR expires_at > now())
                     FOR UPDATE",
                )
                .bind(code_hash)
                .fetch_optional(&mut *tx)
                .await?;
                if id.is_none() {
                    return Err(StoreError::Invalid("invite code is invalid or used".into()));
                }
                id
            }
            None => None,
        };
        let user: User = sqlx::query_as(sql!(
            "INSERT INTO users (username, name, password_hash, is_admin)
             VALUES ($1, $2, $3, $4) RETURNING {USER_COLUMNS}"
        ))
        .bind(new.username.trim())
        .bind(new.name.trim())
        .bind(&new.password_hash)
        .bind(existing == 0)
        .fetch_one(&mut *tx)
        .await
        .map_err(|e| match StoreError::from(e) {
            StoreError::Conflict(_) => StoreError::Conflict("username".to_owned()),
            other => other,
        })?;
        if let Some(id) = invite {
            sqlx::query("UPDATE invites SET used_by = $1, used_at = now() WHERE id = $2")
                .bind(user.id)
                .bind(id)
                .execute(&mut *tx)
                .await?;
        }
        tx.commit().await?;
        Ok(user)
    }

    pub async fn user_count(&self) -> StoreResult<i64> {
        Ok(sqlx::query_scalar("SELECT count(*) FROM users")
            .fetch_one(&self.pool)
            .await?)
    }

    pub async fn user(&self, id: i64) -> StoreResult<User> {
        Ok(
            sqlx::query_as(sql!("SELECT {USER_COLUMNS} FROM users WHERE id = $1"))
                .bind(id)
                .fetch_one(&self.pool)
                .await?,
        )
    }

    /// Looks an account up by username (case-insensitive) and returns it with its
    /// password hash, for sign-in.
    pub async fn user_by_username(&self, username: &str) -> StoreResult<Option<(User, String)>> {
        let row: Option<(i64, String)> =
            sqlx::query_as("SELECT id, password_hash FROM users WHERE lower(username) = lower($1)")
                .bind(username.trim())
                .fetch_optional(&self.pool)
                .await?;
        match row {
            Some((id, hash)) => Ok(Some((self.user(id).await?, hash))),
            None => Ok(None),
        }
    }

    pub async fn password_hash(&self, id: i64) -> StoreResult<String> {
        Ok(
            sqlx::query_scalar("SELECT password_hash FROM users WHERE id = $1")
                .bind(id)
                .fetch_one(&self.pool)
                .await?,
        )
    }

    /// All accounts, oldest first (admin view).
    pub async fn users(&self) -> StoreResult<Vec<User>> {
        Ok(
            sqlx::query_as(sql!("SELECT {USER_COLUMNS} FROM users ORDER BY id"))
                .fetch_all(&self.pool)
                .await?,
        )
    }

    /// Accounts for the admin's list, oldest first, with what they hold.
    /// `search` matches the username or name, case-insensitively.
    pub async fn admin_users(&self, search: Option<&str>) -> StoreResult<Vec<AdminUser>> {
        let search = search.map(str::trim).filter(|q| !q.is_empty());
        Ok(sqlx::query_as(
            "SELECT u.id, u.username, u.name, u.is_admin, u.disabled, u.created_at, u.last_login_at,
                    (SELECT count(*) FROM subscriptions s WHERE s.user_id = u.id) AS subscriptions,
                    (SELECT count(*) FROM sessions s WHERE s.user_id = u.id
                       AND (s.expires_at IS NULL OR s.expires_at > now())) AS sessions,
                    (SELECT max(s.last_used_at) FROM sessions s WHERE s.user_id = u.id)
                        AS last_active_at
             FROM users u
             WHERE $1::TEXT IS NULL
                OR strpos(lower(u.username), lower($1)) > 0
                OR strpos(lower(u.name), lower($1)) > 0
             ORDER BY u.id
             LIMIT 1000",
        )
        .bind(search)
        .fetch_all(&self.pool)
        .await?)
    }

    pub async fn user_counts(&self) -> StoreResult<UserCounts> {
        Ok(sqlx::query_as(
            "SELECT count(*) AS total,
                    count(*) FILTER (WHERE is_admin AND NOT disabled) AS admins,
                    count(*) FILTER (WHERE disabled) AS disabled
             FROM users",
        )
        .fetch_one(&self.pool)
        .await?)
    }

    /// Changes the sign-in username. Fails with `Conflict("username")` when another
    /// account has it (compared case-insensitively).
    pub async fn set_username(&self, id: i64, username: &str) -> StoreResult<User> {
        sqlx::query_as(sql!(
            "UPDATE users SET username = $2 WHERE id = $1 RETURNING {USER_COLUMNS}"
        ))
        .bind(id)
        .bind(username.trim())
        .fetch_one(&self.pool)
        .await
        .map_err(|e| match StoreError::from(e) {
            StoreError::Conflict(_) => StoreError::Conflict("username".to_owned()),
            other => other,
        })
    }

    pub async fn set_password_hash(&self, id: i64, hash: &str) -> StoreResult<()> {
        expect_one(
            sqlx::query("UPDATE users SET password_hash = $2 WHERE id = $1")
                .bind(id)
                .bind(hash)
                .execute(&self.pool)
                .await?,
        )
    }

    pub async fn set_user_name(&self, id: i64, name: &str) -> StoreResult<User> {
        Ok(sqlx::query_as(sql!(
            "UPDATE users SET name = $2 WHERE id = $1 RETURNING {USER_COLUMNS}"
        ))
        .bind(id)
        .bind(name.trim())
        .fetch_one(&self.pool)
        .await?)
    }

    /// Disables or enables an account. Disabling also ends its sessions. The
    /// last enabled admin cannot be disabled.
    pub async fn set_user_disabled(&self, id: i64, disabled: bool) -> StoreResult<User> {
        self.update_user_flags(id, Some(disabled), None).await
    }

    /// Grants or removes admin. The last enabled admin cannot be demoted.
    pub async fn set_user_admin(&self, id: i64, is_admin: bool) -> StoreResult<User> {
        self.update_user_flags(id, None, Some(is_admin)).await
    }

    /// Changes an account's disabled and admin flags together, in one
    /// transaction: all of it or nothing (`None` keeps a flag). Disabling
    /// ends the account's sessions. Fails with [`StoreError::Invalid`],
    /// changing nothing, when the change would leave no enabled admin.
    pub async fn update_user_flags(
        &self,
        id: i64,
        disabled: Option<bool>,
        is_admin: Option<bool>,
    ) -> StoreResult<User> {
        let mut tx = self.pool.begin().await?;
        if disabled == Some(true) || is_admin == Some(false) {
            guard_last_admin(&mut tx, id).await?;
        }
        if disabled == Some(true) {
            sqlx::query("DELETE FROM sessions WHERE user_id = $1")
                .bind(id)
                .execute(&mut *tx)
                .await?;
        }
        let user = sqlx::query_as(sql!(
            "UPDATE users SET disabled = COALESCE($2, disabled), is_admin = COALESCE($3, is_admin)
             WHERE id = $1 RETURNING {USER_COLUMNS}"
        ))
        .bind(id)
        .bind(disabled)
        .bind(is_admin)
        .fetch_one(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(user)
    }

    /// Deletes an account and everything it owns. The last enabled admin
    /// cannot be deleted.
    pub async fn delete_user(&self, id: i64) -> StoreResult<()> {
        let mut tx = self.pool.begin().await?;
        guard_last_admin(&mut tx, id).await?;
        expect_one(
            sqlx::query("DELETE FROM users WHERE id = $1")
                .bind(id)
                .execute(&mut *tx)
                .await?,
        )?;
        tx.commit().await?;
        Ok(())
    }

    pub async fn touch_login(&self, id: i64) -> StoreResult<()> {
        sqlx::query("UPDATE users SET last_login_at = now() WHERE id = $1")
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }
}

/// Fails when `id` is the only enabled admin. Locks the admin rows so two
/// concurrent demotions can't both pass.
async fn guard_last_admin(tx: &mut sqlx::PgConnection, id: i64) -> StoreResult<()> {
    let admins: Vec<i64> = sqlx::query_scalar(
        "SELECT id FROM users WHERE is_admin AND NOT disabled ORDER BY id FOR UPDATE",
    )
    .fetch_all(&mut *tx)
    .await?;
    if admins == [id] {
        return Err(StoreError::Invalid(
            "the last admin can't be removed, disabled or demoted".into(),
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::user;

    #[sqlx::test(migrator = "crate::MIGRATOR")]
    async fn first_user_is_admin_then_not(pool: sqlx::PgPool) {
        let store = Store::from_pool(pool);
        let a = user(&store, "alpha").await;
        let b = user(&store, "bravo").await;
        assert!(a.is_admin);
        assert!(!b.is_admin);
    }

    #[sqlx::test(migrator = "crate::MIGRATOR")]
    async fn username_is_unique_case_insensitively(pool: sqlx::PgPool) {
        let store = Store::from_pool(pool);
        user(&store, "Myself").await;
        let err = store
            .create_user(NewUser {
                username: "myself".into(),
                name: String::new(),
                password_hash: "x".into(),
                invite_code_hash: None,
                first_only: false,
            })
            .await
            .unwrap_err();
        assert!(matches!(err, StoreError::Conflict(ref c) if c == "username"));
        let (found, _) = store.user_by_username("MYSELF").await.unwrap().unwrap();
        assert_eq!(found.username, "Myself");
        // The database refuses names outside the rule, whatever calls it.
        for bad in ["me@example.com", "ab", "has space"] {
            store
                .create_user(NewUser {
                    username: bad.into(),
                    name: String::new(),
                    password_hash: "x".into(),
                    invite_code_hash: None,
                    first_only: false,
                })
                .await
                .unwrap_err();
        }
    }

    #[sqlx::test(migrator = "crate::MIGRATOR")]
    async fn last_admin_is_protected(pool: sqlx::PgPool) {
        let store = Store::from_pool(pool);
        let admin = user(&store, "alpha").await;
        let other = user(&store, "bravo").await;
        assert!(matches!(
            store.delete_user(admin.id).await,
            Err(StoreError::Invalid(_))
        ));
        assert!(matches!(
            store.set_user_disabled(admin.id, true).await,
            Err(StoreError::Invalid(_))
        ));
        store.set_user_admin(other.id, true).await.unwrap();
        store.set_user_admin(admin.id, false).await.unwrap();
        store.delete_user(other.id).await.unwrap_err();
        store.delete_user(admin.id).await.unwrap();
    }

    #[sqlx::test(migrator = "crate::MIGRATOR")]
    async fn username_change_and_admin_list(pool: sqlx::PgPool) {
        let store = Store::from_pool(pool);
        let a = user(&store, "alpha").await;
        let b = user(&store, "bravo").await;
        let err = store.set_username(b.id, "ALPHA").await.unwrap_err();
        assert!(matches!(err, StoreError::Conflict(ref c) if c == "username"));
        let b = store.set_username(b.id, " bee ").await.unwrap();
        assert_eq!(b.username, "bee");
        assert!(store.user_by_username("bravo").await.unwrap().is_none());

        store
            .create_session(b.id, b"t", crate::SessionKind::Token, "cli", None, None)
            .await
            .unwrap();
        let all = store.admin_users(None).await.unwrap();
        assert_eq!(all.len(), 2);
        assert_eq!(all[1].sessions, 1);
        assert!(all[1].last_active_at.is_some());
        assert!(all[0].last_active_at.is_none());
        let found = store.admin_users(Some(" BEE ")).await.unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].user.id, b.id);
        // LIKE wildcards are plain text.
        assert!(store.admin_users(Some("%")).await.unwrap().is_empty());
        let counts = store.user_counts().await.unwrap();
        assert_eq!((counts.total, counts.admins, counts.disabled), (2, 1, 0));
        store.set_user_disabled(b.id, true).await.unwrap();
        assert_eq!(store.user_counts().await.unwrap().disabled, 1);
        let _ = a;
    }

    #[sqlx::test(migrator = "crate::MIGRATOR")]
    async fn invite_is_redeemed_once(pool: sqlx::PgPool) {
        let store = Store::from_pool(pool);
        let admin = user(&store, "alpha").await;
        store
            .create_invite(b"code-hash", admin.id, "", None)
            .await
            .unwrap();
        let new = |username: &str| NewUser {
            username: username.into(),
            name: String::new(),
            password_hash: "x".into(),
            invite_code_hash: Some(b"code-hash".to_vec()),
            first_only: false,
        };
        store.create_user(new("bravo")).await.unwrap();
        let err = store.create_user(new("charlie")).await.unwrap_err();
        assert!(matches!(err, StoreError::Invalid(_)));
        // The failed sign-up rolled back: no account was left behind.
        assert!(store.user_by_username("charlie").await.unwrap().is_none());
    }
}
