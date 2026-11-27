//! A user's folder tree (unlimited nesting). Deleting a folder deletes its
//! subfolders; subscriptions inside move to the top level.

use chrono::{DateTime, Utc};
use serde::Serialize;

use crate::{Store, StoreError, StoreResult, expect_one};

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Folder {
    pub id: i64,
    pub parent_id: Option<i64>,
    pub name: String,
    pub sort_order: f64,
    pub created_at: DateTime<Utc>,
}

const FOLDER_COLUMNS: &str = "id, parent_id, name, sort_order, created_at";

impl Store {
    pub async fn create_folder(
        &self,
        user_id: i64,
        parent_id: Option<i64>,
        name: &str,
    ) -> StoreResult<Folder> {
        let name = folder_name(name)?;
        self.check_folder(user_id, parent_id).await?;
        Ok(sqlx::query_as(sql!(
            "INSERT INTO folders (user_id, parent_id, name, sort_order)
             VALUES ($1, $2, $3,
                     (SELECT COALESCE(max(sort_order), 0) + 1 FROM folders
                      WHERE user_id = $1 AND parent_id IS NOT DISTINCT FROM $2))
             RETURNING {FOLDER_COLUMNS}"
        ))
        .bind(user_id)
        .bind(parent_id)
        .bind(name)
        .fetch_one(&self.pool)
        .await?)
    }

    /// Returns the folder called `name` under `parent_id`, creating it if
    /// needed (OPML import uses this so re-imports don't duplicate folders).
    pub async fn ensure_folder(
        &self,
        user_id: i64,
        parent_id: Option<i64>,
        name: &str,
    ) -> StoreResult<Folder> {
        let existing: Option<Folder> = sqlx::query_as(sql!(
            "SELECT {FOLDER_COLUMNS} FROM folders
             WHERE user_id = $1 AND parent_id IS NOT DISTINCT FROM $2 AND name = $3
             ORDER BY id LIMIT 1"
        ))
        .bind(user_id)
        .bind(parent_id)
        .bind(name.trim())
        .fetch_optional(&self.pool)
        .await?;
        match existing {
            Some(folder) => Ok(folder),
            None => self.create_folder(user_id, parent_id, name).await,
        }
    }

    /// The user's folders, parents before children is not guaranteed; clients
    /// build the tree from `parent_id`.
    pub async fn folders(&self, user_id: i64) -> StoreResult<Vec<Folder>> {
        Ok(sqlx::query_as(sql!(
            "SELECT {FOLDER_COLUMNS} FROM folders WHERE user_id = $1 ORDER BY sort_order, id"
        ))
        .bind(user_id)
        .fetch_all(&self.pool)
        .await?)
    }

    /// Renames, moves or reorders a folder. A folder can't move into itself or
    /// one of its descendants.
    pub async fn update_folder(
        &self,
        user_id: i64,
        id: i64,
        name: Option<&str>,
        parent_id: Option<Option<i64>>,
        sort_order: Option<f64>,
    ) -> StoreResult<Folder> {
        let name = name.map(folder_name).transpose()?;
        if let Some(parent) = parent_id {
            self.check_folder(user_id, parent).await?;
            if let Some(parent) = parent {
                let cycle: bool = sqlx::query_scalar(
                    "WITH RECURSIVE sub(id) AS (
                         SELECT $1::BIGINT
                         UNION SELECT f.id FROM folders f JOIN sub ON f.parent_id = sub.id)
                     SELECT EXISTS (SELECT 1 FROM sub WHERE id = $2)",
                )
                .bind(id)
                .bind(parent)
                .fetch_one(&self.pool)
                .await?;
                if cycle {
                    return Err(StoreError::Invalid(
                        "a folder can't move into itself or its subfolders".into(),
                    ));
                }
            }
        }
        Ok(sqlx::query_as(sql!(
            "UPDATE folders SET
                name = COALESCE($3, name),
                parent_id = CASE WHEN $4 THEN $5 ELSE parent_id END,
                sort_order = COALESCE($6, sort_order)
             WHERE user_id = $1 AND id = $2
             RETURNING {FOLDER_COLUMNS}"
        ))
        .bind(user_id)
        .bind(id)
        .bind(name)
        .bind(parent_id.is_some())
        .bind(parent_id.flatten())
        .bind(sort_order)
        .fetch_one(&self.pool)
        .await?)
    }

    pub async fn delete_folder(&self, user_id: i64, id: i64) -> StoreResult<()> {
        expect_one(
            sqlx::query("DELETE FROM folders WHERE user_id = $1 AND id = $2")
                .bind(user_id)
                .bind(id)
                .execute(&self.pool)
                .await?,
        )
    }
}

fn folder_name(name: &str) -> StoreResult<&str> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > 200 {
        return Err(StoreError::Invalid(
            "folder name must be 1 to 200 characters".into(),
        ));
    }
    Ok(name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{NewSubscription, test_support::user};

    #[sqlx::test(migrator = "crate::MIGRATOR")]
    async fn tree_moves_and_cycles(pool: sqlx::PgPool) {
        let store = Store::from_pool(pool);
        let u = user(&store, "a@example.com").await;
        let top = store.create_folder(u.id, None, "Top").await.unwrap();
        let mid = store
            .create_folder(u.id, Some(top.id), "Mid")
            .await
            .unwrap();
        let leaf = store
            .create_folder(u.id, Some(mid.id), "Leaf")
            .await
            .unwrap();

        for bad in [top.id, mid.id, leaf.id] {
            assert!(matches!(
                store
                    .update_folder(u.id, top.id, None, Some(Some(bad)), None)
                    .await,
                Err(StoreError::Invalid(_))
            ));
        }
        let moved = store
            .update_folder(u.id, leaf.id, Some("Leaf 2"), Some(None), None)
            .await
            .unwrap();
        assert_eq!(moved.parent_id, None);
        assert_eq!(moved.name, "Leaf 2");

        assert_eq!(
            store
                .ensure_folder(u.id, Some(top.id), "Mid")
                .await
                .unwrap()
                .id,
            mid.id
        );
        assert!(store.create_folder(u.id, None, "  ").await.is_err());
    }

    #[sqlx::test(migrator = "crate::MIGRATOR")]
    async fn delete_cascades_and_frees_subscriptions(pool: sqlx::PgPool) {
        let store = Store::from_pool(pool);
        let u = user(&store, "a@example.com").await;
        let other = user(&store, "b@example.com").await;
        let top = store.create_folder(u.id, None, "Top").await.unwrap();
        let child = store
            .create_folder(u.id, Some(top.id), "Child")
            .await
            .unwrap();
        let feed = store.upsert_feed("https://example.com/feed").await.unwrap();
        let sub = store
            .subscribe(
                u.id,
                feed.id,
                &NewSubscription {
                    folder_id: Some(child.id),
                    ..Default::default()
                },
            )
            .await
            .unwrap();

        assert!(store.delete_folder(other.id, top.id).await.is_err());
        store.delete_folder(u.id, top.id).await.unwrap();
        assert!(store.folders(u.id).await.unwrap().is_empty());
        assert_eq!(
            store.subscription(u.id, sub.id).await.unwrap().folder_id,
            None
        );
    }
}
