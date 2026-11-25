//! Integration settings (one row per built-in service) and custom
//! integrations. Secret values arrive already encrypted.

pub use lumen_types::{CustomIntegration, CustomIntegrationInput, CustomKind, CustomTemplate};

use crate::{Db, DbError, DbResult, now_ms};

/// A stored built-in integration: config JSON object and sealed secrets.
#[derive(Debug, Clone, Default, sqlx::FromRow)]
pub struct IntegrationRow {
    pub kind: String,
    pub enabled: bool,
    pub config_json: String,
    pub secrets_enc: Option<Vec<u8>>,
}

#[derive(sqlx::FromRow)]
struct CustomRow {
    id: i64,
    name: String,
    icon: Option<String>,
    kind: String,
    template_json: String,
    enabled: bool,
    created_at: i64,
}

impl CustomRow {
    fn into_custom(self) -> CustomIntegration {
        CustomIntegration {
            id: self.id,
            name: self.name,
            icon: self.icon,
            kind: if self.kind == "url_scheme" {
                CustomKind::UrlScheme
            } else {
                CustomKind::Http
            },
            template: serde_json::from_str(&self.template_json).unwrap_or_default(),
            enabled: self.enabled,
            created_at: self.created_at,
        }
    }
}

fn kind_str(k: CustomKind) -> &'static str {
    match k {
        CustomKind::Http => "http",
        CustomKind::UrlScheme => "url_scheme",
    }
}

impl Db {
    pub async fn integration_rows(&self, uid: i64) -> DbResult<Vec<IntegrationRow>> {
        Ok(sqlx::query_as(
            "SELECT kind, enabled, config_json, secrets_enc FROM integrations WHERE user_id = ?",
        )
        .bind(uid)
        .fetch_all(&self.pool)
        .await?)
    }

    pub async fn integration_row(&self, uid: i64, kind: &str) -> DbResult<Option<IntegrationRow>> {
        Ok(sqlx::query_as(
            "SELECT kind, enabled, config_json, secrets_enc FROM integrations WHERE user_id = ? AND kind = ?",
        )
        .bind(uid)
        .bind(kind)
        .fetch_optional(&self.pool)
        .await?)
    }

    pub async fn save_integration_row(&self, uid: i64, row: &IntegrationRow) -> DbResult<()> {
        sqlx::query(
            "INSERT INTO integrations (user_id, kind, enabled, config_json, secrets_enc, updated_at) VALUES (?, ?, ?, ?, ?, ?)
             ON CONFLICT(user_id, kind) DO UPDATE SET enabled = excluded.enabled, config_json = excluded.config_json,
                secrets_enc = excluded.secrets_enc, updated_at = excluded.updated_at",
        )
        .bind(uid)
        .bind(&row.kind)
        .bind(row.enabled)
        .bind(&row.config_json)
        .bind(&row.secrets_enc)
        .bind(now_ms())
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn custom_integrations(&self, uid: i64) -> DbResult<Vec<CustomIntegration>> {
        let rows: Vec<CustomRow> = sqlx::query_as(
            "SELECT id, name, icon, kind, template_json, enabled, created_at FROM custom_integrations
             WHERE user_id = ? ORDER BY name",
        )
        .bind(uid)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows.into_iter().map(CustomRow::into_custom).collect())
    }

    pub async fn custom_integration(&self, id: i64) -> DbResult<CustomIntegration> {
        let row: Option<CustomRow> = sqlx::query_as(
            "SELECT id, name, icon, kind, template_json, enabled, created_at FROM custom_integrations WHERE id = ?",
        )
        .bind(id)
        .fetch_optional(&self.pool)
        .await?;
        row.map(CustomRow::into_custom).ok_or(DbError::NotFound)
    }

    pub async fn create_custom_integration(
        &self,
        uid: i64,
        c: &CustomIntegrationInput,
    ) -> DbResult<CustomIntegration> {
        let id: i64 = sqlx::query_scalar(
            "INSERT INTO custom_integrations (user_id, name, icon, kind, template_json, enabled, created_at)
             VALUES (?, ?, ?, ?, ?, ?, ?) RETURNING id",
        )
        .bind(uid)
        .bind(c.name.trim())
        .bind(&c.icon)
        .bind(kind_str(c.kind))
        .bind(serde_json::to_string(&c.template)?)
        .bind(c.enabled)
        .bind(now_ms())
        .fetch_one(&self.pool)
        .await?;
        self.custom_integration(id).await
    }

    pub async fn update_custom_integration(
        &self,
        id: i64,
        c: &CustomIntegrationInput,
    ) -> DbResult<CustomIntegration> {
        self.custom_integration(id).await?;
        sqlx::query("UPDATE custom_integrations SET name = ?, icon = ?, kind = ?, template_json = ?, enabled = ? WHERE id = ?")
            .bind(c.name.trim())
            .bind(&c.icon)
            .bind(kind_str(c.kind))
            .bind(serde_json::to_string(&c.template)?)
            .bind(c.enabled)
            .bind(id)
            .execute(&self.pool)
            .await?;
        self.custom_integration(id).await
    }

    pub async fn delete_custom_integration(&self, id: i64) -> DbResult<()> {
        let n = sqlx::query("DELETE FROM custom_integrations WHERE id = ?")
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
