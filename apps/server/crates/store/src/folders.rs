//! A user's folder tree (unlimited nesting). Deleting a folder deletes its
//! subfolders; subscriptions inside move to the top level (hidden ones stay
//! hidden).
//!
//! Every folder belongs to one category (the views, 0 to 5) and holds only
//! feeds of that category; subfolders have their parent's. The database
//! checks this when a transaction commits (migration 0017); the methods
//! here refuse such changes first, with a clearer message.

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
    /// The category of every feed inside: 0 articles, 1 social, 2 pictures,
    /// 3 videos, 4 audio, 5 notifications. Subfolders have their parent's.
    pub category: i16,
    /// Seconds between checks for the feeds inside; `None` follows the parent.
    pub refresh_interval_secs: Option<i32>,
    /// Fetch full text for new entries of the feeds inside; `None` follows
    /// the parent.
    pub full_text: Option<bool>,
    /// Hidden: the folder, its subfolders and every feed inside are left
    /// out of every answer unless the session unlocked hidden feeds.
    pub hidden: bool,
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
    /// A top-level folder's category; its subfolders and every feed inside
    /// change with it.
    pub category: Option<i16>,
    pub refresh_interval_secs: Option<Option<i32>>,
    pub full_text: Option<Option<bool>>,
    pub hidden: Option<bool>,
    pub entry_order: Option<Option<String>>,
    pub pictures_layout: Option<Option<String>>,
}

impl FolderSettingsPatch {
    pub fn is_empty(&self) -> bool {
        self.icon.is_none()
            && self.color.is_none()
            && self.category.is_none()
            && self.refresh_interval_secs.is_none()
            && self.full_text.is_none()
            && self.hidden.is_none()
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
     category, refresh_interval_secs, full_text, hidden, entry_order, pictures_layout";

/// The categories (views) a folder or subscription can have.
pub const CATEGORIES: std::ops::RangeInclusive<i16> = 0..=5;

/// Fails unless `category` is 0 to 5.
pub(crate) fn check_category(category: i16) -> StoreResult<()> {
    if CATEGORIES.contains(&category) {
        Ok(())
    } else {
        Err(StoreError::Invalid("the category must be 0 to 5".into()))
    }
}

const SUBFOLDER_CATEGORY: &str = "a subfolder has the category of the folder it is in";

impl Store {
    /// Creates a folder. A subfolder has its parent's category (`category`
    /// may be left out, or must match); a top-level folder gets `category`,
    /// else Articles.
    pub async fn create_folder(
        &self,
        user_id: i64,
        parent_id: Option<i64>,
        name: &str,
        category: Option<i16>,
    ) -> StoreResult<Folder> {
        let name = folder_name(name)?;
        self.check_folder(user_id, parent_id).await?;
        if let Some(c) = category {
            check_category(c)?;
        }
        let category = match self.folder_category(user_id, parent_id).await? {
            Some(parent) if category.is_some_and(|c| c != parent) => {
                return Err(StoreError::Invalid(SUBFOLDER_CATEGORY.into()));
            }
            Some(parent) => parent,
            None => category.unwrap_or(0),
        };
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
            "INSERT INTO folders (user_id, parent_id, name, sort_order, category)
             VALUES ($1, $2, $3,
                     (SELECT COALESCE(max(sort_order), 0) + 1 FROM folders
                      WHERE user_id = $1 AND parent_id IS NOT DISTINCT FROM $2),
                     $4)
             RETURNING {FOLDER_COLUMNS}"
        ))
        .bind(user_id)
        .bind(parent_id)
        .bind(name)
        .bind(category)
        .fetch_one(&self.pool)
        .await?)
    }

    /// Returns the folder called `name` in `category` under `parent_id`,
    /// creating it if needed (OPML import uses this so re-imports don't
    /// duplicate folders). Without `include_hidden`, hidden folders are
    /// never reused.
    pub async fn ensure_folder(
        &self,
        user_id: i64,
        parent_id: Option<i64>,
        name: &str,
        category: i16,
        include_hidden: bool,
    ) -> StoreResult<Folder> {
        let name = folder_name(name)?;
        let existing: Option<Folder> = sqlx::query_as(sql!(
            "SELECT {FOLDER_COLUMNS} FROM folders
             WHERE user_id = $1 AND parent_id IS NOT DISTINCT FROM $2 AND name = $3
               AND category = $4
               AND ($5 OR id NOT IN (SELECT id FROM hidden_folders($1)))
             ORDER BY id LIMIT 1"
        ))
        .bind(user_id)
        .bind(parent_id)
        .bind(&name)
        .bind(category)
        .bind(include_hidden)
        .fetch_optional(&self.pool)
        .await?;
        match existing {
            Some(folder) => Ok(folder),
            None => {
                self.create_folder(user_id, parent_id, &name, Some(category))
                    .await
            }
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
        let name = name.as_deref();
        if let Some(parent) = parent_id {
            self.check_folder(user_id, parent).await?;
            if let Some(parent) = parent {
                self.check_parent(user_id, id, parent, None).await?;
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

    /// Whether `id` may go into `parent`: not into itself or its subfolders,
    /// not deeper than the nesting limit, and only into a folder of the
    /// category it will have: `category` when it changes on the way (ADR
    /// 0021), else its own.
    async fn check_parent(
        &self,
        user_id: i64,
        id: i64,
        parent: i64,
        category: Option<i16>,
    ) -> StoreResult<()> {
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
        let categories: (Option<i16>, Option<i16>) = sqlx::query_as(
            "SELECT (SELECT category FROM folders WHERE id = $1 AND user_id = $3),
                    (SELECT category FROM folders WHERE id = $2 AND user_id = $3)",
        )
        .bind(id)
        .bind(parent)
        .bind(user_id)
        .fetch_one(&self.pool)
        .await?;
        if let (Some(own), Some(theirs)) = categories
            && category.unwrap_or(own) != theirs
        {
            return Err(StoreError::Invalid(SUBFOLDER_CATEGORY.into()));
        }
        if self.folder_depth(parent).await? + self.subtree_height(id).await? > MAX_FOLDER_DEPTH {
            return Err(StoreError::Invalid(format!(
                "folders can be nested at most {MAX_FOLDER_DEPTH} deep"
            )));
        }
        Ok(())
    }

    /// Moves a folder into another category in one step (a drag between the
    /// sidebar's category groups, ADR 0021): under `parent` (a folder of
    /// that category; `None`: its top level), with its subfolders and every
    /// feed inside taking `category`. One transaction, so the category
    /// triggers see the finished move.
    pub async fn move_folder_to_category(
        &self,
        user_id: i64,
        id: i64,
        parent: Option<i64>,
        category: i16,
        sort_order: Option<f64>,
    ) -> StoreResult<Folder> {
        check_category(category)?;
        // Someone else's folder is not found (by the update below).
        self.check_folder(user_id, parent).await?;
        if let Some(parent) = parent {
            self.check_parent(user_id, id, parent, Some(category))
                .await?;
        }
        let mut tx = self.pool.begin().await?;
        expect_one(
            sqlx::query(
                "UPDATE folders SET parent_id = $3, sort_order = COALESCE($4, sort_order)
                 WHERE user_id = $1 AND id = $2",
            )
            .bind(user_id)
            .bind(id)
            .bind(parent)
            .bind(sort_order)
            .execute(&mut *tx)
            .await?,
        )?;
        sqlx::query(
            "WITH RECURSIVE sub(id) AS (
                 SELECT $2::BIGINT
                 UNION SELECT c.id FROM folders c JOIN sub ON c.parent_id = sub.id)
             UPDATE subscriptions SET view_type = $3
             WHERE user_id = $1 AND folder_id IN (SELECT id FROM sub)",
        )
        .bind(user_id)
        .bind(id)
        .bind(category)
        .execute(&mut *tx)
        .await?;
        let folder = sqlx::query_as(sql!(
            "WITH RECURSIVE sub(id) AS (
                 SELECT $2::BIGINT
                 UNION SELECT c.id FROM folders c JOIN sub ON c.parent_id = sub.id)
             UPDATE folders SET category = $3
             WHERE user_id = $1 AND id IN (SELECT id FROM sub)
             RETURNING {FOLDER_COLUMNS}"
        ))
        .bind(user_id)
        .bind(id)
        .bind(category)
        .fetch_all(&mut *tx)
        .await?
        .into_iter()
        .find(|f: &Folder| f.id == id)
        .ok_or(StoreError::NotFound)?;
        tx.commit().await?;
        Ok(folder)
    }

    /// Deletes a folder and its subfolders; the subscriptions inside move
    /// to the top level, and hidden ones stay hidden.
    pub async fn delete_folder(&self, user_id: i64, id: i64) -> StoreResult<()> {
        let mut tx = self.pool.begin().await?;
        keep_hidden(&mut tx, user_id, id).await?;
        expect_one(
            sqlx::query("DELETE FROM folders WHERE user_id = $1 AND id = $2")
                .bind(user_id)
                .bind(id)
                .execute(&mut *tx)
                .await?,
        )?;
        tx.commit().await?;
        Ok(())
    }

    /// Deletes a folder, its subfolders and the subscriptions inside them,
    /// in one transaction. Returns the feed ids unsubscribed from. Without
    /// `include_hidden`, hidden feeds inside are kept (they move to the top
    /// level like the feeds of a plain delete, still hidden).
    pub async fn delete_folder_and_feeds(
        &self,
        user_id: i64,
        id: i64,
        include_hidden: bool,
    ) -> StoreResult<Vec<i64>> {
        let mut tx = self.pool.begin().await?;
        keep_hidden(&mut tx, user_id, id).await?;
        let feeds: Vec<i64> = sqlx::query_scalar(
            "DELETE FROM subscriptions WHERE user_id = $1 AND folder_id IN (
                 WITH RECURSIVE sub(id) AS (
                     SELECT id FROM folders WHERE id = $2 AND user_id = $1
                     UNION SELECT c.id FROM folders c JOIN sub ON c.parent_id = sub.id)
                 SELECT id FROM sub)
               AND ($3 OR feed_id NOT IN (SELECT feed_id FROM hidden_feeds($1)))
             RETURNING feed_id",
        )
        .bind(user_id)
        .bind(id)
        .bind(include_hidden)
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
        if let Some(category) = patch.category {
            check_category(category)?;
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
        let mut tx = self.pool.begin().await?;
        let folder: Folder = sqlx::query_as(sql!(
            "UPDATE folders SET
                icon = CASE WHEN $3 THEN $4 ELSE icon END,
                color = CASE WHEN $5 THEN $6 ELSE color END,
                refresh_interval_secs = CASE WHEN $7 THEN $8 ELSE refresh_interval_secs END,
                full_text = CASE WHEN $9 THEN $10 ELSE full_text END,
                hidden = COALESCE($11, hidden),
                entry_order = CASE WHEN $12 THEN $13 ELSE entry_order END,
                pictures_layout = CASE WHEN $14 THEN $15 ELSE pictures_layout END
             WHERE user_id = $1 AND id = $2
             RETURNING {FOLDER_COLUMNS}"
        ))
        .bind(user_id)
        .bind(id)
        .bind(icon.is_some())
        .bind(icon.flatten())
        .bind(patch.color.is_some())
        .bind(patch.color.clone().flatten())
        .bind(patch.refresh_interval_secs.is_some())
        .bind(patch.refresh_interval_secs.flatten())
        .bind(patch.full_text.is_some())
        .bind(patch.full_text.flatten())
        .bind(patch.hidden)
        .bind(patch.entry_order.is_some())
        .bind(patch.entry_order.clone().flatten())
        .bind(patch.pictures_layout.is_some())
        .bind(patch.pictures_layout.clone().flatten())
        .fetch_one(&mut *tx)
        .await?;
        let folder = match patch.category {
            Some(category) if category != folder.category => {
                if folder.parent_id.is_some() {
                    return Err(StoreError::Invalid(
                        "a subfolder has the category of the folder it is in; \
                         change the top folder's"
                            .into(),
                    ));
                }
                // The folder, its subfolders and every feed inside move together.
                sqlx::query(
                    "WITH RECURSIVE sub(id) AS (
                         SELECT $2::BIGINT
                         UNION SELECT c.id FROM folders c JOIN sub ON c.parent_id = sub.id)
                     UPDATE subscriptions SET view_type = $3
                     WHERE user_id = $1 AND folder_id IN (SELECT id FROM sub)",
                )
                .bind(user_id)
                .bind(id)
                .bind(category)
                .execute(&mut *tx)
                .await?;
                sqlx::query_as(sql!(
                    "WITH RECURSIVE sub(id) AS (
                         SELECT $2::BIGINT
                         UNION SELECT c.id FROM folders c JOIN sub ON c.parent_id = sub.id)
                     UPDATE folders SET category = $3
                     WHERE user_id = $1 AND id IN (SELECT id FROM sub)
                     RETURNING {FOLDER_COLUMNS}"
                ))
                .bind(user_id)
                .bind(id)
                .bind(category)
                .fetch_all(&mut *tx)
                .await?
                .into_iter()
                .find(|f: &Folder| f.id == id)
                .ok_or(StoreError::NotFound)?
            }
            _ => folder,
        };
        tx.commit().await?;
        if patch.refresh_interval_secs.is_some() {
            self.pull_in_checks(user_id).await?;
        }
        Ok(folder)
    }

    /// The category of one of the user's folders; `None` for no folder or
    /// someone else's.
    pub async fn folder_category(
        &self,
        user_id: i64,
        folder_id: Option<i64>,
    ) -> StoreResult<Option<i16>> {
        let Some(folder_id) = folder_id else {
            return Ok(None);
        };
        Ok(
            sqlx::query_scalar("SELECT category FROM folders WHERE id = $1 AND user_id = $2")
                .bind(folder_id)
                .bind(user_id)
                .fetch_optional(&self.pool)
                .await?,
        )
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

/// A folder name: control characters (newlines, tabs, escapes) removed,
/// then trimmed, 1 to 200 characters. Typed names, renames and OPML imports
/// all come through here.
fn folder_name(name: &str) -> StoreResult<String> {
    let cleaned: String = name.chars().filter(|c| !c.is_control()).collect();
    let name = cleaned.trim();
    if name.is_empty() || name.chars().count() > 200 {
        return Err(StoreError::Invalid(
            "folder name must be 1 to 200 characters".into(),
        ));
    }
    Ok(name.to_owned())
}

/// Marks the subscriptions in folder `id` and its subfolders that are
/// hidden (by themselves or through a folder) hidden themselves, before the
/// folders go: they move to the top level, where only their own flag hides
/// them.
async fn keep_hidden(conn: &mut sqlx::PgConnection, user_id: i64, id: i64) -> StoreResult<()> {
    sqlx::query(
        "UPDATE subscriptions SET hidden = true
         WHERE user_id = $1 AND NOT hidden
           AND feed_id IN (SELECT feed_id FROM hidden_feeds($1))
           AND folder_id IN (
               WITH RECURSIVE sub(id) AS (
                   SELECT id FROM folders WHERE id = $2 AND user_id = $1
                   UNION SELECT c.id FROM folders c JOIN sub ON c.parent_id = sub.id)
               SELECT id FROM sub)",
    )
    .bind(user_id)
    .bind(id)
    .execute(conn)
    .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{NewSubscription, test_support::user};

    /// Control characters never reach a folder name, whichever way it
    /// arrives (create, rename, OPML import), and an import finds the
    /// folder it made before under the cleaned name.
    #[sqlx::test(migrator = "crate::MIGRATOR")]
    async fn folder_names_lose_control_characters(pool: sqlx::PgPool) {
        let store = Store::from_pool(pool);
        let u = user(&store, "a@example.com").await;
        let f = store
            .create_folder(u.id, None, " News\n\t\u{1b}[31mToday\u{7} ", None)
            .await
            .unwrap();
        assert_eq!(f.name, "News[31mToday");
        let renamed = store
            .update_folder(u.id, f.id, Some("Tech\r\nNews"), None, None)
            .await
            .unwrap();
        assert_eq!(renamed.name, "TechNews");
        let again = store
            .ensure_folder(u.id, None, "Tech\u{0}News", 0, false)
            .await
            .unwrap();
        assert_eq!(again.id, f.id);
        assert!(matches!(
            store.create_folder(u.id, None, "\n\u{1b}", None).await,
            Err(StoreError::Invalid(_))
        ));
    }

    #[sqlx::test(migrator = "crate::MIGRATOR")]
    async fn tree_moves_and_cycles(pool: sqlx::PgPool) {
        let store = Store::from_pool(pool);
        let u = user(&store, "a@example.com").await;
        let top = store.create_folder(u.id, None, "Top", None).await.unwrap();
        let mid = store
            .create_folder(u.id, Some(top.id), "Mid", None)
            .await
            .unwrap();
        let leaf = store
            .create_folder(u.id, Some(mid.id), "Leaf", None)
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
                .ensure_folder(u.id, Some(top.id), "Mid", 0, false)
                .await
                .unwrap()
                .id,
            mid.id
        );
        assert!(store.create_folder(u.id, None, "  ", None).await.is_err());
    }

    #[sqlx::test(migrator = "crate::MIGRATOR")]
    async fn nesting_depth_is_capped(pool: sqlx::PgPool) {
        let store = Store::from_pool(pool);
        let u = user(&store, "a@example.com").await;
        let mut parent = None;
        let mut first = None;
        for n in 0..MAX_FOLDER_DEPTH {
            let f = store
                .create_folder(u.id, parent, &format!("F{n}"), None)
                .await
                .unwrap();
            first.get_or_insert(f.id);
            parent = Some(f.id);
        }
        assert!(matches!(
            store.create_folder(u.id, parent, "too deep", None).await,
            Err(StoreError::Invalid(_))
        ));
        // Moving a two-level subtree under the deepest folder is refused too.
        let a = store.create_folder(u.id, None, "A", None).await.unwrap();
        store
            .create_folder(u.id, Some(a.id), "B", None)
            .await
            .unwrap();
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
        let top = store.create_folder(u.id, None, "Top", None).await.unwrap();
        let child = store
            .create_folder(u.id, Some(top.id), "Child", None)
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
    async fn settings_are_checked(pool: sqlx::PgPool) {
        let store = Store::from_pool(pool);
        let u = user(&store, "a@example.com").await;
        let other = user(&store, "b@example.com").await;
        let top = store.create_folder(u.id, None, "Top", None).await.unwrap();
        let set = FolderSettingsPatch {
            icon: Some(Some(" 🦀 ".into())),
            color: Some(Some("teal".into())),
            hidden: Some(true),
            ..Default::default()
        };
        let f = store
            .update_folder_settings(u.id, top.id, &set)
            .await
            .unwrap();
        assert_eq!(f.icon.as_deref(), Some("🦀"));
        assert_eq!(f.color.as_deref(), Some("teal"));
        assert!(f.hidden);
        // Someone else's folder: they can't change it.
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
                category: Some(9),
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
        assert!(f.icon.is_none() && f.color.is_none() && f.hidden);
    }

    #[sqlx::test(migrator = "crate::MIGRATOR")]
    async fn folders_hold_one_category(pool: sqlx::PgPool) {
        let store = Store::from_pool(pool);
        let u = user(&store, "a@example.com").await;
        let videos = store
            .create_folder(u.id, None, "Videos", Some(3))
            .await
            .unwrap();
        assert_eq!(videos.category, 3);
        // Subfolders take their parent's category; another is refused.
        let sub = store
            .create_folder(u.id, Some(videos.id), "Talks", None)
            .await
            .unwrap();
        assert_eq!(sub.category, 3);
        assert!(matches!(
            store
                .create_folder(u.id, Some(videos.id), "Odd", Some(0))
                .await,
            Err(StoreError::Invalid(_))
        ));
        assert_eq!(
            store
                .create_folder(u.id, None, "Plain", None)
                .await
                .unwrap()
                .category,
            0
        );
        let news = store
            .create_folder(u.id, None, "News", Some(0))
            .await
            .unwrap();
        // A folder can't move under a folder of another category.
        assert!(matches!(
            store
                .update_folder(u.id, sub.id, None, Some(Some(news.id)), None)
                .await,
            Err(StoreError::Invalid(_))
        ));
        // Feeds: only of the folder's category.
        let feed = store.upsert_feed("https://v.example/feed").await.unwrap();
        assert!(matches!(
            store
                .subscribe(
                    u.id,
                    feed.id,
                    &NewSubscription {
                        folder_id: Some(sub.id),
                        view_type: 0,
                        ..Default::default()
                    },
                )
                .await,
            Err(StoreError::Invalid(_))
        ));
        let s = store
            .subscribe(
                u.id,
                feed.id,
                &NewSubscription {
                    folder_id: Some(sub.id),
                    view_type: 3,
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        // A top folder's category change takes its subfolders and feeds along.
        let changed = store
            .update_folder_settings(
                u.id,
                videos.id,
                &FolderSettingsPatch {
                    category: Some(2),
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        assert_eq!(changed.category, 2);
        assert_eq!(store.subscription(u.id, s.id).await.unwrap().view_type, 2);
        let all = store.folders(u.id).await.unwrap();
        assert_eq!(all.iter().find(|f| f.id == sub.id).unwrap().category, 2);
        // A subfolder's own category can't change.
        assert!(matches!(
            store
                .update_folder_settings(
                    u.id,
                    sub.id,
                    &FolderSettingsPatch {
                        category: Some(4),
                        ..Default::default()
                    },
                )
                .await,
            Err(StoreError::Invalid(_))
        ));
        // The database refuses a mismatch even without the store's checks.
        let raw = sqlx::query("UPDATE subscriptions SET view_type = 0 WHERE id = $1")
            .bind(s.id)
            .execute(store.pool())
            .await;
        assert!(
            matches!(raw.map_err(StoreError::from), Err(StoreError::Invalid(m)) if m.contains("category"))
        );
        assert_eq!(
            store.folder_category(u.id, Some(sub.id)).await.unwrap(),
            Some(2)
        );
        assert_eq!(store.folder_category(u.id, None).await.unwrap(), None);
    }

    /// A drag into another category's group or folder (ADR 0021): the
    /// folder, its subfolders and the feeds inside move and change category
    /// in one step; the parent must be of the new category.
    #[sqlx::test(migrator = "crate::MIGRATOR")]
    async fn folders_move_into_another_category(pool: sqlx::PgPool) {
        let store = Store::from_pool(pool);
        let u = user(&store, "a@example.com").await;
        let news = store
            .create_folder(u.id, None, "News", Some(0))
            .await
            .unwrap();
        let tech = store
            .create_folder(u.id, Some(news.id), "Tech", None)
            .await
            .unwrap();
        let deep = store
            .create_folder(u.id, Some(tech.id), "Deep", None)
            .await
            .unwrap();
        let feed = store.upsert_feed("https://t.example/feed").await.unwrap();
        let s = store
            .subscribe(
                u.id,
                feed.id,
                &NewSubscription {
                    folder_id: Some(deep.id),
                    view_type: 0,
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        let clips = store
            .create_folder(u.id, None, "Clips", Some(3))
            .await
            .unwrap();
        let category_of = |id: i64| {
            let store = store.clone();
            async move {
                let all = store.folders(u.id).await.unwrap();
                all.iter().find(|f| f.id == id).unwrap().category
            }
        };

        // A subfolder of Articles to the top level of Videos.
        let moved = store
            .move_folder_to_category(u.id, tech.id, None, 3, Some(5.0))
            .await
            .unwrap();
        assert_eq!(
            (moved.parent_id, moved.category, moved.sort_order),
            (None, 3, 5.0)
        );
        assert_eq!(category_of(deep.id).await, 3);
        assert_eq!(store.subscription(u.id, s.id).await.unwrap().view_type, 3);
        assert_eq!(category_of(news.id).await, 0);

        // Into a Videos folder, then back into Articles under News (Undo).
        let moved = store
            .move_folder_to_category(u.id, tech.id, Some(clips.id), 3, None)
            .await
            .unwrap();
        assert_eq!(moved.parent_id, Some(clips.id));
        let back = store
            .move_folder_to_category(u.id, tech.id, Some(news.id), 0, None)
            .await
            .unwrap();
        assert_eq!((back.parent_id, back.category), (Some(news.id), 0));
        assert_eq!(store.subscription(u.id, s.id).await.unwrap().view_type, 0);
        assert_eq!(category_of(deep.id).await, 0);

        // Refused: a parent of another category, itself or its subfolder,
        // an unknown category, someone else's folder.
        for (parent, category) in [
            (Some(clips.id), 0),
            (Some(news.id), 3),
            (Some(deep.id), 0),
            (Some(tech.id), 0),
            (None, 9),
        ] {
            assert!(
                matches!(
                    store
                        .move_folder_to_category(u.id, tech.id, parent, category, None)
                        .await,
                    Err(StoreError::Invalid(_))
                ),
                "{parent:?} {category}"
            );
        }
        let other = user(&store, "b@example.com").await;
        assert!(matches!(
            store
                .move_folder_to_category(other.id, tech.id, None, 3, None)
                .await,
            Err(StoreError::NotFound)
        ));
        assert_eq!(category_of(tech.id).await, 0);
    }

    #[sqlx::test(migrator = "crate::MIGRATOR")]
    async fn delete_with_feeds_unsubscribes_the_subtree(pool: sqlx::PgPool) {
        let store = Store::from_pool(pool);
        let u = user(&store, "a@example.com").await;
        let other = user(&store, "b@example.com").await;
        let top = store.create_folder(u.id, None, "Top", None).await.unwrap();
        let child = store
            .create_folder(u.id, Some(top.id), "Child", None)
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
            store.delete_folder_and_feeds(other.id, top.id, true).await,
            Err(StoreError::NotFound)
        ));
        assert_eq!(store.subscription_count(u.id).await.unwrap(), 2);
        assert_eq!(
            store
                .delete_folder_and_feeds(u.id, top.id, true)
                .await
                .unwrap(),
            vec![inside.id]
        );
        assert_eq!(store.subscription_count(u.id).await.unwrap(), 1);
        assert!(store.folders(u.id).await.unwrap().is_empty());
    }
}
