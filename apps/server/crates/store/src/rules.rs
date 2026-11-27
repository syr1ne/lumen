//! Rules (automatic actions) and smart folders, per user.
//!
//! Conditions, actions and smart folder queries are stored as JSON; their
//! types and validation live in `lumen-core::rules`, so this module checks
//! only what the data can tell: ownership of the scope's folder or feed,
//! per-account limits and the version for optimistic concurrency.

use chrono::{DateTime, Utc};

use crate::{Store, StoreError, StoreResult, expect_one};

/// Most rules one account can have.
pub const MAX_RULES: i64 = 200;
/// Most smart folders one account can have.
pub const MAX_SMART_FOLDERS: i64 = 50;

/// A stored rule.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct Rule {
    pub id: i64,
    pub name: String,
    pub enabled: bool,
    pub sort_order: f64,
    /// `new_entry`.
    pub trigger: String,
    /// Scope: a folder subtree, one feed, or (both `None`) everything.
    pub scope_folder_id: Option<i64>,
    pub scope_feed_id: Option<i64>,
    pub conditions: serde_json::Value,
    pub actions: serde_json::Value,
    pub created_at: DateTime<Utc>,
    /// Also the version for optimistic concurrency.
    pub updated_at: DateTime<Utc>,
}

/// A rule to create or replace.
#[derive(Debug, Clone)]
pub struct RuleInput {
    pub name: String,
    pub enabled: bool,
    /// `None`: last (create) or unchanged (update).
    pub sort_order: Option<f64>,
    pub trigger: String,
    pub scope_folder_id: Option<i64>,
    pub scope_feed_id: Option<i64>,
    pub conditions: serde_json::Value,
    pub actions: serde_json::Value,
    /// For updates: the `updated_at` the client edited. When the rule changed
    /// since, the update fails with [`StoreError::Stale`]. `None` overwrites.
    pub version: Option<DateTime<Utc>>,
}

/// A stored smart folder.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct SmartFolder {
    pub id: i64,
    pub name: String,
    /// The folder it is shown in, in the sidebar; `None` for the top level.
    pub parent_folder_id: Option<i64>,
    pub query: serde_json::Value,
    pub sort_order: f64,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// A smart folder to create or replace.
#[derive(Debug, Clone)]
pub struct SmartFolderInput {
    pub name: String,
    pub parent_folder_id: Option<i64>,
    pub query: serde_json::Value,
    pub sort_order: Option<f64>,
    /// As [`RuleInput::version`].
    pub version: Option<DateTime<Utc>>,
}

/// What a user's subscription to a feed looks like to a rule: their title,
/// the feed's addresses, the view and the folder chain.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct RuleSource {
    pub user_id: i64,
    pub feed_id: i64,
    pub title: String,
    pub feed_url: String,
    pub site_url: Option<String>,
    pub view_type: i16,
    /// The subscription's folder, then its parent, and so on to the top.
    pub folder_ids: Vec<i64>,
    /// Their names, in the same order.
    pub folder_names: Vec<String>,
}

const RULE_COLUMNS: &str = "id, name, enabled, sort_order, trigger, scope_folder_id,
    scope_feed_id, conditions, actions, created_at, updated_at";

const SMART_COLUMNS: &str = "id, name, parent_folder_id, query, sort_order, created_at, updated_at";

/// Subscriptions with their folder chains; `{filter}` is a condition on the
/// subscription `s` (bound parameters only).
fn rule_source_sql(filter: &str) -> String {
    format!(
        "WITH RECURSIVE chain (sub_id, id, parent_id, name, depth) AS (
             SELECT s.id, fo.id, fo.parent_id, fo.name, 0
             FROM subscriptions s JOIN folders fo ON fo.id = s.folder_id
             WHERE {filter}
             UNION ALL
             SELECT c.sub_id, p.id, p.parent_id, p.name, c.depth + 1
             FROM chain c JOIN folders p ON p.id = c.parent_id
             WHERE c.depth < 64)
         SELECT s.user_id, s.feed_id,
                COALESCE(NULLIF(s.custom_title, ''), NULLIF(f.title, ''), f.url) AS title,
                f.url AS feed_url, f.site_url, s.view_type,
                COALESCE(array_agg(c.id ORDER BY c.depth) FILTER (WHERE c.id IS NOT NULL),
                         '{{}}') AS folder_ids,
                COALESCE(array_agg(c.name ORDER BY c.depth) FILTER (WHERE c.id IS NOT NULL),
                         '{{}}') AS folder_names
         FROM subscriptions s JOIN feeds f ON f.id = s.feed_id
         LEFT JOIN chain c ON c.sub_id = s.id
         WHERE {filter}
         GROUP BY s.id, f.id"
    )
}

impl Store {
    /// The user's rules, in the order they run.
    pub async fn rules(&self, user_id: i64) -> StoreResult<Vec<Rule>> {
        Ok(sqlx::query_as(sql!(
            "SELECT {RULE_COLUMNS} FROM rules WHERE user_id = $1 ORDER BY sort_order, id"
        ))
        .bind(user_id)
        .fetch_all(&self.pool)
        .await?)
    }

    /// The user's enabled rules for new entries, in order.
    pub async fn enabled_rules(&self, user_id: i64) -> StoreResult<Vec<Rule>> {
        Ok(sqlx::query_as(sql!(
            "SELECT {RULE_COLUMNS} FROM rules
             WHERE user_id = $1 AND enabled AND trigger = 'new_entry'
             ORDER BY sort_order, id"
        ))
        .bind(user_id)
        .fetch_all(&self.pool)
        .await?)
    }

    pub async fn rule(&self, user_id: i64, id: i64) -> StoreResult<Rule> {
        Ok(sqlx::query_as(sql!(
            "SELECT {RULE_COLUMNS} FROM rules WHERE user_id = $1 AND id = $2"
        ))
        .bind(user_id)
        .bind(id)
        .fetch_one(&self.pool)
        .await?)
    }

    /// Subscribers of a feed who have at least one enabled rule (the only
    /// ones a refresh needs to evaluate).
    pub async fn rule_users_for_feed(&self, feed_id: i64) -> StoreResult<Vec<i64>> {
        Ok(sqlx::query_scalar(
            "SELECT s.user_id FROM subscriptions s
             WHERE s.feed_id = $1
               AND EXISTS (SELECT 1 FROM rules r
                           WHERE r.user_id = s.user_id AND r.enabled
                             AND r.trigger = 'new_entry')
             ORDER BY s.user_id",
        )
        .bind(feed_id)
        .fetch_all(&self.pool)
        .await?)
    }

    pub async fn create_rule(&self, user_id: i64, input: &RuleInput) -> StoreResult<Rule> {
        self.check_rule_scope(user_id, input).await?;
        let count: i64 = sqlx::query_scalar("SELECT count(*) FROM rules WHERE user_id = $1")
            .bind(user_id)
            .fetch_one(&self.pool)
            .await?;
        if count >= MAX_RULES {
            return Err(StoreError::Invalid(format!(
                "an account can have at most {MAX_RULES} rules"
            )));
        }
        Ok(sqlx::query_as(sql!(
            "INSERT INTO rules (user_id, name, enabled, sort_order, trigger, scope_folder_id,
                                scope_feed_id, conditions, actions)
             VALUES ($1, $2, $3,
                     COALESCE($4, (SELECT COALESCE(max(sort_order), 0) + 1 FROM rules
                                   WHERE user_id = $1)),
                     $5, $6, $7, $8, $9)
             RETURNING {RULE_COLUMNS}"
        ))
        .bind(user_id)
        .bind(input.name.trim())
        .bind(input.enabled)
        .bind(input.sort_order)
        .bind(&input.trigger)
        .bind(input.scope_folder_id)
        .bind(input.scope_feed_id)
        .bind(&input.conditions)
        .bind(&input.actions)
        .fetch_one(&self.pool)
        .await?)
    }

    /// Replaces a rule. With `version` set, fails with [`StoreError::Stale`]
    /// when the rule changed after that version.
    pub async fn update_rule(&self, user_id: i64, id: i64, input: &RuleInput) -> StoreResult<Rule> {
        // Someone else's rule is "not found" before its scope is checked.
        self.rule(user_id, id).await?;
        self.check_rule_scope(user_id, input).await?;
        let updated: Option<Rule> = sqlx::query_as(sql!(
            "UPDATE rules SET name = $3, enabled = $4, sort_order = COALESCE($5, sort_order),
                    trigger = $6, scope_folder_id = $7, scope_feed_id = $8, conditions = $9,
                    actions = $10,
                    -- Versions move forward even within one clock tick.
                    updated_at = GREATEST(now(), updated_at + interval '1 microsecond')
             WHERE user_id = $1 AND id = $2 AND ($11::TIMESTAMPTZ IS NULL OR updated_at = $11)
             RETURNING {RULE_COLUMNS}"
        ))
        .bind(user_id)
        .bind(id)
        .bind(input.name.trim())
        .bind(input.enabled)
        .bind(input.sort_order)
        .bind(&input.trigger)
        .bind(input.scope_folder_id)
        .bind(input.scope_feed_id)
        .bind(&input.conditions)
        .bind(&input.actions)
        .bind(input.version)
        .fetch_optional(&self.pool)
        .await?;
        match updated {
            Some(rule) => Ok(rule),
            None => {
                // Missing (or someone else's) is 404; present means stale.
                self.rule(user_id, id).await?;
                Err(StoreError::Stale(
                    "this rule was changed somewhere else since you opened it".into(),
                ))
            }
        }
    }

    pub async fn delete_rule(&self, user_id: i64, id: i64) -> StoreResult<()> {
        expect_one(
            sqlx::query("DELETE FROM rules WHERE user_id = $1 AND id = $2")
                .bind(user_id)
                .bind(id)
                .execute(&self.pool)
                .await?,
        )
    }

    /// Fails with `Invalid` unless the scope's folder is the user's and its
    /// feed is one they follow.
    async fn check_rule_scope(&self, user_id: i64, input: &RuleInput) -> StoreResult<()> {
        if input.scope_folder_id.is_some() && input.scope_feed_id.is_some() {
            return Err(StoreError::Invalid(
                "a rule's scope is a folder or a feed, not both".into(),
            ));
        }
        self.check_folder(user_id, input.scope_folder_id).await?;
        self.check_feed(user_id, input.scope_feed_id).await
    }

    /// Fails with `Invalid` unless `feed_id` is `None` or a feed the user
    /// follows.
    pub(crate) async fn check_feed(&self, user_id: i64, feed_id: Option<i64>) -> StoreResult<()> {
        let Some(feed_id) = feed_id else {
            return Ok(());
        };
        let found: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM subscriptions WHERE feed_id = $1 AND user_id = $2)",
        )
        .bind(feed_id)
        .bind(user_id)
        .fetch_one(&self.pool)
        .await?;
        if found {
            Ok(())
        } else {
            Err(StoreError::Invalid("unknown feed".into()))
        }
    }

    /// Rule contexts for the given users' subscriptions to one feed.
    pub async fn rule_sources_for_feed(
        &self,
        feed_id: i64,
        user_ids: &[i64],
    ) -> StoreResult<Vec<RuleSource>> {
        Ok(sqlx::query_as(sqlx::AssertSqlSafe(rule_source_sql(
            "s.feed_id = $1 AND s.user_id = ANY($2)",
        )))
        .bind(feed_id)
        .bind(user_ids)
        .fetch_all(&self.pool)
        .await?)
    }

    /// Rule contexts for all of a user's subscriptions.
    pub async fn rule_sources(&self, user_id: i64) -> StoreResult<Vec<RuleSource>> {
        Ok(
            sqlx::query_as(sqlx::AssertSqlSafe(rule_source_sql("s.user_id = $1")))
                .bind(user_id)
                .fetch_all(&self.pool)
                .await?,
        )
    }

    // ── Smart folders ───────────────────────────────────────────────────────

    /// The user's smart folders in sidebar order.
    pub async fn smart_folders(&self, user_id: i64) -> StoreResult<Vec<SmartFolder>> {
        Ok(sqlx::query_as(sql!(
            "SELECT {SMART_COLUMNS} FROM smart_folders WHERE user_id = $1
             ORDER BY sort_order, id"
        ))
        .bind(user_id)
        .fetch_all(&self.pool)
        .await?)
    }

    pub async fn smart_folder(&self, user_id: i64, id: i64) -> StoreResult<SmartFolder> {
        Ok(sqlx::query_as(sql!(
            "SELECT {SMART_COLUMNS} FROM smart_folders WHERE user_id = $1 AND id = $2"
        ))
        .bind(user_id)
        .bind(id)
        .fetch_one(&self.pool)
        .await?)
    }

    pub async fn create_smart_folder(
        &self,
        user_id: i64,
        input: &SmartFolderInput,
    ) -> StoreResult<SmartFolder> {
        self.check_folder(user_id, input.parent_folder_id).await?;
        let count: i64 =
            sqlx::query_scalar("SELECT count(*) FROM smart_folders WHERE user_id = $1")
                .bind(user_id)
                .fetch_one(&self.pool)
                .await?;
        if count >= MAX_SMART_FOLDERS {
            return Err(StoreError::Invalid(format!(
                "an account can have at most {MAX_SMART_FOLDERS} smart folders"
            )));
        }
        Ok(sqlx::query_as(sql!(
            "INSERT INTO smart_folders (user_id, name, parent_folder_id, query, sort_order)
             VALUES ($1, $2, $3, $4,
                     COALESCE($5, (SELECT COALESCE(max(sort_order), 0) + 1 FROM smart_folders
                                   WHERE user_id = $1)))
             RETURNING {SMART_COLUMNS}"
        ))
        .bind(user_id)
        .bind(input.name.trim())
        .bind(input.parent_folder_id)
        .bind(&input.query)
        .bind(input.sort_order)
        .fetch_one(&self.pool)
        .await?)
    }

    /// Replaces a smart folder; `version` works as for rules.
    pub async fn update_smart_folder(
        &self,
        user_id: i64,
        id: i64,
        input: &SmartFolderInput,
    ) -> StoreResult<SmartFolder> {
        self.smart_folder(user_id, id).await?;
        self.check_folder(user_id, input.parent_folder_id).await?;
        let updated: Option<SmartFolder> = sqlx::query_as(sql!(
            "UPDATE smart_folders SET name = $3, parent_folder_id = $4, query = $5,
                    sort_order = COALESCE($6, sort_order),
                    updated_at = GREATEST(now(), updated_at + interval '1 microsecond')
             WHERE user_id = $1 AND id = $2 AND ($7::TIMESTAMPTZ IS NULL OR updated_at = $7)
             RETURNING {SMART_COLUMNS}"
        ))
        .bind(user_id)
        .bind(id)
        .bind(input.name.trim())
        .bind(input.parent_folder_id)
        .bind(&input.query)
        .bind(input.sort_order)
        .bind(input.version)
        .fetch_optional(&self.pool)
        .await?;
        match updated {
            Some(folder) => Ok(folder),
            None => {
                self.smart_folder(user_id, id).await?;
                Err(StoreError::Stale(
                    "this smart folder was changed somewhere else since you opened it".into(),
                ))
            }
        }
    }

    pub async fn delete_smart_folder(&self, user_id: i64, id: i64) -> StoreResult<()> {
        expect_one(
            sqlx::query("DELETE FROM smart_folders WHERE user_id = $1 AND id = $2")
                .bind(user_id)
                .bind(id)
                .execute(&self.pool)
                .await?,
        )
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::{NewSubscription, test_support::user};

    fn input(name: &str) -> RuleInput {
        RuleInput {
            name: name.into(),
            enabled: true,
            sort_order: None,
            trigger: "new_entry".into(),
            scope_folder_id: None,
            scope_feed_id: None,
            conditions: json!({"any": []}),
            actions: json!([{"type": "mark_read"}]),
            version: None,
        }
    }

    #[sqlx::test(migrator = "crate::MIGRATOR")]
    async fn rule_crud_is_per_user_and_versioned(pool: sqlx::PgPool) {
        let store = Store::from_pool(pool);
        let a = user(&store, "a@example.com").await.id;
        let b = user(&store, "b@example.com").await.id;

        let first = store.create_rule(a, &input(" First ")).await.unwrap();
        assert_eq!(first.name, "First");
        let second = store.create_rule(a, &input("Second")).await.unwrap();
        assert!(second.sort_order > first.sort_order);
        assert_eq!(store.rules(a).await.unwrap().len(), 2);
        assert!(store.rules(b).await.unwrap().is_empty());

        // b can't read, change or delete a's rules.
        assert!(matches!(
            store.rule(b, first.id).await,
            Err(StoreError::NotFound)
        ));
        assert!(matches!(
            store.update_rule(b, first.id, &input("x")).await,
            Err(StoreError::NotFound)
        ));
        assert!(matches!(
            store.delete_rule(b, first.id).await,
            Err(StoreError::NotFound)
        ));

        // An update with the current version wins and moves the version on;
        // the old version is then stale.
        let mut change = input("Renamed");
        change.version = Some(first.updated_at);
        change.enabled = false;
        let renamed = store.update_rule(a, first.id, &change).await.unwrap();
        assert!(renamed.updated_at > first.updated_at);
        assert!(!renamed.enabled);
        assert!(matches!(
            store.update_rule(a, first.id, &change).await,
            Err(StoreError::Stale(_))
        ));
        // Without a version, it overwrites.
        change.version = None;
        store.update_rule(a, first.id, &change).await.unwrap();
        assert_eq!(store.enabled_rules(a).await.unwrap().len(), 1);

        store.delete_rule(a, first.id).await.unwrap();
        assert_eq!(store.rules(a).await.unwrap().len(), 1);
    }

    #[sqlx::test(migrator = "crate::MIGRATOR")]
    async fn rule_scope_must_be_the_users(pool: sqlx::PgPool) {
        let store = Store::from_pool(pool);
        let a = user(&store, "a@example.com").await.id;
        let b = user(&store, "b@example.com").await.id;
        let folder = store.create_folder(a, None, "Tech").await.unwrap();
        let child = store
            .create_folder(a, Some(folder.id), "Rust")
            .await
            .unwrap();
        let feed = store.upsert_feed("https://example.com/feed").await.unwrap();
        store
            .subscribe(
                a,
                feed.id,
                &NewSubscription {
                    folder_id: Some(child.id),
                    ..Default::default()
                },
            )
            .await
            .unwrap();

        let mut in_folder = input("x");
        in_folder.scope_folder_id = Some(folder.id);
        store.create_rule(a, &in_folder).await.unwrap();
        assert!(matches!(
            store.create_rule(b, &in_folder).await,
            Err(StoreError::Invalid(_))
        ));
        let mut on_feed = input("y");
        on_feed.scope_feed_id = Some(feed.id);
        store.create_rule(a, &on_feed).await.unwrap();
        assert!(matches!(
            store.create_rule(b, &on_feed).await,
            Err(StoreError::Invalid(_))
        ));

        // Only subscribers with enabled rules are returned for a feed.
        store
            .subscribe(b, feed.id, &NewSubscription::default())
            .await
            .unwrap();
        assert_eq!(store.rule_users_for_feed(feed.id).await.unwrap(), vec![a]);

        // The folder chain runs from the subscription's folder to the top.
        let sources = store.rule_sources_for_feed(feed.id, &[a, b]).await.unwrap();
        assert_eq!(sources.len(), 2);
        let mine = sources.iter().find(|s| s.user_id == a).unwrap();
        assert_eq!(mine.folder_ids, vec![child.id, folder.id]);
        assert_eq!(mine.folder_names, vec!["Rust", "Tech"]);
        let theirs = sources.iter().find(|s| s.user_id == b).unwrap();
        assert!(theirs.folder_ids.is_empty());
        assert_eq!(store.rule_sources(a).await.unwrap().len(), 1);
    }

    #[sqlx::test(migrator = "crate::MIGRATOR")]
    async fn smart_folder_crud(pool: sqlx::PgPool) {
        let store = Store::from_pool(pool);
        let a = user(&store, "a@example.com").await.id;
        let b = user(&store, "b@example.com").await.id;
        let folder = store.create_folder(a, None, "Tech").await.unwrap();
        let new = SmartFolderInput {
            name: "Unread Rust".into(),
            parent_folder_id: Some(folder.id),
            query: json!({"unread_only": true}),
            sort_order: None,
            version: None,
        };
        let created = store.create_smart_folder(a, &new).await.unwrap();
        assert_eq!(created.query["unread_only"], true);
        assert!(matches!(
            store.create_smart_folder(b, &new).await,
            Err(StoreError::Invalid(_))
        ));
        assert!(matches!(
            store.smart_folder(b, created.id).await,
            Err(StoreError::NotFound)
        ));

        let mut change = new.clone();
        change.name = "Renamed".into();
        change.version = Some(created.updated_at);
        let updated = store
            .update_smart_folder(a, created.id, &change)
            .await
            .unwrap();
        assert_eq!(updated.name, "Renamed");
        assert!(matches!(
            store.update_smart_folder(a, created.id, &change).await,
            Err(StoreError::Stale(_))
        ));

        // Deleting the sidebar folder moves the smart folder to the top.
        store.delete_folder(a, folder.id).await.unwrap();
        assert_eq!(
            store
                .smart_folder(a, created.id)
                .await
                .unwrap()
                .parent_folder_id,
            None
        );
        assert!(store.delete_smart_folder(b, created.id).await.is_err());
        store.delete_smart_folder(a, created.id).await.unwrap();
        assert!(store.smart_folders(a).await.unwrap().is_empty());
    }
}
