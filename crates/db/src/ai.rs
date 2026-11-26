//! AI providers, cached summaries and translations, and token use.

pub use lumen_types::{
    AiProvider, AiProviderInput, AiSettings, AiSummary, EntryTranslation, HeaderPair, ProviderKind,
    TranslateFields,
};

use sqlx::{QueryBuilder, Sqlite};

use crate::{
    Db, DbError, DbResult,
    channels::SecretChange,
    entries::SearchScope,
    now_ms,
    settings::{SettingsGroup, UserSettings},
};

impl SettingsGroup for AiSettings {
    const KEY: &'static str = "ai";
}
impl UserSettings for AiSettings {}

#[derive(sqlx::FromRow)]
struct ProviderRow {
    id: i64,
    kind: String,
    name: String,
    base_url: Option<String>,
    headers_json: String,
    has_key: bool,
    last_error: Option<String>,
    created_at: i64,
}

impl ProviderRow {
    fn into_provider(self) -> Option<AiProvider> {
        Some(AiProvider {
            id: self.id,
            kind: serde_json::from_value(serde_json::Value::String(self.kind)).ok()?,
            name: self.name,
            base_url: self.base_url,
            headers: serde_json::from_str(&self.headers_json).unwrap_or_default(),
            has_key: self.has_key,
            last_error: self.last_error,
            created_at: self.created_at,
        })
    }
}

const PROVIDER_SELECT: &str = "SELECT id, kind, name, base_url, headers_json,
    key_enc IS NOT NULL AS has_key, last_error, created_at FROM ai_providers";

fn clean_headers(h: &[HeaderPair]) -> Vec<HeaderPair> {
    h.iter()
        .filter(|p| !p.name.trim().is_empty())
        .map(|p| HeaderPair {
            name: p.name.trim().to_string(),
            value: p.value.trim().to_string(),
        })
        .collect()
}

fn base_url(p: &AiProviderInput) -> Option<String> {
    p.base_url
        .as_deref()
        .map(str::trim)
        .filter(|u| !u.is_empty())
        .map(|u| u.trim_end_matches('/').to_string())
}

/// A stored summary with the hash of the text it was made from.
pub struct CachedSummary {
    pub summary: AiSummary,
    pub content_hash: String,
}

pub struct CachedTranslation {
    pub translation: EntryTranslation,
    pub content_hash: String,
}

impl Db {
    pub async fn ai_providers(&self, uid: i64) -> DbResult<Vec<AiProvider>> {
        let rows: Vec<ProviderRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "{PROVIDER_SELECT} WHERE user_id = ? ORDER BY id"
        )))
        .bind(uid)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows
            .into_iter()
            .filter_map(ProviderRow::into_provider)
            .collect())
    }

    pub async fn ai_provider(&self, id: i64) -> DbResult<AiProvider> {
        let row: Option<ProviderRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "{PROVIDER_SELECT} WHERE id = ?"
        )))
        .bind(id)
        .fetch_optional(&self.pool)
        .await?;
        row.and_then(ProviderRow::into_provider)
            .ok_or(DbError::NotFound)
    }

    pub async fn ai_provider_key(&self, id: i64) -> DbResult<Option<Vec<u8>>> {
        Ok(
            sqlx::query_scalar("SELECT key_enc FROM ai_providers WHERE id = ?")
                .bind(id)
                .fetch_optional(&self.pool)
                .await?
                .flatten(),
        )
    }

    pub async fn create_ai_provider(
        &self,
        uid: i64,
        p: &AiProviderInput,
        key: Option<Vec<u8>>,
    ) -> DbResult<AiProvider> {
        let id: i64 = sqlx::query_scalar(
            "INSERT INTO ai_providers (user_id, kind, name, base_url, headers_json, key_enc, created_at)
             VALUES (?, ?, ?, ?, ?, ?, ?) RETURNING id",
        )
        .bind(uid)
        .bind(p.kind.as_str())
        .bind(p.name.trim())
        .bind(base_url(p))
        .bind(serde_json::to_string(&clean_headers(&p.headers))?)
        .bind(key)
        .bind(now_ms())
        .fetch_one(&self.pool)
        .await?;
        self.ai_provider(id).await
    }

    pub async fn update_ai_provider(
        &self,
        id: i64,
        p: &AiProviderInput,
        key: SecretChange,
    ) -> DbResult<AiProvider> {
        self.ai_provider(id).await?;
        sqlx::query(
            "UPDATE ai_providers SET kind = ?, name = ?, base_url = ?, headers_json = ?, last_error = NULL
             WHERE id = ?",
        )
        .bind(p.kind.as_str())
        .bind(p.name.trim())
        .bind(base_url(p))
        .bind(serde_json::to_string(&clean_headers(&p.headers))?)
        .bind(id)
        .execute(&self.pool)
        .await?;
        match key {
            SecretChange::Keep => {}
            SecretChange::Set(b) => {
                sqlx::query("UPDATE ai_providers SET key_enc = ? WHERE id = ?")
                    .bind(b)
                    .bind(id)
                    .execute(&self.pool)
                    .await?;
            }
            SecretChange::Clear => {
                sqlx::query("UPDATE ai_providers SET key_enc = NULL WHERE id = ?")
                    .bind(id)
                    .execute(&self.pool)
                    .await?;
            }
        }
        self.ai_provider(id).await
    }

    pub async fn delete_ai_provider(&self, id: i64) -> DbResult<()> {
        let n = sqlx::query("DELETE FROM ai_providers WHERE id = ?")
            .bind(id)
            .execute(&self.pool)
            .await?
            .rows_affected();
        if n == 0 {
            return Err(DbError::NotFound);
        }
        Ok(())
    }

    pub async fn record_ai_provider_error(&self, id: i64, error: Option<&str>) -> DbResult<()> {
        sqlx::query("UPDATE ai_providers SET last_error = ? WHERE id = ?")
            .bind(error)
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    // ── Summaries ──────────────────────────────────────────────────────────

    pub async fn ai_summary(
        &self,
        entry_id: i64,
        language: &str,
    ) -> DbResult<Option<CachedSummary>> {
        let row: Option<(String, String, String, i64)> = sqlx::query_as(
            "SELECT content_hash, html, model, created_at FROM ai_summaries
             WHERE entry_id = ? AND language = ?",
        )
        .bind(entry_id)
        .bind(language)
        .fetch_optional(&self.pool)
        .await?;
        Ok(
            row.map(|(content_hash, html, model, created_at)| CachedSummary {
                summary: AiSummary {
                    entry_id,
                    language: language.to_string(),
                    html,
                    model,
                    created_at,
                },
                content_hash,
            }),
        )
    }

    pub async fn save_ai_summary(&self, s: &AiSummary, content_hash: &str) -> DbResult<()> {
        sqlx::query(
            "INSERT INTO ai_summaries (entry_id, language, content_hash, html, model, created_at)
             VALUES (?, ?, ?, ?, ?, ?)
             ON CONFLICT(entry_id, language) DO UPDATE SET content_hash = excluded.content_hash,
                html = excluded.html, model = excluded.model, created_at = excluded.created_at",
        )
        .bind(s.entry_id)
        .bind(&s.language)
        .bind(content_hash)
        .bind(&s.html)
        .bind(&s.model)
        .bind(s.created_at)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// The newest summary of an entry in any language (for integrations).
    pub async fn any_ai_summary(&self, entry_id: i64) -> DbResult<Option<String>> {
        Ok(sqlx::query_scalar(
            "SELECT html FROM ai_summaries WHERE entry_id = ? ORDER BY created_at DESC LIMIT 1",
        )
        .bind(entry_id)
        .fetch_optional(&self.pool)
        .await?)
    }

    // ── Translations ───────────────────────────────────────────────────────

    pub async fn ai_translation(
        &self,
        entry_id: i64,
        language: &str,
        fields: TranslateFields,
    ) -> DbResult<Option<CachedTranslation>> {
        #[allow(clippy::type_complexity)]
        let row: Option<(
            String,
            Option<String>,
            Option<String>,
            Option<String>,
            Option<String>,
            bool,
        )> = sqlx::query_as(
                "SELECT content_hash, title, description, content, bilingual, same_language FROM ai_translations
                 WHERE entry_id = ? AND language = ? AND fields = ?",
            )
            .bind(entry_id)
            .bind(language)
            .bind(fields_str(fields))
            .fetch_optional(&self.pool)
            .await?;
        Ok(row.map(
            |(content_hash, title, description, content, bilingual, same_language)| {
                CachedTranslation {
                    translation: EntryTranslation {
                        entry_id,
                        language: language.to_string(),
                        title,
                        description,
                        content,
                        bilingual,
                        same_language,
                    },
                    content_hash,
                }
            },
        ))
    }

    pub async fn save_ai_translation(
        &self,
        t: &EntryTranslation,
        fields: TranslateFields,
        content_hash: &str,
    ) -> DbResult<()> {
        sqlx::query(
            "INSERT INTO ai_translations (entry_id, language, fields, content_hash, title, description,
                content, bilingual, same_language, created_at) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
             ON CONFLICT(entry_id, language, fields) DO UPDATE SET content_hash = excluded.content_hash,
                title = excluded.title, description = excluded.description, content = excluded.content,
                bilingual = excluded.bilingual, same_language = excluded.same_language, created_at = excluded.created_at",
        )
        .bind(t.entry_id)
        .bind(&t.language)
        .bind(fields_str(fields))
        .bind(content_hash)
        .bind(&t.title)
        .bind(&t.description)
        .bind(&t.content)
        .bind(&t.bilingual)
        .bind(t.same_language)
        .bind(now_ms())
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Drop every cached translation (the output language changed).
    pub async fn clear_ai_translations(&self, uid: i64) -> DbResult<()> {
        sqlx::query(
            "DELETE FROM ai_translations WHERE entry_id IN (SELECT id FROM entries WHERE user_id = ?)",
        )
            .bind(uid)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    // ── Language and usage ─────────────────────────────────────────────────

    /// Store a summary's text on the entry (it is part of the search index).
    pub async fn set_entry_ai_summary(&self, entry_id: i64, text: &str) -> DbResult<()> {
        sqlx::query("UPDATE entries SET ai_summary = ? WHERE id = ?")
            .bind(text)
            .bind(entry_id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    pub async fn set_entry_language(&self, entry_id: i64, language: Option<&str>) -> DbResult<()> {
        sqlx::query("UPDATE entries SET language = ? WHERE id = ?")
            .bind(language)
            .bind(entry_id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    pub async fn entry_language(&self, entry_id: i64) -> DbResult<Option<String>> {
        Ok(
            sqlx::query_scalar("SELECT language FROM entries WHERE id = ?")
                .bind(entry_id)
                .fetch_optional(&self.pool)
                .await?
                .flatten(),
        )
    }

    pub async fn record_ai_usage(
        &self,
        uid: Option<i64>,
        provider: &str,
        model: &str,
        task: &str,
        input_tokens: u64,
        output_tokens: u64,
    ) -> DbResult<()> {
        sqlx::query(
            "INSERT INTO ai_usage (user_id, at, provider, model, task, input_tokens, output_tokens)
             VALUES (?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(uid)
        .bind(now_ms())
        .bind(provider)
        .bind(model)
        .bind(task)
        .bind(input_tokens as i64)
        .bind(output_tokens as i64)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Token use per (provider, model, task) since `since` (ms).
    pub async fn ai_usage(&self, uid: i64, since: i64) -> DbResult<Vec<lumen_types::UsageRow>> {
        let rows: Vec<(String, String, String, i64, i64, i64)> = sqlx::query_as(
            "SELECT provider, model, task, COUNT(*), SUM(input_tokens), SUM(output_tokens)
             FROM ai_usage WHERE user_id = ? AND at >= ? GROUP BY provider, model, task
             ORDER BY SUM(input_tokens) + SUM(output_tokens) DESC",
        )
        .bind(uid)
        .bind(since)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows
            .into_iter()
            .map(
                |(provider, model, task, requests, input_tokens, output_tokens)| {
                    lumen_types::UsageRow {
                        provider,
                        model,
                        task,
                        requests,
                        input_tokens,
                        output_tokens,
                    }
                },
            )
            .collect())
    }
}

fn fields_str(f: TranslateFields) -> &'static str {
    match f {
        TranslateFields::Summary => "summary",
        TranslateFields::Content => "content",
    }
}

// ── Embeddings ──────────────────────────────────────────────────────────────

/// Little-endian f32 bytes.
pub fn vector_bytes(v: &[f32]) -> Vec<u8> {
    v.iter().flat_map(|x| x.to_le_bytes()).collect()
}

pub fn vector_from(b: &[u8]) -> Vec<f32> {
    let (chunks, _) = b.as_chunks::<4>();
    chunks.iter().map(|c| f32::from_le_bytes(*c)).collect()
}

/// Text to embed for an entry.
pub struct EmbedCandidate {
    pub id: i64,
    pub title: Option<String>,
    pub description: Option<String>,
    pub content: Option<String>,
}

impl Db {
    /// Newest entries without an embedding for `model`.
    pub async fn entries_to_embed(
        &self,
        uid: i64,
        model: &str,
        limit: i64,
    ) -> DbResult<Vec<EmbedCandidate>> {
        type Row = (i64, Option<String>, Option<String>, Option<String>);
        let rows: Vec<Row> = sqlx::query_as(
            "SELECT e.id, e.title, e.description, COALESCE(e.content_readable, e.content_html)
             FROM entries e LEFT JOIN entry_embeddings v ON v.entry_id = e.id AND v.model = ?
             WHERE v.entry_id IS NULL AND e.hidden = 0 AND e.user_id = ?
             ORDER BY e.id DESC LIMIT ?",
        )
        .bind(model)
        .bind(uid)
        .bind(limit)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows
            .into_iter()
            .map(|(id, title, description, content)| EmbedCandidate {
                id,
                title,
                description,
                content,
            })
            .collect())
    }

    pub async fn save_embeddings(&self, model: &str, rows: &[(i64, Vec<f32>)]) -> DbResult<()> {
        let mut tx = self.pool.begin().await?;
        let now = now_ms();
        for (id, v) in rows {
            sqlx::query(
                "INSERT INTO entry_embeddings (entry_id, model, dim, vector, created_at) VALUES (?, ?, ?, ?, ?)
                 ON CONFLICT(entry_id) DO UPDATE SET model = excluded.model, dim = excluded.dim,
                    vector = excluded.vector, created_at = excluded.created_at",
            )
            .bind(id)
            .bind(model)
            .bind(v.len() as i64)
            .bind(vector_bytes(v))
            .bind(now)
            .execute(&mut *tx)
            .await?;
        }
        tx.commit().await?;
        Ok(())
    }

    pub async fn entry_embedding(&self, id: i64, model: &str) -> DbResult<Option<Vec<f32>>> {
        let b: Option<Vec<u8>> = sqlx::query_scalar(
            "SELECT vector FROM entry_embeddings WHERE entry_id = ? AND model = ?",
        )
        .bind(id)
        .bind(model)
        .fetch_optional(&self.pool)
        .await?;
        Ok(b.map(|b| vector_from(&b)))
    }

    /// A page of (entry id, vector) for `model` within `scope`, by entry id
    /// after `after`.
    pub async fn embeddings_page(
        &self,
        uid: i64,
        model: &str,
        scope: &SearchScope,
        after: i64,
        limit: i64,
    ) -> DbResult<Vec<(i64, Vec<u8>)>> {
        let mut qb: QueryBuilder<Sqlite> = QueryBuilder::new(format!(
            "SELECT v.entry_id, v.vector FROM entry_embeddings v JOIN entries e ON e.id = v.entry_id {}
             WHERE v.model = ",
            scope.joins()
        ));
        qb.push_bind(model.to_owned())
            .push(" AND e.hidden = 0 AND e.user_id = ")
            .push_bind(uid)
            .push(" AND v.entry_id > ")
            .push_bind(after);
        if !self.push_search_scope(&mut qb, uid, scope).await? {
            return Ok(vec![]);
        }
        qb.push(" ORDER BY v.entry_id LIMIT ").push_bind(limit);
        Ok(qb.build_query_as().fetch_all(&self.pool).await?)
    }

    /// (indexed for `model`, all visible entries).
    pub async fn embedding_counts(&self, uid: i64, model: &str) -> DbResult<(i64, i64)> {
        let indexed: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM entry_embeddings v JOIN entries e ON e.id = v.entry_id
             WHERE v.model = ? AND e.user_id = ?",
        )
        .bind(model)
        .bind(uid)
        .fetch_one(&self.pool)
        .await?;
        let total: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM entries WHERE hidden = 0 AND user_id = ?")
                .bind(uid)
                .fetch_one(&self.pool)
                .await?;
        Ok((indexed, total))
    }

    pub async fn clear_embeddings(&self, uid: i64) -> DbResult<()> {
        sqlx::query("DELETE FROM entry_embeddings WHERE entry_id IN (SELECT id FROM entries WHERE user_id = ?)")
            .bind(uid)
            .execute(&self.pool)
            .await?;
        Ok(())
    }
}
