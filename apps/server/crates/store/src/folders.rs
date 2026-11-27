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
    /// A short emoji or symbol shown instead of the folder icon.
    pub icon: Option<String>,
    /// One of [`FOLDER_COLORS`].
    pub color: Option<String>,
    /// The view new subscriptions here get; `None` follows the parent.
    pub default_view: Option<i16>,
    /// Seconds between checks for the feeds inside; `None` follows the parent.
    pub refresh_interval_secs: Option<i32>,
    /// Fetch full text for new entries of the feeds inside; `None` follows
    /// the parent.
    pub full_text: Option<bool>,
    /// Leave the feeds inside out of the All timelines; `None` follows the
    /// parent.
    pub hide_from_all: Option<bool>,
    /// The order of the entries inside: one of [`ENTRY_ORDERS`]; `None`
    /// follows the parent, then the account.
    pub entry_order: Option<String>,
    /// The Pictures layout inside: one of [`PICTURES_LAYOUTS`]; `None`
    /// follows the parent, then the account.
    pub pictures_layout: Option<String>,
}

/// A folder's entry orders.
pub const ENTRY_ORDERS: [&str; 2] = ["newest", "oldest"];
/// A folder's Pictures layouts.
pub const PICTURES_LAYOUTS: [&str; 2] = ["masonry", "grid"];

/// The colours a folder can be marked with (the client maps them to its
/// theme).
pub const FOLDER_COLORS: [&str; 8] = [
    "red", "orange", "yellow", "green", "teal", "blue", "purple", "grey",
];

/// A change to a folder's look and the settings it hands down. `None`
/// leaves a field as it is; `Some(None)` clears it.
#[derive(Debug, Clone, Default)]
pub struct FolderSettingsPatch {
    pub icon: Option<Option<String>>,
    pub color: Option<Option<String>>,
    pub default_view: Option<Option<i16>>,
    pub refresh_interval_secs: Option<Option<i32>>,
    pub full_text: Option<Option<bool>>,
    pub hide_from_all: Option<Option<bool>>,
    pub entry_order: Option<Option<String>>,
    pub pictures_layout: Option<Option<String>>,
}

impl FolderSettingsPatch {
    pub fn is_empty(&self) -> bool {
        self.icon.is_none()
            && self.color.is_none()
            && self.default_view.is_none()
            && self.refresh_interval_secs.is_none()
            && self.full_text.is_none()
            && self.hide_from_all.is_none()
            && self.entry_order.is_none()
            && self.pictures_layout.is_none()
    }
}

/// Deepest nesting allowed (OPML import refuses deeper trees too); keeps
/// recursive walks over the tree (export) well within the stack.
pub const MAX_FOLDER_DEPTH: i64 = 64;
/// Most folders one account may have.
pub const MAX_FOLDERS: i64 = 2000;

const FOLDER_COLUMNS: &str = "id, parent_id, name, sort_order, created_at, icon, color, \
     default_view, refresh_interval_secs, full_text, hide_from_all, entry_order, pictures_layout";

impl Store {
    pub async fn create_folder(
        &self,
        user_id: i64,
        parent_id: Option<i64>,
        name: &str,
    ) -> StoreResult<Folder> {
        let name = folder_name(name)?;
        self.check_folder(user_id, parent_id).await?;
        let count: i64 = sqlx::query_scalar("SELECT count(*) FROM folders WHERE user_id = $1")
            .bind(user_id)
            .fetch_one(&self.pool)
            .await?;
        if count >= MAX_FOLDERS {
            return Err(StoreError::Invalid(format!(
                "at most {MAX_FOLDERS} folders per account"
            )));
        }
        if let Some(parent) = parent_id
            && self.folder_depth(parent).await? + 1 > MAX_FOLDER_DEPTH
        {
            return Err(StoreError::Invalid(format!(
                "folders can be nested at most {MAX_FOLDER_DEPTH} deep"
            )));
        }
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
                if self.folder_depth(parent).await? + self.subtree_height(id).await?
                    > MAX_FOLDER_DEPTH
                {
                    return Err(StoreError::Invalid(format!(
                        "folders can be nested at most {MAX_FOLDER_DEPTH} deep"
                    )));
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

    /// Deletes a folder, its subfolders and the subscriptions inside them,
    /// in one transaction. Returns the feed ids unsubscribed from.
    pub async fn delete_folder_and_feeds(&self, user_id: i64, id: i64) -> StoreResult<Vec<i64>> {
        let mut tx = self.pool.begin().await?;
        let feeds: Vec<i64> = sqlx::query_scalar(
            "DELETE FROM subscriptions WHERE user_id = $1 AND folder_id IN (
                 WITH RECURSIVE sub(id) AS (
                     SELECT id FROM folders WHERE id = $2 AND user_id = $1
                     UNION SELECT c.id FROM folders c JOIN sub ON c.parent_id = sub.id)
                 SELECT id FROM sub)
             RETURNING feed_id",
        )
        .bind(user_id)
        .bind(id)
        .fetch_all(&mut *tx)
        .await?;
        expect_one(
            sqlx::query("DELETE FROM folders WHERE user_id = $1 AND id = $2")
                .bind(user_id)
                .bind(id)
                .execute(&mut *tx)
                .await?,
        )?;
        tx.commit().await?;
        Ok(feeds)
    }

    /// Changes a folder's icon, colour and the settings it hands down.
    pub async fn update_folder_settings(
        &self,
        user_id: i64,
        id: i64,
        patch: &FolderSettingsPatch,
    ) -> StoreResult<Folder> {
        let icon = match &patch.icon {
            Some(Some(icon)) => Some(Some(folder_icon(icon)?)),
            other => other.clone(),
        };
        if let Some(Some(color)) = &patch.color
            && !FOLDER_COLORS.contains(&color.as_str())
        {
            return Err(StoreError::Invalid(format!(
                "the colour must be one of {}",
                FOLDER_COLORS.join(", ")
            )));
        }
        if patch
            .default_view
            .flatten()
            .is_some_and(|v| !(0..=5).contains(&v))
        {
            return Err(StoreError::Invalid("default_view must be 0 to 5".into()));
        }
        if let Some(Some(secs)) = patch.refresh_interval_secs
            && !crate::subscriptions::REFRESH_INTERVAL_SECS.contains(&secs)
        {
            return Err(StoreError::Invalid(
                "the refresh interval must be 1 minute to 7 days".into(),
            ));
        }
        if let Some(Some(order)) = &patch.entry_order
            && !ENTRY_ORDERS.contains(&order.as_str())
        {
            return Err(StoreError::Invalid(
                "the entry order must be newest or oldest".into(),
            ));
        }
        if let Some(Some(layout)) = &patch.pictures_layout
            && !PICTURES_LAYOUTS.contains(&layout.as_str())
        {
            return Err(StoreError::Invalid(
                "the pictures layout must be masonry or grid".into(),
            ));
        }
        let folder: Folder = sqlx::query_as(sql!(
            "UPDATE folders SET
                icon = CASE WHEN $3 THEN $4 ELSE icon END,
                color = CASE WHEN $5 THEN $6 ELSE color END,
                default_view = CASE WHEN $7 THEN $8 ELSE default_view END,
                refresh_interval_secs = CASE WHEN $9 THEN $10 ELSE refresh_interval_secs END,
                full_text = CASE WHEN $11 THEN $12 ELSE full_text END,
                hide_from_all = CASE WHEN $13 THEN $14 ELSE hide_from_all END,
                entry_order = CASE WHEN $15 THEN $16 ELSE entry_order END,
                pictures_layout = CASE WHEN $17 THEN $18 ELSE pictures_layout END
             WHERE user_id = $1 AND id = $2
             RETURNING {FOLDER_COLUMNS}"
        ))
        .bind(user_id)
        .bind(id)
        .bind(icon.is_some())
        .bind(icon.flatten())
        .bind(patch.color.is_some())
        .bind(patch.color.clone().flatten())
        .bind(patch.default_view.is_some())
        .bind(patch.default_view.flatten())
        .bind(patch.refresh_interval_secs.is_some())
        .bind(patch.refresh_interval_secs.flatten())
        .bind(patch.full_text.is_some())
        .bind(patch.full_text.flatten())
        .bind(patch.hide_from_all.is_some())
        .bind(patch.hide_from_all.flatten())
        .bind(patch.entry_order.is_some())
        .bind(patch.entry_order.clone().flatten())
        .bind(patch.pictures_layout.is_some())
        .bind(patch.pictures_layout.clone().flatten())
        .fetch_one(&self.pool)
        .await?;
        if patch.refresh_interval_secs.is_some() {
            self.pull_in_checks(user_id).await?;
        }
        Ok(folder)
    }

    /// The view a new subscription in `folder_id` gets: the nearest folder's
    /// default view, else articles.
    pub async fn default_view_in(&self, user_id: i64, folder_id: Option<i64>) -> StoreResult<i16> {
        let Some(folder_id) = folder_id else {
            return Ok(0);
        };
        let view: Option<i16> = sqlx::query_scalar(
            "SELECT fi.default_view FROM folders f, LATERAL folder_inherited(f.id) fi
             WHERE f.id = $1 AND f.user_id = $2",
        )
        .bind(folder_id)
        .bind(user_id)
        .fetch_optional(&self.pool)
        .await?
        .flatten();
        Ok(view.unwrap_or(0))
    }
}

impl Store {
    /// How deep a folder is: 1 at the top level.
    async fn folder_depth(&self, id: i64) -> StoreResult<i64> {
        Ok(sqlx::query_scalar(
            "WITH RECURSIVE up(id, parent_id, depth) AS (
                 SELECT id, parent_id, 1 FROM folders WHERE id = $1
                 UNION ALL
                 SELECT f.id, f.parent_id, up.depth + 1 FROM folders f JOIN up ON f.id = up.parent_id
                 WHERE up.depth <= $2)
             SELECT COALESCE(max(depth), 0)::BIGINT FROM up",
        )
        .bind(id)
        .bind(MAX_FOLDER_DEPTH + 1)
        .fetch_one(&self.pool)
        .await?)
    }

    /// Levels in a folder's subtree, counting the folder itself (1 when it
    /// has no subfolders).
    async fn subtree_height(&self, id: i64) -> StoreResult<i64> {
        Ok(sqlx::query_scalar(
            "WITH RECURSIVE down(id, depth) AS (
                 SELECT id, 1 FROM folders WHERE id = $1
                 UNION ALL
                 SELECT f.id, down.depth + 1 FROM folders f JOIN down ON f.parent_id = down.id
                 WHERE down.depth <= $2)
             SELECT COALESCE(max(depth), 0)::BIGINT FROM down",
        )
        .bind(id)
        .bind(MAX_FOLDER_DEPTH + 1)
        .fetch_one(&self.pool)
        .await?)
    }
}

/// A folder icon: trimmed, 1 to 16 characters, no control characters.
fn folder_icon(icon: &str) -> StoreResult<String> {
    let icon = icon.trim();
    if icon.is_empty() || icon.chars().count() > 16 || icon.chars().any(char::is_control) {
        return Err(StoreError::Invalid(
            "the icon must be 1 to 16 characters (an emoji)".into(),
        ));
    }
    Ok(icon.to_owned())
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
    async fn nesting_depth_is_capped(pool: sqlx::PgPool) {
        let store = Store::from_pool(pool);
        let u = user(&store, "a@example.com").await;
        let mut parent = None;
        let mut first = None;
        for n in 0..MAX_FOLDER_DEPTH {
            let f = store
                .create_folder(u.id, parent, &format!("F{n}"))
                .await
                .unwrap();
            first.get_or_insert(f.id);
            parent = Some(f.id);
        }
        assert!(matches!(
            store.create_folder(u.id, parent, "too deep").await,
            Err(StoreError::Invalid(_))
        ));
        // Moving a two-level subtree under the deepest folder is refused too.
        let a = store.create_folder(u.id, None, "A").await.unwrap();
        store.create_folder(u.id, Some(a.id), "B").await.unwrap();
        assert!(matches!(
            store
                .update_folder(u.id, a.id, None, Some(parent), None)
                .await,
            Err(StoreError::Invalid(_))
        ));
        assert!(first.is_some());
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

    #[sqlx::test(migrator = "crate::MIGRATOR")]
    async fn settings_are_checked_and_inherited(pool: sqlx::PgPool) {
        let store = Store::from_pool(pool);
        let u = user(&store, "a@example.com").await;
        let other = user(&store, "b@example.com").await;
        let top = store.create_folder(u.id, None, "Top").await.unwrap();
        let child = store
            .create_folder(u.id, Some(top.id), "Child")
            .await
            .unwrap();
        let set = FolderSettingsPatch {
            icon: Some(Some(" 🦀 ".into())),
            color: Some(Some("teal".into())),
            default_view: Some(Some(2)),
            ..Default::default()
        };
        let f = store
            .update_folder_settings(u.id, top.id, &set)
            .await
            .unwrap();
        assert_eq!(f.icon.as_deref(), Some("🦀"));
        assert_eq!(f.color.as_deref(), Some("teal"));
        assert_eq!(
            store.default_view_in(u.id, Some(child.id)).await.unwrap(),
            2
        );
        assert_eq!(store.default_view_in(u.id, None).await.unwrap(), 0);
        // Someone else's folder: their default doesn't leak, and they can't
        // change it.
        assert_eq!(
            store
                .default_view_in(other.id, Some(child.id))
                .await
                .unwrap(),
            0
        );
        assert!(matches!(
            store.update_folder_settings(other.id, top.id, &set).await,
            Err(StoreError::NotFound)
        ));
        for bad in [
            FolderSettingsPatch {
                color: Some(Some("#ff0000".into())),
                ..Default::default()
            },
            FolderSettingsPatch {
                icon: Some(Some("x".repeat(17))),
                ..Default::default()
            },
            FolderSettingsPatch {
                default_view: Some(Some(9)),
                ..Default::default()
            },
            FolderSettingsPatch {
                refresh_interval_secs: Some(Some(5)),
                ..Default::default()
            },
        ] {
            assert!(matches!(
                store.update_folder_settings(u.id, top.id, &bad).await,
                Err(StoreError::Invalid(_))
            ));
        }
        // Clearing.
        let clear = FolderSettingsPatch {
            icon: Some(None),
            color: Some(None),
            ..Default::default()
        };
        let f = store
            .update_folder_settings(u.id, top.id, &clear)
            .await
            .unwrap();
        assert!(f.icon.is_none() && f.color.is_none());
        assert_eq!(f.default_view, Some(2));
    }

    #[sqlx::test(migrator = "crate::MIGRATOR")]
    async fn delete_with_feeds_unsubscribes_the_subtree(pool: sqlx::PgPool) {
        let store = Store::from_pool(pool);
        let u = user(&store, "a@example.com").await;
        let other = user(&store, "b@example.com").await;
        let top = store.create_folder(u.id, None, "Top").await.unwrap();
        let child = store
            .create_folder(u.id, Some(top.id), "Child")
            .await
            .unwrap();
        let inside = store.upsert_feed("https://in.example/feed").await.unwrap();
        let outside = store.upsert_feed("https://out.example/feed").await.unwrap();
        store
            .subscribe(
                u.id,
                inside.id,
                &NewSubscription {
                    folder_id: Some(child.id),
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        store
            .subscribe(u.id, outside.id, &NewSubscription::default())
            .await
            .unwrap();
        assert!(matches!(
            store.delete_folder_and_feeds(other.id, top.id).await,
            Err(StoreError::NotFound)
        ));
        assert_eq!(store.subscription_count(u.id).await.unwrap(), 2);
        assert_eq!(
            store.delete_folder_and_feeds(u.id, top.id).await.unwrap(),
            vec![inside.id]
        );
        assert_eq!(store.subscription_count(u.id).await.unwrap(), 1);
        assert!(store.folders(u.id).await.unwrap().is_empty());
    }
}
