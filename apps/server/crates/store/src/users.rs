//! Accounts. The first account created becomes the admin.

use chrono::{DateTime, Utc};
use serde::Serialize;

use crate::{Store, StoreError, StoreResult, expect_one};

/// An account, without its password hash.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, sqlx::FromRow)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct User {
    pub id: i64,
    pub email: String,
    pub name: String,
    pub is_admin: bool,
    pub disabled: bool,
    pub created_at: DateTime<Utc>,
    pub last_login_at: Option<DateTime<Utc>>,
}

/// Input for [`Store::create_user`].
#[derive(Debug, Clone)]
pub struct NewUser {
    pub email: String,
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

const USER_COLUMNS: &str = "id, email, name, is_admin, disabled, created_at, last_login_at";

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
        let user: User = sqlx::query_as(sql!(
            "INSERT INTO users (email, name, password_hash, is_admin)
             VALUES ($1, $2, $3, $4) RETURNING {USER_COLUMNS}"
        ))
        .bind(new.email.trim())
        .bind(new.name.trim())
        .bind(&new.password_hash)
        .bind(existing == 0)
        .fetch_one(&mut *tx)
        .await
        .map_err(|e| match StoreError::from(e) {
            StoreError::Conflict(_) => StoreError::Conflict("email".to_owned()),
            other => other,
        })?;
        if let Some(code_hash) = &new.invite_code_hash {
            let redeemed = sqlx::query(
                "UPDATE invites SET used_by = $1, used_at = now()
                 WHERE code_hash = $2 AND used_at IS NULL
                   AND (expires_at IS NULL OR expires_at > now())",
            )
            .bind(user.id)
            .bind(code_hash)
            .execute(&mut *tx)
            .await?;
            if redeemed.rows_affected() == 0 {
                return Err(StoreError::Invalid("invite code is invalid or used".into()));
            }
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

    /// Looks an account up by email (case-insensitive) and returns it with its
    /// password hash, for sign-in.
    pub async fn user_by_email(&self, email: &str) -> StoreResult<Option<(User, String)>> {
        let row: Option<(i64, String)> =
            sqlx::query_as("SELECT id, password_hash FROM users WHERE lower(email) = lower($1)")
                .bind(email.trim())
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
        let mut tx = self.pool.begin().await?;
        if disabled {
            guard_last_admin(&mut tx, id).await?;
            sqlx::query("DELETE FROM sessions WHERE user_id = $1")
                .bind(id)
                .execute(&mut *tx)
                .await?;
        }
        let user = sqlx::query_as(sql!(
            "UPDATE users SET disabled = $2 WHERE id = $1 RETURNING {USER_COLUMNS}"
        ))
        .bind(id)
        .bind(disabled)
        .fetch_one(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(user)
    }

    /// Grants or removes admin. The last enabled admin cannot be demoted.
    pub async fn set_user_admin(&self, id: i64, is_admin: bool) -> StoreResult<User> {
        let mut tx = self.pool.begin().await?;
        if !is_admin {
            guard_last_admin(&mut tx, id).await?;
        }
        let user = sqlx::query_as(sql!(
            "UPDATE users SET is_admin = $2 WHERE id = $1 RETURNING {USER_COLUMNS}"
        ))
        .bind(id)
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
        let a = user(&store, "a@example.com").await;
        let b = user(&store, "b@example.com").await;
        assert!(a.is_admin);
        assert!(!b.is_admin);
    }

    #[sqlx::test(migrator = "crate::MIGRATOR")]
    async fn email_is_unique_case_insensitively(pool: sqlx::PgPool) {
        let store = Store::from_pool(pool);
        user(&store, "Me@Example.com").await;
        let err = store
            .create_user(NewUser {
                email: "me@example.COM".into(),
                name: String::new(),
                password_hash: "x".into(),
                invite_code_hash: None,
                first_only: false,
            })
            .await
            .unwrap_err();
        assert!(matches!(err, StoreError::Conflict(ref c) if c == "email"));
        let (found, _) = store
            .user_by_email("ME@example.com")
            .await
            .unwrap()
            .unwrap();
        assert_eq!(found.email, "Me@Example.com");
    }

    #[sqlx::test(migrator = "crate::MIGRATOR")]
    async fn last_admin_is_protected(pool: sqlx::PgPool) {
        let store = Store::from_pool(pool);
        let admin = user(&store, "a@example.com").await;
        let other = user(&store, "b@example.com").await;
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
    async fn invite_is_redeemed_once(pool: sqlx::PgPool) {
        let store = Store::from_pool(pool);
        let admin = user(&store, "a@example.com").await;
        store
            .create_invite(b"code-hash", admin.id, "", None)
            .await
            .unwrap();
        let new = |email: &str| NewUser {
            email: email.into(),
            name: String::new(),
            password_hash: "x".into(),
            invite_code_hash: Some(b"code-hash".to_vec()),
            first_only: false,
        };
        store.create_user(new("b@example.com")).await.unwrap();
        let err = store.create_user(new("c@example.com")).await.unwrap_err();
        assert!(matches!(err, StoreError::Invalid(_)));
        // The failed sign-up rolled back: no account was left behind.
        assert!(
            store
                .user_by_email("c@example.com")
                .await
                .unwrap()
                .is_none()
        );
    }
}
