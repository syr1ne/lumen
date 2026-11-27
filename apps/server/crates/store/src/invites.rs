//! Invite codes for invite-only registration. Redeeming happens inside
//! [`Store::create_user`](crate::Store::create_user).

use chrono::{DateTime, Utc};
use serde::Serialize;

use crate::{Store, StoreResult, expect_one};

/// An invite, without its code (only the hash is stored; the code is shown
/// once, when it is created).
#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Invite {
    pub id: i64,
    pub note: String,
    pub created_by: Option<i64>,
    pub created_at: DateTime<Utc>,
    pub expires_at: Option<DateTime<Utc>>,
    pub used_by: Option<i64>,
    pub used_at: Option<DateTime<Utc>>,
}

const INVITE_COLUMNS: &str = "id, note, created_by, created_at, expires_at, used_by, used_at";

impl Store {
    pub async fn create_invite(
        &self,
        code_hash: &[u8],
        created_by: i64,
        note: &str,
        expires_at: Option<DateTime<Utc>>,
    ) -> StoreResult<Invite> {
        Ok(sqlx::query_as(sql!(
            "INSERT INTO invites (code_hash, created_by, note, expires_at)
             VALUES ($1, $2, $3, $4) RETURNING {INVITE_COLUMNS}"
        ))
        .bind(code_hash)
        .bind(created_by)
        .bind(note)
        .bind(expires_at)
        .fetch_one(&self.pool)
        .await?)
    }

    /// All invites, newest first.
    pub async fn invites(&self) -> StoreResult<Vec<Invite>> {
        Ok(sqlx::query_as(sql!(
            "SELECT {INVITE_COLUMNS} FROM invites ORDER BY id DESC"
        ))
        .fetch_all(&self.pool)
        .await?)
    }

    pub async fn delete_invite(&self, id: i64) -> StoreResult<()> {
        expect_one(
            sqlx::query("DELETE FROM invites WHERE id = $1")
                .bind(id)
                .execute(&self.pool)
                .await?,
        )
    }
}
