//! Folder tree: create, move (with cycle prevention), delete, and the sidebar tree
//! with unread counts rolled up through ancestors.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::{
    Db, DbError, DbResult, Feed, FeedWithCount, Folder, FolderNode, FolderSettings, Tree, ViewType,
    now_ms,
};

#[derive(Debug, Clone, Default, Deserialize, ToSchema)]
pub struct NewFolder {
    pub name: String,
    pub parent_id: Option<i64>,
    pub icon: Option<String>,
    pub color: Option<String>,
}

/// Partial update. `parent_id: Some(None)` moves the folder to the root.
#[derive(Debug, Clone, Default, Deserialize, ToSchema)]
pub struct FolderPatch {
    pub name: Option<String>,
    #[serde(default, with = "double_option")]
    #[schema(value_type = Option<i64>)]
    pub parent_id: Option<Option<i64>>,
    #[serde(default, with = "double_option")]
    #[schema(value_type = Option<String>)]
    pub icon: Option<Option<String>>,
    #[serde(default, with = "double_option")]
    #[schema(value_type = Option<String>)]
    pub color: Option<Option<String>>,
    pub sort_order: Option<f64>,
    pub collapsed: Option<bool>,
    #[serde(default, with = "double_option")]
    #[schema(value_type = Option<ViewType>)]
    pub default_view: Option<Option<ViewType>>,
    pub settings: Option<FolderSettings>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum DeleteMode {
    /// Child folders and feeds move up to the deleted folder's parent.
    #[default]
    MoveChildrenUp,
    /// Delete the whole subtree, including the feeds in it and their entries.
    DeleteFeeds,
}

/// Distinguishes "field absent" from "field set to null" in JSON patches.
pub mod double_option {
    use serde::{Deserialize, Deserializer};
    pub fn deserialize<'de, T, D>(d: D) -> Result<Option<Option<T>>, D::Error>
    where
        T: Deserialize<'de>,
        D: Deserializer<'de>,
    {
        Option::<T>::deserialize(d).map(Some)
    }
}

impl Db {
    pub async fn folders(&self) -> DbResult<Vec<Folder>> {
        Ok(sqlx::query_as::<_, Folder>(
            "SELECT id, parent_id, name, icon, color, sort_order, collapsed, default_view,
                    settings_json AS settings, created_at
             FROM folders ORDER BY sort_order, name COLLATE NOCASE",
        )
        .fetch_all(&self.pool)
        .await?)
    }

    pub async fn folder(&self, id: i64) -> DbResult<Folder> {
        sqlx::query_as::<_, Folder>(
            "SELECT id, parent_id, name, icon, color, sort_order, collapsed, default_view,
                    settings_json AS settings, created_at
             FROM folders WHERE id = ?",
        )
        .bind(id)
        .fetch_optional(&self.pool)
        .await?
        .ok_or(DbError::NotFound)
    }

    pub async fn create_folder(&self, f: NewFolder) -> DbResult<Folder> {
        let name = f.name.trim();
        if name.is_empty() {
            return Err(DbError::Invalid("folder name is empty".into()));
        }
        if let Some(p) = f.parent_id {
            self.folder(p).await?;
        }
        let next: f64 = sqlx::query_scalar(
            "SELECT COALESCE(MAX(sort_order), 0.0) + 1.0 FROM folders WHERE parent_id IS ?",
        )
        .bind(f.parent_id)
        .fetch_one(&self.pool)
        .await?;
        let id = sqlx::query(
            "INSERT INTO folders (parent_id, name, icon, color, sort_order, created_at)
             VALUES (?, ?, ?, ?, ?, ?)",
        )
        .bind(f.parent_id)
        .bind(name)
        .bind(f.icon)
        .bind(f.color)
        .bind(next)
        .bind(now_ms())
        .execute(&self.pool)
        .await?
        .last_insert_rowid();
        self.folder(id).await
    }

    /// Find a direct child folder by name, or create it. Used by OPML import.
    pub async fn ensure_folder(&self, parent_id: Option<i64>, name: &str) -> DbResult<Folder> {
        let existing: Option<i64> = sqlx::query_scalar(
            "SELECT id FROM folders WHERE parent_id IS ? AND name = ? COLLATE NOCASE LIMIT 1",
        )
        .bind(parent_id)
        .bind(name.trim())
        .fetch_optional(&self.pool)
        .await?;
        match existing {
            Some(id) => self.folder(id).await,
            None => {
                self.create_folder(NewFolder {
                    name: name.into(),
                    parent_id,
                    ..Default::default()
                })
                .await
            }
        }
    }

    /// IDs of `id` and all of its descendants.
    pub async fn folder_subtree_ids(&self, id: i64) -> DbResult<Vec<i64>> {
        Ok(sqlx::query_scalar(
            "WITH RECURSIVE sub(id) AS (
                 SELECT ?1 UNION ALL SELECT f.id FROM folders f JOIN sub ON f.parent_id = sub.id
             ) SELECT id FROM sub",
        )
        .bind(id)
        .fetch_all(&self.pool)
        .await?)
    }

    /// Returns true if `ancestor` is `node` or one of its ancestors.
    async fn is_ancestor_or_self(&self, ancestor: i64, node: i64) -> DbResult<bool> {
        let hit: Option<i64> = sqlx::query_scalar(
            "WITH RECURSIVE up(id, parent_id) AS (
                 SELECT id, parent_id FROM folders WHERE id = ?1
                 UNION ALL SELECT f.id, f.parent_id FROM folders f JOIN up ON f.id = up.parent_id
             ) SELECT id FROM up WHERE id = ?2 LIMIT 1",
        )
        .bind(node)
        .bind(ancestor)
        .fetch_optional(&self.pool)
        .await?;
        Ok(hit.is_some())
    }

    pub async fn update_folder(&self, id: i64, p: FolderPatch) -> DbResult<Folder> {
        let current = self.folder(id).await?;
        if let Some(Some(new_parent)) = p.parent_id {
            self.folder(new_parent).await?;
            if self.is_ancestor_or_self(id, new_parent).await? {
                return Err(DbError::Invalid(
                    "cannot move a folder into itself or one of its sub-folders".into(),
                ));
            }
        }
        let name = match p.name {
            Some(n) if n.trim().is_empty() => {
                return Err(DbError::Invalid("folder name is empty".into()));
            }
            Some(n) => n.trim().to_string(),
            None => current.name,
        };
        let parent_id = p.parent_id.unwrap_or(current.parent_id);
        let icon = p.icon.unwrap_or(current.icon);
        let color = p.color.unwrap_or(current.color);
        let default_view = p.default_view.unwrap_or(current.default_view);
        let settings = p.settings.unwrap_or(current.settings);
        if matches!(settings.refresh_interval_secs, Some(s) if s < 60) {
            return Err(DbError::Invalid(
                "refresh interval must be at least 60 seconds".into(),
            ));
        }
        let sort_order =
            match (p.sort_order, p.parent_id) {
                (Some(s), _) => s,
                // Re-parented without an explicit position: append at the end.
                (None, Some(_)) if parent_id != current.parent_id => sqlx::query_scalar(
                    "SELECT COALESCE(MAX(sort_order), 0.0) + 1.0 FROM folders WHERE parent_id IS ?",
                )
                .bind(parent_id)
                .fetch_one(&self.pool)
                .await?,
                _ => current.sort_order,
            };
        sqlx::query(
            "UPDATE folders SET name = ?, parent_id = ?, icon = ?, color = ?, sort_order = ?,
                    collapsed = ?, default_view = ?, settings_json = ? WHERE id = ?",
        )
        .bind(name)
        .bind(parent_id)
        .bind(icon)
        .bind(color)
        .bind(sort_order)
        .bind(p.collapsed.unwrap_or(current.collapsed))
        .bind(default_view.map(ViewType::as_i64))
        .bind(serde_json::to_string(&settings)?)
        .bind(id)
        .execute(&self.pool)
        .await?;
        self.folder(id).await
    }

    pub async fn delete_folder(&self, id: i64, mode: DeleteMode) -> DbResult<()> {
        let folder = self.folder(id).await?;
        let mut tx = self.pool.begin().await?;
        match mode {
            DeleteMode::MoveChildrenUp => {
                sqlx::query("UPDATE folders SET parent_id = ? WHERE parent_id = ?")
                    .bind(folder.parent_id)
                    .bind(id)
                    .execute(&mut *tx)
                    .await?;
                sqlx::query("UPDATE feeds SET folder_id = ? WHERE folder_id = ?")
                    .bind(folder.parent_id)
                    .bind(id)
                    .execute(&mut *tx)
                    .await?;
                sqlx::query("UPDATE inboxes SET folder_id = ? WHERE folder_id = ?")
                    .bind(folder.parent_id)
                    .bind(id)
                    .execute(&mut *tx)
                    .await?;
            }
            DeleteMode::DeleteFeeds => {
                let ids: Vec<i64> = sqlx::query_scalar(
                    "WITH RECURSIVE sub(id) AS (
                         SELECT ?1 UNION ALL SELECT f.id FROM folders f JOIN sub ON f.parent_id = sub.id
                     ) SELECT id FROM feeds WHERE folder_id IN (SELECT id FROM sub)",
                )
                .bind(id)
                .fetch_all(&mut *tx)
                .await?;
                crate::feeds::unsubscribe_feeds(&mut tx, &ids).await?;
            }
        }
        // ON DELETE CASCADE removes remaining sub-folders.
        sqlx::query("DELETE FROM folders WHERE id = ?")
            .bind(id)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(())
    }

    /// Settings for `folder_id` with unset fields inherited from its ancestors
    /// (nearest ancestor wins).
    pub async fn effective_folder_settings(&self, folder_id: i64) -> DbResult<FolderSettings> {
        let chain: Vec<String> = sqlx::query_scalar(
            "WITH RECURSIVE up(id, parent_id, settings_json, depth) AS (
                 SELECT id, parent_id, settings_json, 0 FROM folders WHERE id = ?1
                 UNION ALL
                 SELECT f.id, f.parent_id, f.settings_json, up.depth + 1
                 FROM folders f JOIN up ON f.id = up.parent_id WHERE up.depth < 512
             ) SELECT settings_json FROM up ORDER BY depth",
        )
        .bind(folder_id)
        .fetch_all(&self.pool)
        .await?;
        let mut out = FolderSettings::default();
        for raw in chain {
            let s: FolderSettings = serde_json::from_str(&raw).unwrap_or_default();
            out.inherit_from(&s);
        }
        Ok(out)
    }

    /// Unread (visible) entry count per feed.
    pub async fn unread_counts(&self) -> DbResult<HashMap<i64, i64>> {
        let rows: Vec<(i64, i64)> = sqlx::query_as(
            "SELECT e.feed_id, COUNT(*) FROM entries e JOIN feeds f ON f.id = e.feed_id
             WHERE e.read_at IS NULL AND e.hidden = 0 AND f.unsubscribed_at IS NULL
             GROUP BY e.feed_id",
        )
        .fetch_all(&self.pool)
        .await?;
        Ok(rows.into_iter().collect())
    }

    /// The whole sidebar tree with unread counts rolled up through ancestors.
    pub async fn tree(&self) -> DbResult<Tree> {
        let folders = self.folders().await?;
        let feeds = self.feeds().await?;
        let counts = self.unread_counts().await?;
        Ok(build_tree(folders, feeds, &counts))
    }
}

/// Pure tree assembly; separated for unit testing.
pub fn build_tree(folders: Vec<Folder>, feeds: Vec<Feed>, counts: &HashMap<i64, i64>) -> Tree {
    let mut children: HashMap<Option<i64>, Vec<Folder>> = HashMap::new();
    for f in folders {
        children.entry(f.parent_id).or_default().push(f);
    }
    let mut feeds_by_folder: HashMap<Option<i64>, Vec<FeedWithCount>> = HashMap::new();
    for feed in feeds {
        let unread = counts.get(&feed.id).copied().unwrap_or(0);
        feeds_by_folder
            .entry(feed.folder_id)
            .or_default()
            .push(FeedWithCount { feed, unread });
    }
    // Feeds pointing at a folder that no longer exists fall back to the root.
    let known: std::collections::HashSet<i64> = children.values().flatten().map(|f| f.id).collect();
    let orphan_keys: Vec<Option<i64>> = feeds_by_folder
        .keys()
        .filter(|k| matches!(k, Some(id) if !known.contains(id)))
        .copied()
        .collect();
    for k in orphan_keys {
        let v = feeds_by_folder.remove(&k).unwrap_or_default();
        feeds_by_folder.entry(None).or_default().extend(v);
    }

    fn build(
        parent: Option<i64>,
        children: &mut HashMap<Option<i64>, Vec<Folder>>,
        feeds: &mut HashMap<Option<i64>, Vec<FeedWithCount>>,
        depth: usize,
    ) -> Vec<FolderNode> {
        // Depth guard: the DB prevents cycles, but never recurse unboundedly.
        if depth > 512 {
            return vec![];
        }
        let Some(list) = children.remove(&parent) else {
            return vec![];
        };
        list.into_iter()
            .map(|folder| {
                let kids = build(Some(folder.id), children, feeds, depth + 1);
                let own = feeds.remove(&Some(folder.id)).unwrap_or_default();
                let unread = own.iter().map(|f| f.unread).sum::<i64>()
                    + kids.iter().map(|k| k.unread).sum::<i64>();
                FolderNode {
                    folder,
                    unread,
                    children: kids,
                    feeds: own,
                }
            })
            .collect()
    }

    let top = build(None, &mut children, &mut feeds_by_folder, 0);
    let root_feeds = feeds_by_folder.remove(&None).unwrap_or_default();
    let total_unread = top.iter().map(|n| n.unread).sum::<i64>()
        + root_feeds.iter().map(|f| f.unread).sum::<i64>();
    Tree {
        folders: top,
        feeds: root_feeds,
        total_unread,
    }
}
