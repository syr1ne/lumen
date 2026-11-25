//! Highlights and notes on entries.

pub use lumen_types::{HIGHLIGHT_COLORS, Highlight, HighlightInput, HighlightPatch};

use crate::{Db, DbError, DbResult, now_ms};

const COLS: &str = "id, entry_id, text, prefix, suffix, note, color, created_at, updated_at";

#[derive(sqlx::FromRow)]
struct Row {
    id: i64,
    entry_id: i64,
    text: String,
    prefix: String,
    suffix: String,
    note: String,
    color: String,
    created_at: i64,
    updated_at: i64,
}

impl From<Row> for Highlight {
    fn from(r: Row) -> Self {
        Highlight {
            id: r.id,
            entry_id: r.entry_id,
            text: r.text,
            prefix: r.prefix,
            suffix: r.suffix,
            note: r.note,
            color: r.color,
            created_at: r.created_at,
            updated_at: r.updated_at,
        }
    }
}

fn color(c: &str) -> &str {
    if HIGHLIGHT_COLORS.contains(&c) {
        c
    } else {
        "yellow"
    }
}

impl Db {
    pub async fn highlights(&self, entry_id: i64) -> DbResult<Vec<Highlight>> {
        let rows: Vec<Row> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "SELECT {COLS} FROM highlights WHERE entry_id = ? ORDER BY id"
        )))
        .bind(entry_id)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows.into_iter().map(Into::into).collect())
    }

    pub async fn highlight(&self, id: i64) -> DbResult<Highlight> {
        let row: Option<Row> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "SELECT {COLS} FROM highlights WHERE id = ?"
        )))
        .bind(id)
        .fetch_optional(&self.pool)
        .await?;
        row.map(Into::into).ok_or(DbError::NotFound)
    }

    pub async fn create_highlight(&self, entry_id: i64, h: &HighlightInput) -> DbResult<Highlight> {
        let text = h.text.trim();
        if text.is_empty() || text.chars().count() > 5000 {
            return Err(DbError::Invalid(
                "select up to 5,000 characters to highlight".into(),
            ));
        }
        let now = now_ms();
        let id: i64 = sqlx::query_scalar(
            "INSERT INTO highlights (user_id, entry_id, text, prefix, suffix, note, color, created_at, updated_at)
             VALUES ((SELECT user_id FROM entries WHERE id = ?1), ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8) RETURNING id",
        )
        .bind(entry_id)
        .bind(text)
        .bind(h.prefix.chars().rev().take(64).collect::<Vec<_>>().into_iter().rev().collect::<String>())
        .bind(h.suffix.chars().take(64).collect::<String>())
        .bind(h.note.trim())
        .bind(color(&h.color))
        .bind(now)
        .bind(now)
        .fetch_one(&self.pool)
        .await?;
        self.highlight(id).await
    }

    pub async fn update_highlight(&self, id: i64, p: &HighlightPatch) -> DbResult<Highlight> {
        let cur = self.highlight(id).await?;
        sqlx::query("UPDATE highlights SET note = ?, color = ?, updated_at = ? WHERE id = ?")
            .bind(p.note.as_deref().map(str::trim).unwrap_or(&cur.note))
            .bind(color(p.color.as_deref().unwrap_or(&cur.color)))
            .bind(now_ms())
            .bind(id)
            .execute(&self.pool)
            .await?;
        self.highlight(id).await
    }

    pub async fn delete_highlight(&self, id: i64) -> DbResult<()> {
        let n = sqlx::query("DELETE FROM highlights WHERE id = ?")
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
