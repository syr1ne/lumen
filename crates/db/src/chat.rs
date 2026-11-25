//! Chat sessions, messages and attached files.

pub use lumen_types::{
    ChatContext, ChatMessage, ChatPart, ChatRole, ChatSession, MessageStatus, SessionKind,
    UploadedFile, Usage,
};

use crate::{Db, DbError, DbResult, now_ms};

fn enum_str<T: serde::Serialize>(v: &T) -> String {
    serde_json::to_value(v)
        .ok()
        .and_then(|v| v.as_str().map(String::from))
        .unwrap_or_default()
}

fn enum_from<T: serde::de::DeserializeOwned + Default>(s: &str) -> T {
    serde_json::from_value(serde_json::Value::String(s.to_string())).unwrap_or_default()
}

#[derive(sqlx::FromRow)]
struct SessionRow {
    id: i64,
    title: String,
    kind: String,
    task_id: Option<i64>,
    unread: bool,
    created_at: i64,
    updated_at: i64,
}

impl From<SessionRow> for ChatSession {
    fn from(r: SessionRow) -> Self {
        ChatSession {
            id: r.id,
            title: r.title,
            kind: enum_from(&r.kind),
            task_id: r.task_id,
            unread: r.unread,
            created_at: r.created_at,
            updated_at: r.updated_at,
        }
    }
}

#[derive(sqlx::FromRow)]
struct MessageRow {
    id: i64,
    session_id: i64,
    role: String,
    parts_json: String,
    context_json: String,
    status: String,
    error: Option<String>,
    model: Option<String>,
    provider: Option<String>,
    usage_json: Option<String>,
    duration_ms: Option<i64>,
    raw_json: Option<String>,
    created_at: i64,
}

impl From<MessageRow> for ChatMessage {
    fn from(r: MessageRow) -> Self {
        ChatMessage {
            id: r.id,
            session_id: r.session_id,
            role: if r.role == "assistant" {
                ChatRole::Assistant
            } else {
                ChatRole::User
            },
            parts: serde_json::from_str(&r.parts_json).unwrap_or_default(),
            context: serde_json::from_str(&r.context_json).unwrap_or_default(),
            html: String::new(),
            status: enum_from(&r.status),
            error: r.error,
            model: r.model,
            provider: r.provider,
            usage: r.usage_json.and_then(|u| serde_json::from_str(&u).ok()),
            duration_ms: r.duration_ms,
            created_at: r.created_at,
        }
    }
}

const SESSION_COLS: &str = "id, title, kind, task_id, unread, created_at, updated_at";
const MESSAGE_COLS: &str = "id, session_id, role, parts_json, context_json, status, error, model,
    provider, usage_json, duration_ms, raw_json, created_at";

/// A message as stored, with the provider-native blocks for replay.
pub struct StoredMessage {
    pub message: ChatMessage,
    pub raw: Option<serde_json::Value>,
}

/// Fields of an assistant message that change while it is written.
pub struct MessageUpdate<'a> {
    pub parts: &'a [ChatPart],
    pub status: MessageStatus,
    pub error: Option<&'a str>,
    pub model: Option<&'a str>,
    pub provider: Option<&'a str>,
    pub usage: Option<Usage>,
    pub duration_ms: Option<i64>,
    pub raw: Option<&'a serde_json::Value>,
}

impl Db {
    pub async fn chat_sessions(&self, uid: i64, limit: i64) -> DbResult<Vec<ChatSession>> {
        let rows: Vec<SessionRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "SELECT {SESSION_COLS} FROM chat_sessions WHERE user_id = ? ORDER BY updated_at DESC, id DESC LIMIT ?"
        )))
        .bind(uid)
        .bind(limit)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows.into_iter().map(Into::into).collect())
    }

    pub async fn chat_session(&self, id: i64) -> DbResult<ChatSession> {
        let row: Option<SessionRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "SELECT {SESSION_COLS} FROM chat_sessions WHERE id = ?"
        )))
        .bind(id)
        .fetch_optional(&self.pool)
        .await?;
        row.map(Into::into).ok_or(DbError::NotFound)
    }

    pub async fn create_chat_session(
        &self,
        uid: i64,
        title: &str,
        kind: SessionKind,
        task_id: Option<i64>,
    ) -> DbResult<ChatSession> {
        let now = now_ms();
        let id: i64 = sqlx::query_scalar(
            "INSERT INTO chat_sessions (user_id, title, kind, task_id, unread, created_at, updated_at)
             VALUES (?, ?, ?, ?, 0, ?, ?) RETURNING id",
        )
        .bind(uid)
        .bind(title.trim())
        .bind(enum_str(&kind))
        .bind(task_id)
        .bind(now)
        .bind(now)
        .fetch_one(&self.pool)
        .await?;
        self.chat_session(id).await
    }

    pub async fn update_chat_session(
        &self,
        id: i64,
        title: Option<&str>,
        unread: Option<bool>,
    ) -> DbResult<ChatSession> {
        self.chat_session(id).await?;
        if let Some(t) = title {
            sqlx::query("UPDATE chat_sessions SET title = ? WHERE id = ?")
                .bind(t.trim())
                .bind(id)
                .execute(&self.pool)
                .await?;
        }
        if let Some(u) = unread {
            sqlx::query("UPDATE chat_sessions SET unread = ? WHERE id = ?")
                .bind(u)
                .bind(id)
                .execute(&self.pool)
                .await?;
        }
        self.chat_session(id).await
    }

    pub async fn touch_chat_session(&self, id: i64) -> DbResult<()> {
        sqlx::query("UPDATE chat_sessions SET updated_at = ? WHERE id = ?")
            .bind(now_ms())
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    pub async fn delete_chat_session(&self, id: i64) -> DbResult<()> {
        let n = sqlx::query("DELETE FROM chat_sessions WHERE id = ?")
            .bind(id)
            .execute(&self.pool)
            .await?
            .rows_affected();
        if n == 0 {
            return Err(DbError::NotFound);
        }
        Ok(())
    }

    pub async fn chat_messages(&self, session_id: i64) -> DbResult<Vec<StoredMessage>> {
        let rows: Vec<MessageRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "SELECT {MESSAGE_COLS} FROM chat_messages WHERE session_id = ? ORDER BY id"
        )))
        .bind(session_id)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows
            .into_iter()
            .map(|mut r| {
                let raw = r
                    .raw_json
                    .take()
                    .and_then(|s| serde_json::from_str(&s).ok());
                StoredMessage {
                    message: r.into(),
                    raw,
                }
            })
            .collect())
    }

    pub async fn chat_message(&self, id: i64) -> DbResult<ChatMessage> {
        let row: Option<MessageRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "SELECT {MESSAGE_COLS} FROM chat_messages WHERE id = ?"
        )))
        .bind(id)
        .fetch_optional(&self.pool)
        .await?;
        row.map(Into::into).ok_or(DbError::NotFound)
    }

    pub async fn insert_chat_message(
        &self,
        session_id: i64,
        role: ChatRole,
        parts: &[ChatPart],
        context: &ChatContext,
        status: MessageStatus,
    ) -> DbResult<ChatMessage> {
        let id: i64 = sqlx::query_scalar(
            "INSERT INTO chat_messages (session_id, role, parts_json, context_json, status, created_at)
             VALUES (?, ?, ?, ?, ?, ?) RETURNING id",
        )
        .bind(session_id)
        .bind(match role {
            ChatRole::User => "user",
            ChatRole::Assistant => "assistant",
        })
        .bind(serde_json::to_string(parts)?)
        .bind(serde_json::to_string(context)?)
        .bind(enum_str(&status))
        .bind(now_ms())
        .fetch_one(&self.pool)
        .await?;
        self.touch_chat_session(session_id).await?;
        self.chat_message(id).await
    }

    pub async fn update_chat_message(&self, id: i64, u: &MessageUpdate<'_>) -> DbResult<()> {
        sqlx::query(
            "UPDATE chat_messages SET parts_json = ?, status = ?, error = ?, model = ?, provider = ?,
                usage_json = ?, duration_ms = ?, raw_json = COALESCE(?, raw_json) WHERE id = ?",
        )
        .bind(serde_json::to_string(u.parts)?)
        .bind(enum_str(&u.status))
        .bind(u.error)
        .bind(u.model)
        .bind(u.provider)
        .bind(u.usage.map(|x| serde_json::to_string(&x)).transpose()?)
        .bind(u.duration_ms)
        .bind(u.raw.map(serde_json::to_string).transpose()?)
        .bind(id)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Delete a message and everything after it in its session (edit, retry).
    pub async fn delete_chat_messages_from(&self, session_id: i64, id: i64) -> DbResult<()> {
        sqlx::query("DELETE FROM chat_messages WHERE session_id = ? AND id >= ?")
            .bind(session_id)
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// Messages left "streaming" by a server that stopped.
    pub async fn interrupt_streaming_messages(&self) -> DbResult<u64> {
        Ok(sqlx::query(
            "UPDATE chat_messages SET status = 'error', error = 'interrupted' WHERE status = 'streaming'",
        )
        .execute(&self.pool)
        .await?
        .rows_affected())
    }

    // ── Files ──────────────────────────────────────────────────────────────

    pub async fn insert_chat_file(
        &self,
        uid: i64,
        id: &str,
        name: &str,
        mime: &str,
        data: &[u8],
    ) -> DbResult<UploadedFile> {
        sqlx::query(
            "INSERT INTO chat_files (user_id, id, name, mime, size, data, created_at) VALUES (?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(uid)
        .bind(id)
        .bind(name)
        .bind(mime)
        .bind(data.len() as i64)
        .bind(data)
        .bind(now_ms())
        .execute(&self.pool)
        .await?;
        Ok(UploadedFile {
            id: id.to_string(),
            name: name.to_string(),
            mime: mime.to_string(),
            size: data.len() as u64,
        })
    }

    pub async fn chat_file(&self, uid: i64, id: &str) -> DbResult<(UploadedFile, Vec<u8>)> {
        let row: Option<(String, String, i64, Vec<u8>)> = sqlx::query_as(
            "SELECT name, mime, size, data FROM chat_files WHERE id = ? AND user_id = ?",
        )
        .bind(id)
        .bind(uid)
        .fetch_optional(&self.pool)
        .await?;
        let (name, mime, size, data) = row.ok_or(DbError::NotFound)?;
        Ok((
            UploadedFile {
                id: id.to_string(),
                name,
                mime,
                size: size as u64,
            },
            data,
        ))
    }
}
