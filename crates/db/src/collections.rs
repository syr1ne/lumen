//! Inboxes, lists and smart folders.

pub use lumen_types::{
    FeedList, Inbox, InboxPatch, ListFeedsPatch, ListInput, NewInbox, SmartFolder,
    SmartFolderInput, SmartQuery, slugify, valid_handle,
};

use crate::{Db, DbError, DbResult, ViewType, now_ms};

/// A new random webhook secret (32 hex bytes).
pub fn new_secret() -> String {
    let mut b = [0u8; 24];
    getrandom::fill(&mut b).expect("the OS random number generator works");
    hex::encode(b)
}

#[derive(sqlx::FromRow)]
struct InboxRow {
    id: i64,
    handle: String,
    title: String,
    webhook_secret: String,
    view_type: i64,
    created_at: i64,
    unread: i64,
}

impl From<InboxRow> for Inbox {
    fn from(r: InboxRow) -> Self {
        Inbox {
            id: r.id,
            handle: r.handle,
            title: r.title,
            webhook_secret: r.webhook_secret,
            view_type: ViewType::from_i64(r.view_type),
            created_at: r.created_at,
            unread: r.unread,
        }
    }
}

const INBOX_SELECT: &str = "SELECT i.id, i.handle, i.title, i.webhook_secret, i.view_type, i.created_at,
    (SELECT COUNT(*) FROM entries e WHERE e.inbox_id = i.id AND e.read_at IS NULL AND e.hidden = 0) AS unread
    FROM inboxes i";

#[derive(sqlx::FromRow)]
struct ListRow {
    id: i64,
    title: String,
    description: Option<String>,
    image: Option<String>,
    view_type: i64,
    is_public: bool,
    slug: Option<String>,
    created_at: i64,
    unread: i64,
}

const LIST_SELECT: &str = "SELECT l.id, l.title, l.description, l.image, l.view_type, l.is_public, l.slug, l.created_at,
    (SELECT COUNT(*) FROM entries e JOIN list_feeds lf ON lf.feed_id = e.feed_id
       JOIN feeds f ON f.id = e.feed_id
     WHERE lf.list_id = l.id AND e.read_at IS NULL AND e.hidden = 0 AND f.unsubscribed_at IS NULL) AS unread
    FROM lists l";

#[derive(sqlx::FromRow)]
struct SmartRow {
    id: i64,
    name: String,
    icon: Option<String>,
    query: String,
    sort_order: f64,
    created_at: i64,
}

impl SmartRow {
    fn into_smart(self) -> SmartFolder {
        SmartFolder {
            id: self.id,
            name: self.name,
            icon: self.icon,
            query: serde_json::from_str(&self.query).unwrap_or_default(),
            sort_order: self.sort_order,
            created_at: self.created_at,
        }
    }
}

fn unique_violation(e: &sqlx::Error) -> bool {
    e.as_database_error()
        .is_some_and(|d| d.is_unique_violation())
}

impl Db {
    // ── Inboxes ─────────────────────────────────────────────────────────────

    pub async fn inboxes(&self) -> DbResult<Vec<Inbox>> {
        let rows: Vec<InboxRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "{INBOX_SELECT} ORDER BY i.title"
        )))
        .fetch_all(&self.pool)
        .await?;
        Ok(rows.into_iter().map(Inbox::from).collect())
    }

    pub async fn inbox(&self, id: i64) -> DbResult<Inbox> {
        let row: Option<InboxRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "{INBOX_SELECT} WHERE i.id = ?"
        )))
        .bind(id)
        .fetch_optional(&self.pool)
        .await?;
        row.map(Inbox::from).ok_or(DbError::NotFound)
    }

    pub async fn inbox_by_handle(&self, handle: &str) -> DbResult<Inbox> {
        let row: Option<InboxRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "{INBOX_SELECT} WHERE i.handle = ?"
        )))
        .bind(handle)
        .fetch_optional(&self.pool)
        .await?;
        row.map(Inbox::from).ok_or(DbError::NotFound)
    }

    pub async fn create_inbox(&self, n: &NewInbox) -> DbResult<Inbox> {
        let handle = n.handle.trim().to_string();
        if !valid_handle(&handle) {
            return Err(DbError::Invalid(
                "the handle needs 3–32 lowercase letters, digits, - or _".into(),
            ));
        }
        let title = if n.title.trim().is_empty() {
            handle.clone()
        } else {
            n.title.trim().to_string()
        };
        let r = sqlx::query_scalar::<_, i64>(
            "INSERT INTO inboxes (handle, title, webhook_secret, view_type, created_at)
             VALUES (?, ?, ?, ?, ?) RETURNING id",
        )
        .bind(&handle)
        .bind(&title)
        .bind(new_secret())
        .bind(n.view_type.as_i64())
        .bind(now_ms())
        .fetch_one(&self.pool)
        .await;
        match r {
            Ok(id) => self.inbox(id).await,
            Err(e) if unique_violation(&e) => Err(DbError::Conflict(format!(
                "an inbox called “{handle}” already exists"
            ))),
            Err(e) => Err(e.into()),
        }
    }

    pub async fn update_inbox(&self, id: i64, p: &InboxPatch) -> DbResult<Inbox> {
        self.inbox(id).await?;
        if let Some(t) = p.title.as_deref().map(str::trim).filter(|t| !t.is_empty()) {
            sqlx::query("UPDATE inboxes SET title = ? WHERE id = ?")
                .bind(t)
                .bind(id)
                .execute(&self.pool)
                .await?;
        }
        if let Some(v) = p.view_type {
            sqlx::query("UPDATE inboxes SET view_type = ? WHERE id = ?")
                .bind(v.as_i64())
                .bind(id)
                .execute(&self.pool)
                .await?;
        }
        self.inbox(id).await
    }

    pub async fn rotate_inbox_secret(&self, id: i64) -> DbResult<Inbox> {
        let n = sqlx::query("UPDATE inboxes SET webhook_secret = ? WHERE id = ?")
            .bind(new_secret())
            .bind(id)
            .execute(&self.pool)
            .await?
            .rows_affected();
        if n == 0 {
            return Err(DbError::NotFound);
        }
        self.inbox(id).await
    }

    /// Delete an inbox and its entries (starred ones included).
    pub async fn delete_inbox(&self, id: i64) -> DbResult<()> {
        let mut tx = self.pool.begin().await?;
        sqlx::query("DELETE FROM entries WHERE inbox_id = ?")
            .bind(id)
            .execute(&mut *tx)
            .await?;
        let n = sqlx::query("DELETE FROM inboxes WHERE id = ?")
            .bind(id)
            .execute(&mut *tx)
            .await?
            .rows_affected();
        tx.commit().await?;
        if n == 0 {
            return Err(DbError::NotFound);
        }
        Ok(())
    }

    /// Delete one entry. Only inbox entries can be deleted: feed entries
    /// would come back on the next refresh (hide them with a rule instead).
    pub async fn delete_inbox_entry(&self, id: i64) -> DbResult<()> {
        let inbox: Option<Option<i64>> =
            sqlx::query_scalar("SELECT inbox_id FROM entries WHERE id = ?")
                .bind(id)
                .fetch_optional(&self.pool)
                .await?;
        match inbox {
            None => Err(DbError::NotFound),
            Some(None) => Err(DbError::Invalid(
                "only inbox entries can be deleted; feed entries would come back on the next refresh".into(),
            )),
            Some(Some(_)) => {
                sqlx::query("DELETE FROM entries WHERE id = ?").bind(id).execute(&self.pool).await?;
                Ok(())
            }
        }
    }

    // ── Lists ───────────────────────────────────────────────────────────────

    async fn list_feed_ids(&self, id: i64) -> DbResult<Vec<i64>> {
        Ok(sqlx::query_scalar(
            "SELECT feed_id FROM list_feeds WHERE list_id = ? ORDER BY sort_order, feed_id",
        )
        .bind(id)
        .fetch_all(&self.pool)
        .await?)
    }

    async fn list_from_row(&self, r: ListRow) -> DbResult<FeedList> {
        Ok(FeedList {
            feed_ids: self.list_feed_ids(r.id).await?,
            id: r.id,
            title: r.title,
            description: r.description,
            image: r.image,
            view_type: ViewType::from_i64(r.view_type),
            is_public: r.is_public,
            slug: r.slug,
            created_at: r.created_at,
            unread: r.unread,
        })
    }

    pub async fn lists(&self) -> DbResult<Vec<FeedList>> {
        let rows: Vec<ListRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "{LIST_SELECT} ORDER BY l.title"
        )))
        .fetch_all(&self.pool)
        .await?;
        let mut out = Vec::with_capacity(rows.len());
        for r in rows {
            out.push(self.list_from_row(r).await?);
        }
        Ok(out)
    }

    pub async fn list(&self, id: i64) -> DbResult<FeedList> {
        let row: Option<ListRow> =
            sqlx::query_as(sqlx::AssertSqlSafe(format!("{LIST_SELECT} WHERE l.id = ?")))
                .bind(id)
                .fetch_optional(&self.pool)
                .await?;
        self.list_from_row(row.ok_or(DbError::NotFound)?).await
    }

    /// A public list by its slug (private lists are "not found").
    pub async fn public_list(&self, slug: &str) -> DbResult<FeedList> {
        let row: Option<ListRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "{LIST_SELECT} WHERE l.slug = ? AND l.is_public = 1"
        )))
        .bind(slug)
        .fetch_optional(&self.pool)
        .await?;
        self.list_from_row(row.ok_or(DbError::NotFound)?).await
    }

    async fn write_list_feeds(&self, id: i64, feed_ids: &[i64]) -> DbResult<()> {
        let mut tx = self.pool.begin().await?;
        sqlx::query("DELETE FROM list_feeds WHERE list_id = ?")
            .bind(id)
            .execute(&mut *tx)
            .await?;
        for (i, f) in feed_ids.iter().enumerate() {
            sqlx::query(
                "INSERT OR IGNORE INTO list_feeds (list_id, feed_id, sort_order) VALUES (?, ?, ?)",
            )
            .bind(id)
            .bind(f)
            .bind(i as f64)
            .execute(&mut *tx)
            .await?;
        }
        tx.commit().await?;
        Ok(())
    }

    fn list_slug(l: &ListInput) -> Option<String> {
        let s = l
            .slug
            .as_deref()
            .map(slugify)
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| slugify(&l.title));
        (!s.is_empty()).then_some(s)
    }

    pub async fn create_list(&self, l: &ListInput) -> DbResult<FeedList> {
        if l.title.trim().is_empty() {
            return Err(DbError::Invalid("a list needs a title".into()));
        }
        let r = sqlx::query_scalar::<_, i64>(
            "INSERT INTO lists (title, description, image, view_type, is_public, slug, created_at)
             VALUES (?, ?, ?, ?, ?, ?, ?) RETURNING id",
        )
        .bind(l.title.trim())
        .bind(l.description.as_deref().filter(|d| !d.trim().is_empty()))
        .bind(l.image.as_deref().filter(|d| !d.trim().is_empty()))
        .bind(l.view_type.as_i64())
        .bind(l.is_public)
        .bind(Self::list_slug(l))
        .bind(now_ms())
        .fetch_one(&self.pool)
        .await;
        let id = match r {
            Ok(id) => id,
            Err(e) if unique_violation(&e) => {
                return Err(DbError::Conflict(
                    "another list already uses that public address".into(),
                ));
            }
            Err(e) => return Err(e.into()),
        };
        self.write_list_feeds(id, &l.feed_ids).await?;
        self.list(id).await
    }

    pub async fn update_list(&self, id: i64, l: &ListInput) -> DbResult<FeedList> {
        self.list(id).await?;
        if l.title.trim().is_empty() {
            return Err(DbError::Invalid("a list needs a title".into()));
        }
        let r = sqlx::query(
            "UPDATE lists SET title = ?, description = ?, image = ?, view_type = ?, is_public = ?, slug = ?
             WHERE id = ?",
        )
        .bind(l.title.trim())
        .bind(l.description.as_deref().filter(|d| !d.trim().is_empty()))
        .bind(l.image.as_deref().filter(|d| !d.trim().is_empty()))
        .bind(l.view_type.as_i64())
        .bind(l.is_public)
        .bind(Self::list_slug(l))
        .bind(id)
        .execute(&self.pool)
        .await;
        match r {
            Ok(_) => {}
            Err(e) if unique_violation(&e) => {
                return Err(DbError::Conflict(
                    "another list already uses that public address".into(),
                ));
            }
            Err(e) => return Err(e.into()),
        }
        self.write_list_feeds(id, &l.feed_ids).await?;
        self.list(id).await
    }

    pub async fn patch_list_feeds(&self, id: i64, p: &ListFeedsPatch) -> DbResult<FeedList> {
        let mut ids = self.list_feed_ids(id).await?;
        self.list(id).await?;
        ids.retain(|f| !p.remove.contains(f));
        for f in &p.add {
            if !ids.contains(f) {
                ids.push(*f);
            }
        }
        self.write_list_feeds(id, &ids).await?;
        self.list(id).await
    }

    pub async fn delete_list(&self, id: i64) -> DbResult<()> {
        let n = sqlx::query("DELETE FROM lists WHERE id = ?")
            .bind(id)
            .execute(&self.pool)
            .await?
            .rows_affected();
        if n == 0 {
            return Err(DbError::NotFound);
        }
        Ok(())
    }

    // ── Smart folders ───────────────────────────────────────────────────────

    pub async fn smart_folders(&self) -> DbResult<Vec<SmartFolder>> {
        let rows: Vec<SmartRow> = sqlx::query_as(
            "SELECT id, name, icon, query, sort_order, created_at FROM smart_folders ORDER BY sort_order, name",
        )
        .fetch_all(&self.pool)
        .await?;
        Ok(rows.into_iter().map(SmartRow::into_smart).collect())
    }

    pub async fn smart_folder(&self, id: i64) -> DbResult<SmartFolder> {
        let row: Option<SmartRow> = sqlx::query_as(
            "SELECT id, name, icon, query, sort_order, created_at FROM smart_folders WHERE id = ?",
        )
        .bind(id)
        .fetch_optional(&self.pool)
        .await?;
        row.map(SmartRow::into_smart).ok_or(DbError::NotFound)
    }

    pub async fn create_smart_folder(&self, s: &SmartFolderInput) -> DbResult<SmartFolder> {
        if s.name.trim().is_empty() {
            return Err(DbError::Invalid("a smart folder needs a name".into()));
        }
        let id: i64 = sqlx::query_scalar(
            "INSERT INTO smart_folders (name, icon, query, sort_order, created_at)
             VALUES (?, ?, ?, (SELECT COALESCE(MAX(sort_order), 0.0) + 1.0 FROM smart_folders), ?) RETURNING id",
        )
        .bind(s.name.trim())
        .bind(s.icon.clone().flatten())
        .bind(serde_json::to_string(&s.query)?)
        .bind(now_ms())
        .fetch_one(&self.pool)
        .await?;
        self.smart_folder(id).await
    }

    pub async fn update_smart_folder(
        &self,
        id: i64,
        s: &SmartFolderInput,
    ) -> DbResult<SmartFolder> {
        let cur = self.smart_folder(id).await?;
        if s.name.trim().is_empty() {
            return Err(DbError::Invalid("a smart folder needs a name".into()));
        }
        sqlx::query("UPDATE smart_folders SET name = ?, icon = ?, query = ? WHERE id = ?")
            .bind(s.name.trim())
            .bind(match &s.icon {
                Some(i) => i.clone(),
                None => cur.icon,
            })
            .bind(serde_json::to_string(&s.query)?)
            .bind(id)
            .execute(&self.pool)
            .await?;
        self.smart_folder(id).await
    }

    pub async fn delete_smart_folder(&self, id: i64) -> DbResult<()> {
        let n = sqlx::query("DELETE FROM smart_folders WHERE id = ?")
            .bind(id)
            .execute(&self.pool)
            .await?
            .rows_affected();
        if n == 0 {
            return Err(DbError::NotFound);
        }
        Ok(())
    }
}
