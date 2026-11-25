//! Rules ("actions") and in-app notifications.

pub use lumen_types::{
    Conditions, Notification, Operation, Rule, RuleInput, RuleScope, RuleTrigger,
};

use crate::{Db, DbError, DbResult, now_ms};

#[derive(sqlx::FromRow)]
struct RuleRow {
    id: i64,
    name: String,
    enabled: bool,
    sort_order: f64,
    trigger: String,
    scope_json: String,
    conditions_json: String,
    operations_json: String,
    created_at: i64,
    updated_at: i64,
}

impl RuleRow {
    fn into_rule(self) -> DbResult<Rule> {
        Ok(Rule {
            id: self.id,
            name: self.name,
            enabled: self.enabled,
            sort_order: self.sort_order,
            trigger: serde_json::from_value(serde_json::Value::String(self.trigger))
                .unwrap_or_default(),
            // Old rows used `{"kind":"all"}` and `{"op":"and","items":[]}`.
            scope: serde_json::from_str(&self.scope_json).unwrap_or_default(),
            conditions: serde_json::from_str(&self.conditions_json).unwrap_or_default(),
            operations: serde_json::from_str(&self.operations_json)?,
            created_at: self.created_at,
            updated_at: self.updated_at,
        })
    }
}

fn trigger_str(t: RuleTrigger) -> String {
    serde_json::to_value(t)
        .ok()
        .and_then(|v| v.as_str().map(String::from))
        .unwrap_or_else(|| "new_entry".into())
}

const RULE_COLS: &str = "id, name, enabled, sort_order, trigger, scope_json, conditions_json,
    operations_json, created_at, updated_at";

impl Db {
    pub async fn rules(&self, uid: i64) -> DbResult<Vec<Rule>> {
        let rows: Vec<RuleRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "SELECT {RULE_COLS} FROM actions WHERE user_id = ? ORDER BY sort_order, id"
        )))
        .bind(uid)
        .fetch_all(&self.pool)
        .await?;
        rows.into_iter().map(RuleRow::into_rule).collect()
    }

    pub async fn rule(&self, id: i64) -> DbResult<Rule> {
        let row: Option<RuleRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "SELECT {RULE_COLS} FROM actions WHERE id = ?"
        )))
        .bind(id)
        .fetch_optional(&self.pool)
        .await?;
        row.ok_or(DbError::NotFound)?.into_rule()
    }

    pub async fn create_rule(&self, uid: i64, r: &RuleInput) -> DbResult<Rule> {
        let now = now_ms();
        let sort =
            match r.sort_order {
                Some(s) => s,
                None => sqlx::query_scalar::<_, f64>(
                    "SELECT COALESCE(MAX(sort_order), 0.0) + 1.0 FROM actions WHERE user_id = ?",
                )
                .bind(uid)
                .fetch_one(&self.pool)
                .await?,
            };
        let id: i64 = sqlx::query_scalar(
            "INSERT INTO actions (user_id, name, enabled, sort_order, trigger, scope_json, conditions_json,
                operations_json, created_at, updated_at)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?) RETURNING id",
        )
        .bind(uid)
        .bind(r.name.trim())
        .bind(r.enabled)
        .bind(sort)
        .bind(trigger_str(r.trigger))
        .bind(serde_json::to_string(&r.scope)?)
        .bind(serde_json::to_string(&r.conditions)?)
        .bind(serde_json::to_string(&r.operations)?)
        .bind(now)
        .bind(now)
        .fetch_one(&self.pool)
        .await?;
        self.rule(id).await
    }

    /// Replace a rule. With `updated_at` set, refuses (Conflict) when the rule
    /// was changed after that version.
    pub async fn update_rule(&self, id: i64, r: &RuleInput) -> DbResult<Rule> {
        let current = self.rule(id).await?;
        if let Some(v) = r.updated_at
            && v != current.updated_at
        {
            return Err(DbError::Conflict(
                "this rule was changed somewhere else since you opened it".into(),
            ));
        }
        // Versions must move forward even within the same millisecond.
        let now = now_ms().max(current.updated_at + 1);
        sqlx::query(
            "UPDATE actions SET name = ?, enabled = ?, sort_order = ?, trigger = ?, scope_json = ?,
                conditions_json = ?, operations_json = ?, updated_at = ? WHERE id = ?",
        )
        .bind(r.name.trim())
        .bind(r.enabled)
        .bind(r.sort_order.unwrap_or(current.sort_order))
        .bind(trigger_str(r.trigger))
        .bind(serde_json::to_string(&r.scope)?)
        .bind(serde_json::to_string(&r.conditions)?)
        .bind(serde_json::to_string(&r.operations)?)
        .bind(now)
        .bind(id)
        .execute(&self.pool)
        .await?;
        self.rule(id).await
    }

    pub async fn delete_rule(&self, id: i64) -> DbResult<()> {
        let n = sqlx::query("DELETE FROM actions WHERE id = ?")
            .bind(id)
            .execute(&self.pool)
            .await?
            .rows_affected();
        if n == 0 {
            return Err(DbError::NotFound);
        }
        Ok(())
    }

    /// Apply the effects of rules to stored entries in one transaction.
    pub async fn apply_rule_effects(&self, fx: &[(i64, EntryEffects)]) -> DbResult<()> {
        if fx.is_empty() {
            return Ok(());
        }
        let now = now_ms();
        let mut tx = self.pool.begin().await?;
        for (id, e) in fx {
            if e.mark_read {
                sqlx::query("UPDATE entries SET read_at = COALESCE(read_at, ?) WHERE id = ?")
                    .bind(now)
                    .bind(id)
                    .execute(&mut *tx)
                    .await?;
            }
            if e.star {
                sqlx::query("UPDATE entries SET starred_at = COALESCE(starred_at, ?) WHERE id = ?")
                    .bind(now)
                    .bind(id)
                    .execute(&mut *tx)
                    .await?;
            }
            if e.read_later {
                sqlx::query(
                    "UPDATE entries SET read_later_at = COALESCE(read_later_at, ?) WHERE id = ?",
                )
                .bind(now)
                .bind(id)
                .execute(&mut *tx)
                .await?;
            }
            if e.hide {
                sqlx::query("UPDATE entries SET hidden = 1 WHERE id = ?")
                    .bind(id)
                    .execute(&mut *tx)
                    .await?;
            }
            if let Some(mode) = &e.open_mode {
                sqlx::query("UPDATE entries SET open_mode = ? WHERE id = ?")
                    .bind(mode)
                    .bind(id)
                    .execute(&mut *tx)
                    .await?;
            }
        }
        tx.commit().await?;
        Ok(())
    }

    // ── Notifications ───────────────────────────────────────────────────────

    pub async fn add_notification(
        &self,
        uid: Option<i64>,
        entry_id: Option<i64>,
        title: &str,
        body: Option<&str>,
    ) -> DbResult<Notification> {
        let n: Notification = sqlx::query_as(
            "INSERT INTO notifications (user_id, entry_id, title, body, channel, created_at)
             VALUES (?, ?, ?, ?, 'app', ?) RETURNING id, entry_id, title, body, read_at, created_at",
        )
        .bind(uid)
        .bind(entry_id)
        .bind(title)
        .bind(body)
        .bind(now_ms())
        .fetch_one(&self.pool)
        .await?;
        // Keep the table small.
        sqlx::query(
            "DELETE FROM notifications WHERE user_id IS ?1 AND id NOT IN
                (SELECT id FROM notifications WHERE user_id IS ?1 ORDER BY id DESC LIMIT 500)",
        )
        .bind(uid)
        .execute(&self.pool)
        .await?;
        Ok(n)
    }

    pub async fn notifications(&self, uid: i64, limit: i64) -> DbResult<Vec<Notification>> {
        Ok(sqlx::query_as(
            "SELECT id, entry_id, title, body, read_at, created_at FROM notifications
             WHERE user_id = ? ORDER BY id DESC LIMIT ?",
        )
        .bind(uid)
        .bind(limit.clamp(1, 500))
        .fetch_all(&self.pool)
        .await?)
    }

    pub async fn mark_notifications_read(&self, uid: i64) -> DbResult<u64> {
        Ok(sqlx::query(
            "UPDATE notifications SET read_at = ? WHERE read_at IS NULL AND user_id = ?",
        )
        .bind(now_ms())
        .bind(uid)
        .execute(&self.pool)
        .await?
        .rows_affected())
    }
}

/// State changes a rule makes to an entry.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EntryEffects {
    pub mark_read: bool,
    pub star: bool,
    pub read_later: bool,
    pub hide: bool,
    pub open_mode: Option<String>,
}

impl EntryEffects {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}
