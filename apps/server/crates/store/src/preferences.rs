//! A user's UI preferences: one JSON document per account, shared by their
//! devices, with a version for optimistic concurrency. The API layer bounds
//! the document; the store only moves JSON.

use chrono::{DateTime, Utc};
use serde_json::{Map, Value};

use crate::{Store, StoreError, StoreResult};

/// The stored document. `version` is 0 (and `prefs` empty) until the first
/// save.
#[derive(Debug, Clone, PartialEq)]
pub struct Preferences {
    pub prefs: Map<String, Value>,
    pub version: i64,
    pub updated_at: Option<DateTime<Utc>>,
}

type Row = (Value, i64, DateTime<Utc>);

fn from_row((prefs, version, updated_at): Row) -> Preferences {
    Preferences {
        prefs: match prefs {
            Value::Object(map) => map,
            _ => Map::new(),
        },
        version,
        updated_at: Some(updated_at),
    }
}

impl Store {
    /// The user's preferences; an empty document at version 0 when they
    /// never saved any.
    pub async fn preferences(&self, user_id: i64) -> StoreResult<Preferences> {
        let row: Option<Row> = sqlx::query_as(
            "SELECT prefs, version, updated_at FROM user_preferences WHERE user_id = $1",
        )
        .bind(user_id)
        .fetch_optional(&self.pool)
        .await?;
        Ok(row.map(from_row).unwrap_or(Preferences {
            prefs: Map::new(),
            version: 0,
            updated_at: None,
        }))
    }

    /// Replaces the user's preferences. With `expected` set, the save only
    /// happens while the stored version is still that one (0 = never saved),
    /// and fails with [`StoreError::Stale`] otherwise; `None` overwrites.
    /// Saving the same document again changes nothing (the version stays).
    pub async fn put_preferences(
        &self,
        user_id: i64,
        prefs: &Map<String, Value>,
        expected: Option<i64>,
    ) -> StoreResult<Preferences> {
        let current = self.preferences(user_id).await?;
        if expected.is_some_and(|v| v != current.version) {
            return Err(stale());
        }
        if current.version > 0 && current.prefs == *prefs {
            return Ok(current);
        }
        let doc = Value::Object(prefs.clone());
        // The version check is repeated in the statement, so a save that
        // raced in after the read above still makes this one stale.
        let row: Option<Row> = if current.version == 0 {
            sqlx::query_as(
                "INSERT INTO user_preferences (user_id, prefs) VALUES ($1, $2)
                 ON CONFLICT (user_id) DO UPDATE
                     SET prefs = EXCLUDED.prefs,
                         version = user_preferences.version + 1,
                         updated_at = now()
                     WHERE $3::BIGINT IS NULL
                 RETURNING prefs, version, updated_at",
            )
            .bind(user_id)
            .bind(&doc)
            .bind(expected)
            .fetch_optional(&self.pool)
            .await?
        } else {
            sqlx::query_as(
                "UPDATE user_preferences
                    SET prefs = $2, version = version + 1, updated_at = now()
                  WHERE user_id = $1 AND ($3::BIGINT IS NULL OR version = $3)
                 RETURNING prefs, version, updated_at",
            )
            .bind(user_id)
            .bind(&doc)
            .bind(expected)
            .fetch_optional(&self.pool)
            .await?
        };
        row.map(from_row).ok_or_else(stale)
    }
}

fn stale() -> StoreError {
    StoreError::Stale("your preferences were changed on another device; load them again".into())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::test_support::user;

    fn doc(v: Value) -> Map<String, Value> {
        v.as_object().unwrap().clone()
    }

    #[sqlx::test(migrator = "crate::MIGRATOR")]
    async fn versioned_and_per_user(pool: sqlx::PgPool) {
        let store = Store::from_pool(pool);
        let a = user(&store, "a@example.com").await;
        let b = user(&store, "b@example.com").await;

        let empty = store.preferences(a.id).await.unwrap();
        assert_eq!((empty.version, empty.prefs.len()), (0, 0));

        let first = store
            .put_preferences(a.id, &doc(json!({"accent": "blue"})), Some(0))
            .await
            .unwrap();
        assert_eq!(first.version, 1);
        // Another user's document is untouched.
        assert_eq!(store.preferences(b.id).await.unwrap().version, 0);

        // Saving from version 0 again is stale now.
        assert!(matches!(
            store
                .put_preferences(a.id, &doc(json!({"accent": "red"})), Some(0))
                .await,
            Err(StoreError::Stale(_))
        ));
        let second = store
            .put_preferences(a.id, &doc(json!({"accent": "red"})), Some(1))
            .await
            .unwrap();
        assert_eq!(second.version, 2);
        assert!(matches!(
            store
                .put_preferences(a.id, &doc(json!({"accent": "green"})), Some(1))
                .await,
            Err(StoreError::Stale(_))
        ));
        // The same document again keeps its version.
        let same = store
            .put_preferences(a.id, &doc(json!({"accent": "red"})), Some(2))
            .await
            .unwrap();
        assert_eq!(same.version, 2);
        // Without a version, it overwrites.
        let forced = store
            .put_preferences(a.id, &doc(json!({"accent": "gray"})), None)
            .await
            .unwrap();
        assert_eq!(forced.version, 3);
        assert_eq!(
            store.preferences(a.id).await.unwrap().prefs["accent"],
            json!("gray")
        );
    }
}
