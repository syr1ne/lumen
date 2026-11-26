//! AI: providers and settings, summaries, translation, ranking, chat,
//! MCP servers and scheduled tasks.

use axum::{
    Json,
    extract::{Path, Query, State},
    http::StatusCode,
};
use lumen_types::{
    AiProvider, AiProviderInput, AiSettings, AiSummary, AiTaskDef, AiTaskInput, ChatInput,
    ChatSession, ChatThread, EntryTranslation, McpServer, McpServerInput, NewChat, PiperVoice,
    ProviderTest, RankRequest, SemanticHit, SemanticStatus, SummaryRequest, TranslateRequest,
    UploadedFile, UsageRow,
};
use serde::Deserialize;
use utoipa::IntoParams;

use crate::{
    AppState,
    auth::{Admin, CurrentUser},
    error::ApiResult,
    error::ErrorBody,
};

#[utoipa::path(get, path = "/api/settings/ai", tag = "ai", responses((status = 200, body = AiSettings)))]
pub async fn get_settings(
    State(s): State<AppState>,
    u: CurrentUser,
) -> ApiResult<Json<AiSettings>> {
    Ok(Json(s.engine.ai_settings(u.id).await?))
}

/// Save AI settings. Changing the output language clears cached translations.
#[utoipa::path(put, path = "/api/settings/ai", tag = "ai", request_body = AiSettings,
    responses((status = 200, body = AiSettings), (status = 422, body = ErrorBody)))]
pub async fn put_settings(
    State(s): State<AppState>,
    u: CurrentUser,
    Json(v): Json<AiSettings>,
) -> ApiResult<Json<AiSettings>> {
    Ok(Json(s.engine.save_ai_settings(u.id, v).await?))
}

/// Providers (keys are never returned; `has_key` says one is stored).
#[utoipa::path(get, path = "/api/ai/providers", tag = "ai", responses((status = 200, body = Vec<AiProvider>)))]
pub async fn list_providers(
    State(s): State<AppState>,
    u: CurrentUser,
) -> ApiResult<Json<Vec<AiProvider>>> {
    Ok(Json(s.engine.db().ai_providers(u.id).await?))
}

/// Add a provider. The first one also becomes the chat model's provider.
#[utoipa::path(post, path = "/api/ai/providers", tag = "ai", request_body = AiProviderInput,
    responses((status = 201, body = AiProvider), (status = 422, body = ErrorBody)))]
pub async fn create_provider(
    State(s): State<AppState>,
    u: CurrentUser,
    Json(p): Json<AiProviderInput>,
) -> ApiResult<(StatusCode, Json<AiProvider>)> {
    Ok((
        StatusCode::CREATED,
        Json(s.engine.create_ai_provider(u.id, &p).await?),
    ))
}

/// Update a provider. Omit `api_key` to keep the stored key; `""` removes it.
#[utoipa::path(put, path = "/api/ai/providers/{id}", tag = "ai", params(("id" = i64, Path)), request_body = AiProviderInput,
    responses((status = 200, body = AiProvider), (status = 404, body = ErrorBody), (status = 422, body = ErrorBody)))]
pub async fn update_provider(
    State(s): State<AppState>,
    u: CurrentUser,
    Path(id): Path<i64>,
    Json(p): Json<AiProviderInput>,
) -> ApiResult<Json<AiProvider>> {
    Ok(Json(s.engine.update_ai_provider(u.id, id, &p).await?))
}

#[utoipa::path(delete, path = "/api/ai/providers/{id}", tag = "ai", params(("id" = i64, Path)),
    responses((status = 204), (status = 404, body = ErrorBody)))]
pub async fn delete_provider(
    State(s): State<AppState>,
    u: CurrentUser,
    Path(id): Path<i64>,
) -> ApiResult<StatusCode> {
    s.engine.delete_ai_provider(u.id, id).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Check a provider by listing its models.
#[utoipa::path(post, path = "/api/ai/providers/{id}/test", tag = "ai", params(("id" = i64, Path)),
    responses((status = 200, body = ProviderTest), (status = 404, body = ErrorBody)))]
pub async fn test_provider(
    State(s): State<AppState>,
    u: CurrentUser,
    Path(id): Path<i64>,
) -> ApiResult<Json<ProviderTest>> {
    Ok(Json(s.engine.test_ai_provider(u.id, id).await?))
}

#[derive(Deserialize, IntoParams)]
pub struct UsageQuery {
    /// How many days back (default 30).
    days: Option<i64>,
}

/// Token use per provider, model and task.
#[utoipa::path(get, path = "/api/ai/usage", tag = "ai", params(UsageQuery), responses((status = 200, body = Vec<UsageRow>)))]
pub async fn usage(
    State(s): State<AppState>,
    u: CurrentUser,
    Query(q): Query<UsageQuery>,
) -> ApiResult<Json<Vec<UsageRow>>> {
    let days = q.days.unwrap_or(30).clamp(1, 3650);
    let since = lumen_db::now_ms() - days * 86_400_000;
    Ok(Json(s.engine.db().ai_usage(u.id, since).await?))
}

/// Summarise an entry in the output language (cached). With `auto`, answers
/// 204 unless a summary is cached or auto-summary is on for the entry.
#[utoipa::path(post, path = "/api/entries/{id}/summary", tag = "ai", params(("id" = i64, Path)), request_body = SummaryRequest,
    responses((status = 200, body = AiSummary), (status = 204), (status = 404, body = ErrorBody), (status = 422, body = ErrorBody)))]
pub async fn summarize(
    State(s): State<AppState>,
    u: CurrentUser,
    Path(id): Path<i64>,
    Json(req): Json<SummaryRequest>,
) -> ApiResult<axum::response::Response> {
    use axum::response::IntoResponse;
    Ok(
        match s.engine.summarize_entry(u.id, id, &req, req.auto).await? {
            Some(sum) => Json(sum).into_response(),
            None => StatusCode::NO_CONTENT.into_response(),
        },
    )
}

/// Translate entries: titles and descriptions (lists) or the whole article.
/// Entries already in the target language come back with `same_language`.
#[utoipa::path(post, path = "/api/ai/translate", tag = "ai", request_body = TranslateRequest,
    responses((status = 200, body = Vec<EntryTranslation>), (status = 422, body = ErrorBody)))]
pub async fn translate(
    State(s): State<AppState>,
    u: CurrentUser,
    Json(req): Json<TranslateRequest>,
) -> ApiResult<Json<Vec<EntryTranslation>>> {
    Ok(Json(
        s.engine.translate_entries(u.id, &req, req.auto).await?,
    ))
}

/// Order entries by relevance to the user (most relevant first).
#[utoipa::path(post, path = "/api/ai/rank", tag = "ai", request_body = RankRequest,
    responses((status = 200, body = Vec<i64>), (status = 422, body = ErrorBody)))]
pub async fn rank(
    State(s): State<AppState>,
    u: CurrentUser,
    Json(req): Json<RankRequest>,
) -> ApiResult<Json<Vec<i64>>> {
    Ok(Json(s.engine.rank_entries(u.id, &req.entry_ids).await?))
}

// ── Chat ────────────────────────────────────────────────────────────────────

/// Chat sessions, most recent first (scheduled task reports included).
#[utoipa::path(get, path = "/api/ai/chats", tag = "ai", responses((status = 200, body = Vec<ChatSession>)))]
pub async fn list_chats(
    State(s): State<AppState>,
    u: CurrentUser,
) -> ApiResult<Json<Vec<ChatSession>>> {
    Ok(Json(s.engine.db().chat_sessions(u.id, 200).await?))
}

#[utoipa::path(post, path = "/api/ai/chats", tag = "ai", request_body = NewChat,
    responses((status = 201, body = ChatSession)))]
pub async fn create_chat(
    State(s): State<AppState>,
    u: CurrentUser,
    Json(c): Json<NewChat>,
) -> ApiResult<(StatusCode, Json<ChatSession>)> {
    Ok((
        StatusCode::CREATED,
        Json(s.engine.new_chat(u.id, c.title.as_deref()).await?),
    ))
}

/// A session and its messages; opening it marks it read.
#[utoipa::path(get, path = "/api/ai/chats/{id}", tag = "ai", params(("id" = i64, Path)),
    responses((status = 200, body = ChatThread), (status = 404, body = ErrorBody)))]
pub async fn get_chat(
    State(s): State<AppState>,
    u: CurrentUser,
    Path(id): Path<i64>,
) -> ApiResult<Json<ChatThread>> {
    Ok(Json(s.engine.chat_thread(u.id, id, true).await?))
}

#[derive(Deserialize, utoipa::ToSchema)]
pub struct ChatPatch {
    title: Option<String>,
    unread: Option<bool>,
}

#[utoipa::path(patch, path = "/api/ai/chats/{id}", tag = "ai", params(("id" = i64, Path)), request_body = ChatPatch,
    responses((status = 200, body = ChatSession), (status = 404, body = ErrorBody)))]
pub async fn update_chat(
    State(s): State<AppState>,
    u: CurrentUser,
    Path(id): Path<i64>,
    Json(p): Json<ChatPatch>,
) -> ApiResult<Json<ChatSession>> {
    u.owns(&s, "chat_sessions", id).await?;
    let out = s
        .engine
        .db()
        .update_chat_session(id, p.title.as_deref(), p.unread)
        .await?;
    u.emit(&s, lumen_types::Event::ChatSessionsChanged);
    Ok(Json(out))
}

#[utoipa::path(delete, path = "/api/ai/chats/{id}", tag = "ai", params(("id" = i64, Path)),
    responses((status = 204), (status = 404, body = ErrorBody)))]
pub async fn delete_chat(
    State(s): State<AppState>,
    u: CurrentUser,
    Path(id): Path<i64>,
) -> ApiResult<StatusCode> {
    s.engine.stop_chat(u.id, id).await?;
    s.engine.db().delete_chat_session(id).await?;
    u.emit(&s, lumen_types::Event::ChatSessionsChanged);
    Ok(StatusCode::NO_CONTENT)
}

/// Send a message (with `edit_of`: replace that message and what follows).
/// The answer is written in the background and streamed as `chat_message`
/// events on `/api/events`.
#[utoipa::path(post, path = "/api/ai/chats/{id}/messages", tag = "ai", params(("id" = i64, Path)), request_body = ChatInput,
    responses((status = 200, body = ChatThread), (status = 404, body = ErrorBody), (status = 422, body = ErrorBody)))]
pub async fn send_message(
    State(s): State<AppState>,
    u: CurrentUser,
    Path(id): Path<i64>,
    Json(input): Json<ChatInput>,
) -> ApiResult<Json<ChatThread>> {
    Ok(Json(s.engine.send_chat(u.id, id, &input).await?))
}

/// Answer the last message again.
#[utoipa::path(post, path = "/api/ai/chats/{id}/retry", tag = "ai", params(("id" = i64, Path)),
    responses((status = 200, body = ChatThread), (status = 422, body = ErrorBody)))]
pub async fn retry_chat(
    State(s): State<AppState>,
    u: CurrentUser,
    Path(id): Path<i64>,
) -> ApiResult<Json<ChatThread>> {
    Ok(Json(s.engine.retry_chat(u.id, id).await?))
}

/// Stop the answer being written.
#[utoipa::path(post, path = "/api/ai/chats/{id}/stop", tag = "ai", params(("id" = i64, Path)), responses((status = 204)))]
pub async fn stop_chat(
    State(s): State<AppState>,
    u: CurrentUser,
    Path(id): Path<i64>,
) -> ApiResult<StatusCode> {
    s.engine.stop_chat(u.id, id).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// The chat as Markdown.
#[utoipa::path(get, path = "/api/ai/chats/{id}/export", tag = "ai", params(("id" = i64, Path)),
    responses((status = 200, content_type = "text/markdown", body = String)))]
pub async fn export_chat(
    State(s): State<AppState>,
    u: CurrentUser,
    Path(id): Path<i64>,
) -> ApiResult<axum::response::Response> {
    use axum::response::IntoResponse;
    let t = s.engine.chat_thread(u.id, id, false).await?;
    let name: String = t
        .session
        .title
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == ' ' || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let name = if name.trim().is_empty() {
        "chat".to_string()
    } else {
        name.trim().to_string()
    };
    Ok((
        [
            (
                axum::http::header::CONTENT_TYPE,
                "text/markdown; charset=utf-8".to_string(),
            ),
            (
                axum::http::header::CONTENT_DISPOSITION,
                format!("attachment; filename=\"{name}.md\""),
            ),
        ],
        lumen_core::ai::chat::to_markdown(&t),
    )
        .into_response())
}

#[derive(Deserialize, IntoParams)]
pub struct UploadQuery {
    name: String,
}

/// Attach a file to a coming message: the raw bytes as the body, its type
/// as `Content-Type`. Images, PDFs and text, up to 20 MB.
#[utoipa::path(post, path = "/api/ai/files", tag = "ai", params(UploadQuery),
    request_body(content = Vec<u8>, content_type = "application/octet-stream"),
    responses((status = 201, body = UploadedFile), (status = 422, body = ErrorBody)))]
pub async fn upload_file(
    State(s): State<AppState>,
    u: CurrentUser,
    Query(q): Query<UploadQuery>,
    headers: axum::http::HeaderMap,
    body: axum::body::Bytes,
) -> ApiResult<(StatusCode, Json<UploadedFile>)> {
    let mime = headers
        .get(axum::http::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .split(';')
        .next()
        .unwrap_or("")
        .to_string();
    Ok((
        StatusCode::CREATED,
        Json(
            s.engine
                .upload_chat_file(u.id, &q.name, &mime, &body)
                .await?,
        ),
    ))
}

// ── MCP ─────────────────────────────────────────────────────────────────────

#[utoipa::path(get, path = "/api/ai/mcp", tag = "ai", responses((status = 200, body = Vec<McpServer>)))]
pub async fn list_mcp(
    State(s): State<AppState>,
    u: CurrentUser,
) -> ApiResult<Json<Vec<McpServer>>> {
    Ok(Json(s.engine.db().mcp_servers(u.id).await?))
}

/// Add an MCP server; Lumen connects and lists its tools right away.
#[utoipa::path(post, path = "/api/ai/mcp", tag = "ai", request_body = McpServerInput,
    responses((status = 201, body = McpServer), (status = 422, body = ErrorBody)))]
pub async fn create_mcp(
    State(s): State<AppState>,
    u: CurrentUser,
    Json(m): Json<McpServerInput>,
) -> ApiResult<(StatusCode, Json<McpServer>)> {
    Ok((
        StatusCode::CREATED,
        Json(s.engine.create_mcp_server(u.id, &m).await?),
    ))
}

/// Update a server. Omit `headers` to keep the stored ones.
#[utoipa::path(put, path = "/api/ai/mcp/{id}", tag = "ai", params(("id" = i64, Path)), request_body = McpServerInput,
    responses((status = 200, body = McpServer), (status = 404, body = ErrorBody), (status = 422, body = ErrorBody)))]
pub async fn update_mcp(
    State(s): State<AppState>,
    u: CurrentUser,
    Path(id): Path<i64>,
    Json(m): Json<McpServerInput>,
) -> ApiResult<Json<McpServer>> {
    Ok(Json(s.engine.update_mcp_server(u.id, id, &m).await?))
}

#[utoipa::path(delete, path = "/api/ai/mcp/{id}", tag = "ai", params(("id" = i64, Path)),
    responses((status = 204), (status = 404, body = ErrorBody)))]
pub async fn delete_mcp(
    State(s): State<AppState>,
    u: CurrentUser,
    Path(id): Path<i64>,
) -> ApiResult<StatusCode> {
    u.owns(&s, "mcp_servers", id).await?;
    s.engine.db().delete_mcp_server(id).await?;
    u.emit(&s, lumen_types::Event::AiChanged);
    Ok(StatusCode::NO_CONTENT)
}

/// Reconnect and list the server's tools again.
#[utoipa::path(post, path = "/api/ai/mcp/{id}/refresh", tag = "ai", params(("id" = i64, Path)),
    responses((status = 200, body = McpServer), (status = 422, body = ErrorBody)))]
pub async fn refresh_mcp(
    State(s): State<AppState>,
    u: CurrentUser,
    Path(id): Path<i64>,
) -> ApiResult<Json<McpServer>> {
    u.owns(&s, "mcp_servers", id).await?;
    Ok(Json(s.engine.refresh_mcp_server(id).await?))
}

// ── Scheduled tasks ─────────────────────────────────────────────────────────

#[utoipa::path(get, path = "/api/ai/tasks", tag = "ai", responses((status = 200, body = Vec<AiTaskDef>)))]
pub async fn list_tasks(
    State(s): State<AppState>,
    u: CurrentUser,
) -> ApiResult<Json<Vec<AiTaskDef>>> {
    Ok(Json(s.engine.db().ai_tasks(u.id).await?))
}

#[utoipa::path(post, path = "/api/ai/tasks", tag = "ai", request_body = AiTaskInput,
    responses((status = 201, body = AiTaskDef), (status = 422, body = ErrorBody)))]
pub async fn create_task(
    State(s): State<AppState>,
    u: CurrentUser,
    Json(t): Json<AiTaskInput>,
) -> ApiResult<(StatusCode, Json<AiTaskDef>)> {
    Ok((
        StatusCode::CREATED,
        Json(s.engine.create_ai_task(u.id, &t).await?),
    ))
}

#[utoipa::path(put, path = "/api/ai/tasks/{id}", tag = "ai", params(("id" = i64, Path)), request_body = AiTaskInput,
    responses((status = 200, body = AiTaskDef), (status = 404, body = ErrorBody), (status = 422, body = ErrorBody)))]
pub async fn update_task(
    State(s): State<AppState>,
    u: CurrentUser,
    Path(id): Path<i64>,
    Json(t): Json<AiTaskInput>,
) -> ApiResult<Json<AiTaskDef>> {
    Ok(Json(s.engine.update_ai_task(u.id, id, &t).await?))
}

#[utoipa::path(delete, path = "/api/ai/tasks/{id}", tag = "ai", params(("id" = i64, Path)),
    responses((status = 204), (status = 404, body = ErrorBody)))]
pub async fn delete_task(
    State(s): State<AppState>,
    u: CurrentUser,
    Path(id): Path<i64>,
) -> ApiResult<StatusCode> {
    s.engine.delete_ai_task(u.id, id).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(serde::Serialize, utoipa::ToSchema)]
pub struct TaskRun {
    /// The chat session holding the report.
    session_id: i64,
}

/// Run a task now (a test run; the schedule is unchanged). Waits for the report.
#[utoipa::path(post, path = "/api/ai/tasks/{id}/run", tag = "ai", params(("id" = i64, Path)),
    responses((status = 200, body = TaskRun), (status = 422, body = ErrorBody)))]
pub async fn run_task(
    State(s): State<AppState>,
    u: CurrentUser,
    Path(id): Path<i64>,
) -> ApiResult<Json<TaskRun>> {
    u.owns(&s, "ai_tasks", id).await?;
    Ok(Json(TaskRun {
        session_id: s.engine.run_ai_task(id, false).await?,
    }))
}

// ── Semantic search ─────────────────────────────────────────────────────────

#[utoipa::path(get, path = "/api/ai/semantic/status", tag = "ai", responses((status = 200, body = SemanticStatus)))]
pub async fn semantic_status(
    State(s): State<AppState>,
    u: CurrentUser,
) -> ApiResult<Json<SemanticStatus>> {
    Ok(Json(s.engine.semantic_status(u.id).await?))
}

#[derive(Deserialize, IntoParams)]
pub struct SemanticQuery {
    q: String,
    /// Results (default 30).
    limit: Option<usize>,
}

/// Natural-language search: meaning (embeddings) and words (full text) combined.
#[utoipa::path(get, path = "/api/ai/semantic/search", tag = "ai", params(SemanticQuery),
    responses((status = 200, body = Vec<SemanticHit>), (status = 422, body = ErrorBody)))]
pub async fn semantic_search(
    State(s): State<AppState>,
    u: CurrentUser,
    Query(q): Query<SemanticQuery>,
) -> ApiResult<Json<Vec<SemanticHit>>> {
    Ok(Json(
        s.engine
            .semantic_search(u.id, &q.q, q.limit.unwrap_or(30))
            .await?,
    ))
}

/// Forget every embedding and index again (after changing the model).
#[utoipa::path(post, path = "/api/ai/semantic/reindex", tag = "ai", responses((status = 204)))]
pub async fn semantic_reindex(State(s): State<AppState>, u: CurrentUser) -> ApiResult<StatusCode> {
    s.engine.db().clear_embeddings(u.id).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize, IntoParams)]
pub struct RelatedQuery {
    limit: Option<usize>,
}

/// Entries similar to this one.
#[utoipa::path(get, path = "/api/entries/{id}/related", tag = "ai", params(("id" = i64, Path), RelatedQuery),
    responses((status = 200, body = Vec<SemanticHit>), (status = 422, body = ErrorBody)))]
pub async fn related(
    State(s): State<AppState>,
    u: CurrentUser,
    Path(id): Path<i64>,
    Query(q): Query<RelatedQuery>,
) -> ApiResult<Json<Vec<SemanticHit>>> {
    Ok(Json(
        s.engine
            .related_entries(u.id, id, q.limit.unwrap_or(6))
            .await?,
    ))
}

// ── Speech ──────────────────────────────────────────────────────────────────

/// The entry read aloud (MP3 from a provider, or WAV from Piper). Made once
/// and cached.
#[utoipa::path(get, path = "/api/entries/{id}/speech", tag = "ai", params(("id" = i64, Path)),
    responses((status = 200, content_type = "audio/mpeg", body = Vec<u8>), (status = 422, body = ErrorBody)))]
pub async fn speech(
    State(s): State<AppState>,
    u: CurrentUser,
    Path(id): Path<i64>,
) -> ApiResult<axum::response::Response> {
    use axum::response::IntoResponse;
    let sp = s.engine.entry_speech(u.id, id).await?;
    Ok((
        [
            (axum::http::header::CONTENT_TYPE, sp.mime),
            (axum::http::header::CACHE_CONTROL, "private, max-age=3600"),
        ],
        sp.bytes,
    )
        .into_response())
}

#[utoipa::path(get, path = "/api/ai/piper/voices", tag = "ai", responses((status = 200, body = Vec<PiperVoice>), (status = 422, body = ErrorBody)))]
pub async fn piper_voices(State(s): State<AppState>) -> ApiResult<Json<Vec<PiperVoice>>> {
    Ok(Json(s.engine.piper_voices().await?))
}

/// Download a Piper voice into the data folder.
#[utoipa::path(post, path = "/api/ai/piper/voices/{key}", tag = "ai", params(("key" = String, Path)),
    responses((status = 204), (status = 422, body = ErrorBody)))]
pub async fn install_voice(
    State(s): State<AppState>,
    _: Admin,
    Path(key): Path<String>,
) -> ApiResult<StatusCode> {
    s.engine.install_piper_voice(&key).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(delete, path = "/api/ai/piper/voices/{key}", tag = "ai", params(("key" = String, Path)),
    responses((status = 204), (status = 422, body = ErrorBody)))]
pub async fn remove_voice(
    State(s): State<AppState>,
    _: Admin,
    Path(key): Path<String>,
) -> ApiResult<StatusCode> {
    s.engine.remove_piper_voice(&key).await?;
    Ok(StatusCode::NO_CONTENT)
}

// ── Highlights ──────────────────────────────────────────────────────────────

use lumen_types::{Highlight, HighlightInput, HighlightPatch};

#[utoipa::path(get, path = "/api/entries/{id}/highlights", tag = "entries", params(("id" = i64, Path)),
    responses((status = 200, body = Vec<Highlight>)))]
pub async fn highlights(
    State(s): State<AppState>,
    u: CurrentUser,
    Path(id): Path<i64>,
) -> ApiResult<Json<Vec<Highlight>>> {
    u.owns(&s, "entries", id).await?;
    Ok(Json(s.engine.db().highlights(id).await?))
}

/// Highlight a passage (`prefix`/`suffix`: a few characters around it).
#[utoipa::path(post, path = "/api/entries/{id}/highlights", tag = "entries", params(("id" = i64, Path)), request_body = HighlightInput,
    responses((status = 201, body = Highlight), (status = 404, body = ErrorBody), (status = 422, body = ErrorBody)))]
pub async fn create_highlight(
    State(s): State<AppState>,
    u: CurrentUser,
    Path(id): Path<i64>,
    Json(h): Json<HighlightInput>,
) -> ApiResult<(StatusCode, Json<Highlight>)> {
    u.owns(&s, "entries", id).await?;
    Ok((
        StatusCode::CREATED,
        Json(s.engine.db().create_highlight(id, &h).await?),
    ))
}

/// Change a highlight's note or colour.
#[utoipa::path(patch, path = "/api/highlights/{id}", tag = "entries", params(("id" = i64, Path)), request_body = HighlightPatch,
    responses((status = 200, body = Highlight), (status = 404, body = ErrorBody)))]
pub async fn update_highlight(
    State(s): State<AppState>,
    u: CurrentUser,
    Path(id): Path<i64>,
    Json(p): Json<HighlightPatch>,
) -> ApiResult<Json<Highlight>> {
    u.owns(&s, "highlights", id).await?;
    Ok(Json(s.engine.db().update_highlight(id, &p).await?))
}

#[utoipa::path(delete, path = "/api/highlights/{id}", tag = "entries", params(("id" = i64, Path)),
    responses((status = 204), (status = 404, body = ErrorBody)))]
pub async fn delete_highlight(
    State(s): State<AppState>,
    u: CurrentUser,
    Path(id): Path<i64>,
) -> ApiResult<StatusCode> {
    u.owns(&s, "highlights", id).await?;
    s.engine.db().delete_highlight(id).await?;
    Ok(StatusCode::NO_CONTENT)
}

// ── MCP OAuth ───────────────────────────────────────────────────────────────

use lumen_types::{OauthRedirect, OauthStart};

/// Start signing in to an MCP server with OAuth; open `authorize_url` in a
/// new window. The sign-in returns to `/api/ai/mcp/oauth/callback`.
#[utoipa::path(post, path = "/api/ai/mcp/{id}/oauth", tag = "ai", params(("id" = i64, Path)), request_body = OauthStart,
    responses((status = 200, body = OauthRedirect), (status = 422, body = ErrorBody)))]
pub async fn start_oauth(
    State(s): State<AppState>,
    u: CurrentUser,
    Path(id): Path<i64>,
    Json(b): Json<OauthStart>,
) -> ApiResult<Json<OauthRedirect>> {
    u.owns(&s, "mcp_servers", id).await?;
    Ok(Json(OauthRedirect {
        authorize_url: s.engine.start_mcp_oauth(id, &b.origin).await?,
    }))
}

/// Forget an MCP server's OAuth tokens.
#[utoipa::path(delete, path = "/api/ai/mcp/{id}/oauth", tag = "ai", params(("id" = i64, Path)), responses((status = 204)))]
pub async fn sign_out_oauth(
    State(s): State<AppState>,
    u: CurrentUser,
    Path(id): Path<i64>,
) -> ApiResult<StatusCode> {
    u.owns(&s, "mcp_servers", id).await?;
    s.engine.sign_out_mcp(id).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize, IntoParams)]
pub struct OauthCallback {
    code: Option<String>,
    state: Option<String>,
    error: Option<String>,
    error_description: Option<String>,
}

fn escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// Where the authorization server sends the browser back after sign-in.
#[utoipa::path(get, path = "/api/ai/mcp/oauth/callback", tag = "ai", params(OauthCallback),
    responses((status = 200, content_type = "text/html", body = String)))]
pub async fn oauth_callback(
    State(s): State<AppState>,
    headers: axum::http::HeaderMap,
    Query(q): Query<OauthCallback>,
) -> axum::response::Html<String> {
    let session_user = crate::auth::resolve(&s, &headers)
        .await
        .ok()
        .flatten()
        .map(|(u, _)| u.id);
    let (title, text) = match (q.code, q.state, q.error) {
        (_, _, Some(e)) => (
            "Sign-in cancelled".to_string(),
            q.error_description.unwrap_or(e),
        ),
        (Some(code), Some(state), None) => {
            match s.engine.finish_mcp_oauth(&state, &code, session_user).await {
                Ok(name) => (
                    "Signed in".to_string(),
                    format!("Lumen can now use {name}. You can close this window."),
                ),
                Err(e) => ("Sign-in failed".to_string(), e.to_string()),
            }
        }
        _ => (
            "Sign-in failed".to_string(),
            "The answer was incomplete.".to_string(),
        ),
    };
    axum::response::Html(format!(
        "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width\">\
         <title>{t} · Lumen</title></head><body><main><h1>{t}</h1><p>{x}</p><p><a href=\"/\">Back to Lumen</a></p></main></body></html>",
        t = escape(&title),
        x = escape(&text)
    ))
}
