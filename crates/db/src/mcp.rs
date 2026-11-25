//! MCP servers (header values arrive already encrypted) and scheduled AI tasks.

pub use lumen_types::{
    AiTaskDef, AiTaskInput, McpServer, McpServerInput, McpTool, McpTransport, TaskSchedule,
    TaskStatus,
};

use crate::{Db, DbError, DbResult, now_ms};

#[derive(sqlx::FromRow)]
struct McpRow {
    id: i64,
    name: String,
    transport: String,
    url: String,
    enabled: bool,
    header_names: String,
    tools_json: String,
    resource_count: i64,
    prompt_count: i64,
    last_error: Option<String>,
    last_used_at: Option<i64>,
    connected_at: Option<i64>,
    signed_in: bool,
    created_at: i64,
}

impl From<McpRow> for McpServer {
    fn from(r: McpRow) -> Self {
        McpServer {
            id: r.id,
            name: r.name,
            transport: serde_json::from_value(serde_json::Value::String(r.transport))
                .unwrap_or_default(),
            url: r.url,
            enabled: r.enabled,
            header_names: serde_json::from_str(&r.header_names).unwrap_or_default(),
            tools: serde_json::from_str(&r.tools_json).unwrap_or_default(),
            resource_count: r.resource_count as u32,
            prompt_count: r.prompt_count as u32,
            last_error: r.last_error,
            last_used_at: r.last_used_at,
            connected_at: r.connected_at,
            signed_in: r.signed_in,
            created_at: r.created_at,
        }
    }
}

const MCP_COLS: &str =
    "id, name, transport, url, enabled, header_names, tools_json, resource_count,
    prompt_count, last_error, last_used_at, connected_at,
    oauth_token_enc IS NOT NULL AS signed_in, created_at";

fn transport_str(t: McpTransport) -> &'static str {
    match t {
        McpTransport::StreamableHttp => "streamable-http",
        McpTransport::Sse => "sse",
    }
}

#[derive(sqlx::FromRow)]
struct TaskRow {
    id: i64,
    name: String,
    prompt: String,
    schedule_json: String,
    tz_offset_min: i64,
    status: String,
    channel_ids_json: String,
    next_run_at: Option<i64>,
    last_run_at: Option<i64>,
    last_error: Option<String>,
    session_id: Option<i64>,
    created_at: i64,
}

impl TaskRow {
    fn into_task(self) -> Option<AiTaskDef> {
        Some(AiTaskDef {
            id: self.id,
            name: self.name,
            prompt: self.prompt,
            schedule: serde_json::from_str(&self.schedule_json).ok()?,
            tz_offset_min: self.tz_offset_min as i32,
            status: serde_json::from_value(serde_json::Value::String(self.status))
                .unwrap_or_default(),
            channel_ids: serde_json::from_str(&self.channel_ids_json).unwrap_or_default(),
            next_run_at: self.next_run_at,
            last_run_at: self.last_run_at,
            last_error: self.last_error,
            session_id: self.session_id,
            created_at: self.created_at,
        })
    }
}

const TASK_COLS: &str = "id, name, prompt, schedule_json, tz_offset_min, status, channel_ids_json,
    next_run_at, last_run_at, last_error, session_id, created_at";

fn status_str(s: TaskStatus) -> &'static str {
    match s {
        TaskStatus::Scheduled => "scheduled",
        TaskStatus::Paused => "paused",
        TaskStatus::Completed => "completed",
    }
}

impl Db {
    pub async fn mcp_servers(&self, uid: i64) -> DbResult<Vec<McpServer>> {
        let rows: Vec<McpRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "SELECT {MCP_COLS} FROM mcp_servers WHERE user_id = ? ORDER BY id"
        )))
        .bind(uid)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows.into_iter().map(Into::into).collect())
    }

    pub async fn mcp_server(&self, id: i64) -> DbResult<McpServer> {
        let row: Option<McpRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "SELECT {MCP_COLS} FROM mcp_servers WHERE id = ?"
        )))
        .bind(id)
        .fetch_optional(&self.pool)
        .await?;
        row.map(Into::into).ok_or(DbError::NotFound)
    }

    pub async fn mcp_headers(&self, id: i64) -> DbResult<Option<Vec<u8>>> {
        Ok(
            sqlx::query_scalar("SELECT headers_enc FROM mcp_servers WHERE id = ?")
                .bind(id)
                .fetch_optional(&self.pool)
                .await?
                .flatten(),
        )
    }

    pub async fn create_mcp_server(
        &self,
        uid: i64,
        s: &McpServerInput,
        header_names: &[String],
        headers_enc: Option<Vec<u8>>,
    ) -> DbResult<McpServer> {
        let id: i64 = sqlx::query_scalar(
            "INSERT INTO mcp_servers (user_id, name, transport, url, enabled, header_names, headers_enc, created_at)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?) RETURNING id",
        )
        .bind(uid)
        .bind(s.name.trim())
        .bind(transport_str(s.transport))
        .bind(s.url.trim())
        .bind(s.enabled)
        .bind(serde_json::to_string(header_names)?)
        .bind(headers_enc)
        .bind(now_ms())
        .fetch_one(&self.pool)
        .await?;
        self.mcp_server(id).await
    }

    pub async fn update_mcp_server(
        &self,
        id: i64,
        s: &McpServerInput,
        headers: Option<(Vec<String>, Option<Vec<u8>>)>,
    ) -> DbResult<McpServer> {
        self.mcp_server(id).await?;
        sqlx::query(
            "UPDATE mcp_servers SET name = ?, transport = ?, url = ?, enabled = ? WHERE id = ?",
        )
        .bind(s.name.trim())
        .bind(transport_str(s.transport))
        .bind(s.url.trim())
        .bind(s.enabled)
        .bind(id)
        .execute(&self.pool)
        .await?;
        if let Some((names, enc)) = headers {
            sqlx::query("UPDATE mcp_servers SET header_names = ?, headers_enc = ? WHERE id = ?")
                .bind(serde_json::to_string(&names)?)
                .bind(enc)
                .bind(id)
                .execute(&self.pool)
                .await?;
        }
        self.mcp_server(id).await
    }

    pub async fn delete_mcp_server(&self, id: i64) -> DbResult<()> {
        let n = sqlx::query("DELETE FROM mcp_servers WHERE id = ?")
            .bind(id)
            .execute(&self.pool)
            .await?
            .rows_affected();
        if n == 0 {
            return Err(DbError::NotFound);
        }
        Ok(())
    }

    pub async fn record_mcp_inventory(
        &self,
        id: i64,
        tools: &[McpTool],
        resources: u32,
        prompts: u32,
    ) -> DbResult<()> {
        sqlx::query(
            "UPDATE mcp_servers SET tools_json = ?, resource_count = ?, prompt_count = ?,
                last_error = NULL, connected_at = ? WHERE id = ?",
        )
        .bind(serde_json::to_string(tools)?)
        .bind(resources as i64)
        .bind(prompts as i64)
        .bind(now_ms())
        .bind(id)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn record_mcp_error(&self, id: i64, error: &str) -> DbResult<()> {
        sqlx::query("UPDATE mcp_servers SET last_error = ? WHERE id = ?")
            .bind(error)
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// OAuth client and endpoints (plain JSON) and the sealed tokens.
    pub async fn mcp_oauth(&self, id: i64) -> DbResult<(Option<String>, Option<Vec<u8>>)> {
        let row: Option<(Option<String>, Option<Vec<u8>>)> =
            sqlx::query_as("SELECT oauth_json, oauth_token_enc FROM mcp_servers WHERE id = ?")
                .bind(id)
                .fetch_optional(&self.pool)
                .await?;
        row.ok_or(DbError::NotFound)
    }

    /// Store (or with `None`, clear) the OAuth state of a server.
    pub async fn set_mcp_oauth(
        &self,
        id: i64,
        client_json: Option<&str>,
        tokens_enc: Option<&[u8]>,
    ) -> DbResult<()> {
        sqlx::query("UPDATE mcp_servers SET oauth_json = ?, oauth_token_enc = ? WHERE id = ?")
            .bind(client_json)
            .bind(tokens_enc)
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    pub async fn touch_mcp_server(&self, id: i64) -> DbResult<()> {
        sqlx::query("UPDATE mcp_servers SET last_used_at = ? WHERE id = ?")
            .bind(now_ms())
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    // ── Scheduled tasks ────────────────────────────────────────────────────

    pub async fn ai_tasks(&self, uid: i64) -> DbResult<Vec<AiTaskDef>> {
        let rows: Vec<TaskRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "SELECT {TASK_COLS} FROM ai_tasks WHERE user_id = ? ORDER BY id"
        )))
        .bind(uid)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows.into_iter().filter_map(TaskRow::into_task).collect())
    }

    pub async fn ai_task(&self, id: i64) -> DbResult<AiTaskDef> {
        let row: Option<TaskRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "SELECT {TASK_COLS} FROM ai_tasks WHERE id = ?"
        )))
        .bind(id)
        .fetch_optional(&self.pool)
        .await?;
        row.and_then(TaskRow::into_task).ok_or(DbError::NotFound)
    }

    pub async fn create_ai_task(
        &self,
        uid: i64,
        t: &AiTaskInput,
        status: TaskStatus,
        next_run_at: Option<i64>,
    ) -> DbResult<AiTaskDef> {
        let id: i64 = sqlx::query_scalar(
            "INSERT INTO ai_tasks (user_id, name, prompt, schedule_json, tz_offset_min, status, channel_ids_json,
                next_run_at, created_at) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?) RETURNING id",
        )
        .bind(uid)
        .bind(t.name.trim())
        .bind(t.prompt.trim())
        .bind(serde_json::to_string(&t.schedule)?)
        .bind(t.tz_offset_min as i64)
        .bind(status_str(status))
        .bind(serde_json::to_string(&t.channel_ids)?)
        .bind(next_run_at)
        .bind(now_ms())
        .fetch_one(&self.pool)
        .await?;
        self.ai_task(id).await
    }

    pub async fn update_ai_task(
        &self,
        id: i64,
        t: &AiTaskInput,
        status: TaskStatus,
        next_run_at: Option<i64>,
    ) -> DbResult<AiTaskDef> {
        self.ai_task(id).await?;
        sqlx::query(
            "UPDATE ai_tasks SET name = ?, prompt = ?, schedule_json = ?, tz_offset_min = ?, status = ?,
                channel_ids_json = ?, next_run_at = ? WHERE id = ?",
        )
        .bind(t.name.trim())
        .bind(t.prompt.trim())
        .bind(serde_json::to_string(&t.schedule)?)
        .bind(t.tz_offset_min as i64)
        .bind(status_str(status))
        .bind(serde_json::to_string(&t.channel_ids)?)
        .bind(next_run_at)
        .bind(id)
        .execute(&self.pool)
        .await?;
        self.ai_task(id).await
    }

    pub async fn delete_ai_task(&self, id: i64) -> DbResult<()> {
        let n = sqlx::query("DELETE FROM ai_tasks WHERE id = ?")
            .bind(id)
            .execute(&self.pool)
            .await?
            .rows_affected();
        if n == 0 {
            return Err(DbError::NotFound);
        }
        Ok(())
    }

    /// Record a run: when, any error, the next run and the new status.
    pub async fn record_ai_task_run(
        &self,
        id: i64,
        error: Option<&str>,
        next_run_at: Option<i64>,
        status: TaskStatus,
        session_id: Option<i64>,
    ) -> DbResult<()> {
        sqlx::query(
            "UPDATE ai_tasks SET last_run_at = ?, last_error = ?, next_run_at = ?, status = ?,
                session_id = COALESCE(?, session_id) WHERE id = ?",
        )
        .bind(now_ms())
        .bind(error)
        .bind(next_run_at)
        .bind(status_str(status))
        .bind(session_id)
        .bind(id)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Scheduled tasks whose time has come.
    pub async fn due_ai_tasks(&self, now: i64) -> DbResult<Vec<AiTaskDef>> {
        let rows: Vec<TaskRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "SELECT {TASK_COLS} FROM ai_tasks WHERE status = 'scheduled' AND next_run_at IS NOT NULL
             AND next_run_at <= ? ORDER BY next_run_at"
        )))
        .bind(now)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows.into_iter().filter_map(TaskRow::into_task).collect())
    }
}
