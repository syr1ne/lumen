//! Chat: sessions stored server-side, answers generated in the background and
//! streamed to every open client as `ChatMessage` events, tool calls (Lumen's
//! tools and MCP tools), stop, retry, edit and Markdown export. Scheduled
//! tasks use the same loop.

use std::{
    collections::HashMap,
    sync::{Arc, Mutex, OnceLock},
    time::{Duration, Instant},
};

use lumen_db::chat::{MessageUpdate, StoredMessage};
use lumen_types::{
    AiTask, ChatContext, ChatInput, ChatMessage, ChatPart, ChatRole, ChatSession, ChatThread,
    Event, Mention, MessageStatus, SessionKind, UploadedFile, Usage,
};
use serde_json::{Value, json};
use tokio::sync::Notify;

use super::{
    Llm,
    llm::{Content, LlmError, Message, Request, Role, Stop},
    markdown_html,
    tools::{lumen_tools, validate_input},
};
use crate::{Engine, EngineError, EngineResult, sanitize::truncate};

/// Tool rounds per answer at most.
const MAX_ROUNDS: usize = 10;
/// How often a streaming answer is pushed to clients.
const EMIT_EVERY: Duration = Duration::from_millis(120);
const TOOL_TIMEOUT: Duration = Duration::from_secs(90);
const CONTEXT_ENTRY_CHARS: usize = 20_000;
pub const MAX_UPLOAD: usize = 20 * 1024 * 1024;

fn invalid(m: impl Into<String>) -> EngineError {
    EngineError::Invalid(m.into())
}

/// Running answers by session: the stop signal.
fn running() -> &'static Mutex<HashMap<i64, Arc<Notify>>> {
    static R: OnceLock<Mutex<HashMap<i64, Arc<Notify>>>> = OnceLock::new();
    R.get_or_init(Default::default)
}

/// Text of the parts of a message.
fn text_of(parts: &[ChatPart]) -> String {
    parts
        .iter()
        .filter_map(|p| match p {
            ChatPart::Text { text } => Some(text.as_str()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("\n\n")
}

/// Render a message for clients.
pub fn render(mut m: ChatMessage) -> ChatMessage {
    if m.role == ChatRole::Assistant {
        m.html = markdown_html(&text_of(&m.parts));
    }
    m
}

/// Provider-native rounds of an assistant message (Anthropic), for replay.
#[derive(Debug, Default, serde::Serialize, serde::Deserialize)]
struct Rounds {
    model: String,
    rounds: Vec<RawRound>,
}

#[derive(Debug, serde::Serialize, serde::Deserialize)]
struct RawRound {
    blocks: Value,
    results: Vec<(String, String, bool)>,
}

/// The answer as it is being written.
struct Draft {
    parts: Vec<ChatPart>,
    last_emit: Instant,
}

impl Draft {
    fn push_text(&mut self, t: &str) {
        match self.parts.last_mut() {
            Some(ChatPart::Text { text }) => text.push_str(t),
            _ => self.parts.push(ChatPart::Text { text: t.into() }),
        }
    }
}

/// Markdown export of a thread.
pub fn to_markdown(t: &ChatThread) -> String {
    let mut out = format!(
        "# {}\n\n",
        if t.session.title.is_empty() {
            "Chat"
        } else {
            &t.session.title
        }
    );
    for m in &t.messages {
        out.push_str(match m.role {
            ChatRole::User => "## You\n\n",
            ChatRole::Assistant => "## Assistant\n\n",
        });
        for p in &m.parts {
            match p {
                ChatPart::Text { text } => {
                    out.push_str(text.trim());
                    out.push_str("\n\n");
                }
                ChatPart::Tool { name, input, .. } => {
                    out.push_str(&format!("> Used `{name}` with `{input}`\n\n"));
                }
                ChatPart::Attachment { name, .. } => {
                    out.push_str(&format!("> Attached {name}\n\n"));
                }
            }
        }
        if let Some(e) = &m.error {
            out.push_str(&format!("> Error: {e}\n\n"));
        }
    }
    out
}

impl Engine {
    pub async fn new_chat(&self, uid: i64, title: Option<&str>) -> EngineResult<ChatSession> {
        let s = self
            .db()
            .create_chat_session(uid, title.unwrap_or(""), SessionKind::Chat, None)
            .await?;
        self.emit_to(Some(uid), Event::ChatSessionsChanged);
        Ok(s)
    }

    /// A session with its messages. Opening it marks it read.
    pub async fn chat_thread(
        &self,
        uid: i64,
        id: i64,
        mark_read: bool,
    ) -> EngineResult<ChatThread> {
        self.db().owns("chat_sessions", id, uid).await?;
        let mut session = self.db().chat_session(id).await?;
        if mark_read && session.unread {
            session = self.db().update_chat_session(id, None, Some(false)).await?;
            self.emit_to(Some(uid), Event::ChatSessionsChanged);
        }
        let live = running().lock().unwrap().contains_key(&id);
        let mut messages = vec![];
        for m in self.db().chat_messages(id).await? {
            let mut msg = m.message;
            if msg.status == MessageStatus::Streaming && !live {
                msg.status = MessageStatus::Error;
                msg.error = Some("interrupted".into());
            }
            messages.push(render(msg));
        }
        Ok(ChatThread { session, messages })
    }

    pub async fn upload_chat_file(
        &self,
        uid: i64,
        name: &str,
        mime: &str,
        data: &[u8],
    ) -> EngineResult<UploadedFile> {
        if data.is_empty() {
            return Err(invalid("the file is empty"));
        }
        if data.len() > MAX_UPLOAD {
            return Err(invalid("files are limited to 20 MB"));
        }
        let mime = if mime.trim().is_empty() {
            "application/octet-stream"
        } else {
            mime.trim()
        };
        let ok = mime.starts_with("image/")
            || mime.starts_with("text/")
            || mime == "application/pdf"
            || mime == "application/json"
            || mime == "application/xml";
        if !ok {
            return Err(invalid("attach images, PDFs or text files"));
        }
        let name: String = name.trim().chars().take(200).collect();
        let id = crate::secrets::random_token(12);
        Ok(self
            .db()
            .insert_chat_file(
                uid,
                &id,
                if name.is_empty() { "file" } else { &name },
                mime,
                data,
            )
            .await?)
    }

    /// Add the user's message and start answering in the background.
    pub async fn send_chat(
        &self,
        uid: i64,
        session_id: i64,
        input: &ChatInput,
    ) -> EngineResult<ChatThread> {
        self.db().owns("chat_sessions", session_id, uid).await?;
        if input.text.trim().is_empty() && input.attachments.is_empty() {
            return Err(invalid("write a message"));
        }
        if running().lock().unwrap().contains_key(&session_id) {
            return Err(invalid("wait for the current answer or stop it first"));
        }
        self.db().chat_session(session_id).await?;
        let llm = self.llm_for(uid, AiTask::Chat).await?;
        if let Some(edit) = input.edit_of {
            self.db()
                .delete_chat_messages_from(session_id, edit)
                .await?;
        }
        let mut parts = vec![];
        for id in &input.attachments {
            let (f, _) = self
                .db()
                .chat_file(uid, id)
                .await
                .map_err(|_| invalid("an attachment is missing; attach it again"))?;
            parts.push(ChatPart::Attachment {
                id: f.id,
                name: f.name,
                mime: f.mime,
                size: f.size,
            });
        }
        if !input.text.trim().is_empty() {
            parts.push(ChatPart::Text {
                text: input.text.trim().to_string(),
            });
        }
        self.db()
            .insert_chat_message(
                session_id,
                ChatRole::User,
                &parts,
                &input.context,
                MessageStatus::Done,
            )
            .await?;
        self.start_answer(session_id, llm).await?;
        self.chat_thread(uid, session_id, true).await
    }

    /// Answer the last user message again.
    pub async fn retry_chat(&self, uid: i64, session_id: i64) -> EngineResult<ChatThread> {
        self.db().owns("chat_sessions", session_id, uid).await?;
        if running().lock().unwrap().contains_key(&session_id) {
            return Err(invalid("an answer is still being written"));
        }
        let msgs = self.db().chat_messages(session_id).await?;
        let last_user = msgs
            .iter()
            .rposition(|m| m.message.role == ChatRole::User)
            .ok_or_else(|| invalid("there is nothing to answer"))?;
        if let Some(next) = msgs.get(last_user + 1) {
            self.db()
                .delete_chat_messages_from(session_id, next.message.id)
                .await?;
        }
        let llm = self.llm_for(uid, AiTask::Chat).await?;
        self.start_answer(session_id, llm).await?;
        self.chat_thread(uid, session_id, true).await
    }

    pub async fn stop_chat(&self, uid: i64, session_id: i64) -> EngineResult<()> {
        self.db().owns("chat_sessions", session_id, uid).await?;
        if let Some(n) = running().lock().unwrap().get(&session_id) {
            n.notify_one();
        }
        Ok(())
    }

    async fn start_answer(&self, session_id: i64, llm: Llm) -> EngineResult<ChatMessage> {
        let placeholder = self
            .db()
            .insert_chat_message(
                session_id,
                ChatRole::Assistant,
                &[],
                &ChatContext::default(),
                MessageStatus::Streaming,
            )
            .await?;
        let stop = Arc::new(Notify::new());
        running().lock().unwrap().insert(session_id, stop.clone());
        self.emit_message(llm.owner, placeholder.clone());
        let engine = self.clone();
        let id = placeholder.id;
        tokio::spawn(async move {
            let owner = llm.owner;
            engine.generate(session_id, id, llm, stop).await;
            running().lock().unwrap().remove(&session_id);
            engine.emit_to(owner, Event::ChatSessionsChanged);
        });
        Ok(placeholder)
    }

    /// Run one turn to the end (scheduled tasks): add `prompt` and answer it.
    pub(crate) async fn answer_now(
        &self,
        uid: i64,
        session_id: i64,
        prompt: &str,
    ) -> EngineResult<ChatMessage> {
        let llm = self.llm_for(uid, AiTask::Chat).await?;
        self.db()
            .insert_chat_message(
                session_id,
                ChatRole::User,
                &[ChatPart::Text {
                    text: prompt.to_string(),
                }],
                &ChatContext::default(),
                MessageStatus::Done,
            )
            .await?;
        let placeholder = self
            .db()
            .insert_chat_message(
                session_id,
                ChatRole::Assistant,
                &[],
                &ChatContext::default(),
                MessageStatus::Streaming,
            )
            .await?;
        let stop = Arc::new(Notify::new());
        running().lock().unwrap().insert(session_id, stop.clone());
        self.generate(session_id, placeholder.id, llm, stop).await;
        running().lock().unwrap().remove(&session_id);
        Ok(render(self.db().chat_message(placeholder.id).await?))
    }

    fn emit_message(&self, uid: Option<i64>, m: ChatMessage) {
        self.emit_to(
            uid,
            Event::ChatMessage {
                message: Box::new(render(m)),
            },
        );
    }

    /// Write the answer for `assistant_id`.
    async fn generate(&self, session_id: i64, assistant_id: i64, llm: Llm, stop: Arc<Notify>) {
        let started = Instant::now();
        let uid = llm.owner.unwrap_or_default();
        let base = match self.db().chat_message(assistant_id).await {
            Ok(m) => m,
            Err(_) => return,
        };
        let draft = Arc::new(Mutex::new(Draft {
            parts: vec![],
            last_emit: Instant::now(),
        }));
        let mut usage = Usage::default();
        let mut model = llm.model.clone();
        let mut rounds = Rounds {
            model: llm.model.clone(),
            rounds: vec![],
        };
        let snapshot = |draft: &Arc<Mutex<Draft>>,
                        status: MessageStatus,
                        error: Option<String>,
                        usage: Option<Usage>,
                        model: &str| {
            let d = draft.lock().unwrap();
            ChatMessage {
                parts: d.parts.clone(),
                status,
                error,
                usage,
                model: Some(model.to_string()),
                provider: Some(llm.provider_name.clone()),
                duration_ms: Some(started.elapsed().as_millis() as i64),
                ..base.clone()
            }
        };

        let result: Result<(), String> = async {
            let (system, mut messages) = self
                .chat_request(session_id, assistant_id, &llm)
                .await
                .map_err(|e| e.to_string())?;
            let mut tools = lumen_tools();
            tools.extend(self.mcp_tools(uid).await.unwrap_or_default());
            for round in 0..MAX_ROUNDS {
                let req = Request {
                    system: system.clone(),
                    messages: messages.clone(),
                    tools: tools.clone(),
                    max_tokens: None,
                };
                let engine = self.clone();
                let d2 = draft.clone();
                let snap_base = base.clone();
                let provider = llm.provider_name.clone();
                let model_now = model.clone();
                let mut on_text = move |t: &str| {
                    let mut d = d2.lock().unwrap();
                    d.push_text(t);
                    if d.last_emit.elapsed() >= EMIT_EVERY {
                        d.last_emit = Instant::now();
                        let m = ChatMessage {
                            parts: d.parts.clone(),
                            status: MessageStatus::Streaming,
                            model: Some(model_now.clone()),
                            provider: Some(provider.clone()),
                            ..snap_base.clone()
                        };
                        drop(d);
                        engine.emit_message(Some(uid), m);
                    }
                };
                let reply = tokio::select! {
                    r = llm.stream(&req, &mut on_text) => r,
                    _ = stop.notified() => return Err("stopped".to_string()),
                };
                let reply = match reply {
                    Ok(r) => r,
                    Err(LlmError::Refusal) => {
                        return Err("the model declined to answer this request".into())
                    }
                    Err(e) => return Err(e.to_string()),
                };
                usage.input_tokens += reply.usage.input_tokens;
                usage.output_tokens += reply.usage.output_tokens;
                model = reply.model.clone();
                self.record_usage(&llm, "chat", reply.usage).await;
                let mut assistant = Message {
                    role: Role::Assistant,
                    content: vec![],
                    raw: reply.raw.clone(),
                };
                if !reply.text.is_empty() {
                    assistant.content.push(Content::Text(reply.text.clone()));
                }
                if reply.stop == Stop::MaxTokens {
                    rounds.rounds.push(RawRound {
                        blocks: reply.raw.clone().unwrap_or(Value::Null),
                        results: vec![],
                    });
                    return Err("the answer was cut off (it reached the length limit)".into());
                }
                if reply.stop != Stop::ToolUse || reply.tool_calls.is_empty() {
                    rounds.rounds.push(RawRound {
                        blocks: reply.raw.clone().unwrap_or(Value::Null),
                        results: vec![],
                    });
                    return Ok(());
                }
                if round + 1 == MAX_ROUNDS {
                    return Err("stopped after too many tool calls".into());
                }
                // Run the tools.
                let mut results = vec![];
                for call in &reply.tool_calls {
                    let input = call.input.clone().unwrap_or(json!({}));
                    assistant.content.push(Content::ToolUse {
                        id: call.id.clone(),
                        name: call.name.clone(),
                        input: input.clone(),
                    });
                    {
                        let mut d = draft.lock().unwrap();
                        d.parts.push(ChatPart::Tool {
                            id: call.id.clone(),
                            name: call.name.clone(),
                            input: input.clone(),
                            output: None,
                            is_error: false,
                        });
                    }
                    self.emit_message(Some(uid), snapshot(&draft, MessageStatus::Streaming, None, None, &model));
                    let schema = tools
                        .iter()
                        .find(|t| t.name == call.name)
                        .map(|t| t.schema.clone());
                    let outcome: Result<String, String> = match (&call.input, schema) {
                        (Err(_), _) => Err("INVALID_JSON: the arguments weren't valid JSON; send them again".into()),
                        (_, None) => Err(format!("there is no tool called `{}`", call.name)),
                        (Ok(v), Some(schema)) => match validate_input(&schema, v) {
                            Err(e) => Err(format!("invalid arguments: {e}")),
                            Ok(()) => {
                                let fut = self.run_tool(uid, &call.name, v);
                                tokio::select! {
                                    r = tokio::time::timeout(TOOL_TIMEOUT, fut) => r.unwrap_or_else(|_| Err("the tool took too long".into())),
                                    _ = stop.notified() => return Err("stopped".to_string()),
                                }
                            }
                        },
                    };
                    let (output, is_error) = match outcome {
                        Ok(o) => (o, false),
                        Err(e) => (e, true),
                    };
                    {
                        let mut d = draft.lock().unwrap();
                        if let Some(ChatPart::Tool {
                            output: o,
                            is_error: ie,
                            ..
                        }) = d.parts.iter_mut().rev().find(
                            |p| matches!(p, ChatPart::Tool { id, .. } if *id == call.id),
                        ) {
                            *o = Some(truncate(&output, 4000));
                            *ie = is_error;
                        }
                    }
                    self.emit_message(Some(uid), snapshot(&draft, MessageStatus::Streaming, None, None, &model));
                    results.push((call.id.clone(), output, is_error));
                }
                rounds.rounds.push(RawRound {
                    blocks: reply.raw.clone().unwrap_or(Value::Null),
                    results: results.clone(),
                });
                messages.push(assistant);
                messages.push(Message {
                    role: Role::User,
                    content: results
                        .into_iter()
                        .map(|(id, output, is_error)| Content::ToolResult {
                            id,
                            output,
                            is_error,
                        })
                        .collect(),
                    raw: None,
                });
            }
            Ok(())
        }
        .await;

        let (status, error) = match result {
            Ok(()) => (MessageStatus::Done, None),
            Err(e) if e == "stopped" => (MessageStatus::Stopped, None),
            Err(e) => (MessageStatus::Error, Some(e)),
        };
        let fin = snapshot(&draft, status, error.clone(), Some(usage), &model);
        let raw = (llm.kind == lumen_types::ProviderKind::Anthropic && !rounds.rounds.is_empty())
            .then(|| serde_json::to_value(&rounds).ok())
            .flatten();
        let saved = self
            .db()
            .update_chat_message(
                assistant_id,
                &MessageUpdate {
                    parts: &fin.parts,
                    status,
                    error: error.as_deref(),
                    model: Some(&model),
                    provider: Some(&llm.provider_name),
                    usage: Some(usage),
                    duration_ms: fin.duration_ms,
                    raw: raw.as_ref(),
                },
            )
            .await;
        if let Err(e) = saved {
            tracing::warn!(error = %e, "could not save a chat answer");
        }
        let _ = self.db().touch_chat_session(session_id).await;
        let _ = self
            .db()
            .update_chat_session(session_id, None, Some(true))
            .await;
        self.emit_message(Some(uid), fin);
        if status == MessageStatus::Done {
            self.title_chat(uid, session_id).await;
        }
    }

    async fn run_tool(&self, uid: i64, name: &str, input: &Value) -> Result<String, String> {
        if name.starts_with("mcp_") {
            self.run_mcp_tool(uid, name, input).await
        } else {
            self.run_lumen_tool(uid, name, input).await
        }
    }

    /// Give an untitled session a short title.
    async fn title_chat(&self, uid: i64, session_id: i64) {
        let Ok(s) = self.db().chat_session(session_id).await else {
            return;
        };
        if !s.title.trim().is_empty() {
            return;
        }
        let Ok(msgs) = self.db().chat_messages(session_id).await else {
            return;
        };
        let convo: String = msgs
            .iter()
            .take(2)
            .map(|m| truncate(&text_of(&m.message.parts), 1500))
            .collect::<Vec<_>>()
            .join("\n---\n");
        if convo.trim().is_empty() {
            return;
        }
        let Ok(llm) = self.llm_for(uid, AiTask::Summary).await else {
            return;
        };
        let reply = llm
            .complete(
                "Write a short title (at most six words) for this conversation, in its language. Answer with the title only, no quotes.",
                &convo,
                2048,
            )
            .await;
        if let Ok(r) = reply {
            self.record_usage(&llm, "title", r.usage).await;
            let t: String = r
                .text
                .trim()
                .trim_matches(['"', '“', '”', '#', '*'])
                .chars()
                .take(80)
                .collect();
            if !t.is_empty() {
                let _ = self
                    .db()
                    .update_chat_session(session_id, Some(&t), None)
                    .await;
                self.emit_to(Some(uid), Event::ChatSessionsChanged);
            }
        }
    }

    /// System prompt and messages for answering `assistant_id`.
    async fn chat_request(
        &self,
        session_id: i64,
        assistant_id: i64,
        llm: &Llm,
    ) -> EngineResult<(String, Vec<Message>)> {
        let uid = llm.owner.unwrap_or_default();
        let today = chrono::Utc::now().format("%A, %-d %B %Y");
        let system = format!(
            "{}\n\nToday is {today} (UTC). Use the tools to look things up in the user's feeds \
             instead of guessing, and read an entry before summarising it. Link entries as \
             Markdown links to `/entry/ID`, e.g. [Title](/entry/42). Answer in the user's \
             language unless they ask otherwise. Use Markdown. Only subscribe, mark read or \
             star when the user asks for it.",
            self.base_system_prompt(uid).await
        );
        let stored = self.db().chat_messages(session_id).await?;
        let mut out: Vec<Message> = vec![];
        for m in stored.iter().take_while(|m| m.message.id != assistant_id) {
            let msg = match m.message.role {
                ChatRole::User => self.user_message(uid, &m.message).await?,
                ChatRole::Assistant => {
                    if m.message.parts.is_empty() {
                        continue;
                    }
                    let replayed = self.replay_rounds(m, llm);
                    if !replayed.is_empty() {
                        for r in replayed {
                            push_merged(&mut out, r);
                        }
                        continue;
                    }
                    flatten_assistant(&m.message)
                }
            };
            push_merged(&mut out, msg);
        }
        if out.first().is_some_and(|m| m.role == Role::Assistant) {
            out.remove(0);
        }
        Ok((system, out))
    }

    /// Native Anthropic rounds, if this message was written by the same model.
    fn replay_rounds(&self, m: &StoredMessage, llm: &Llm) -> Vec<Message> {
        if llm.kind != lumen_types::ProviderKind::Anthropic
            || m.message.status != MessageStatus::Done
        {
            return vec![];
        }
        let Some(rounds) = m
            .raw
            .clone()
            .and_then(|r| serde_json::from_value::<Rounds>(r).ok())
        else {
            return vec![];
        };
        if rounds.model != llm.model || rounds.rounds.iter().any(|r| r.blocks.is_null()) {
            return vec![];
        }
        let mut out = vec![];
        for r in rounds.rounds {
            out.push(Message {
                role: Role::Assistant,
                content: vec![],
                raw: Some(r.blocks),
            });
            if !r.results.is_empty() {
                out.push(Message {
                    role: Role::User,
                    content: r
                        .results
                        .into_iter()
                        .map(|(id, output, is_error)| Content::ToolResult {
                            id,
                            output,
                            is_error,
                        })
                        .collect(),
                    raw: None,
                });
            }
        }
        out
    }

    async fn user_message(&self, uid: i64, m: &ChatMessage) -> EngineResult<Message> {
        let mut content = vec![];
        let ctx = self.context_text(uid, &m.context).await?;
        if !ctx.is_empty() {
            content.push(Content::Text(ctx));
        }
        for p in &m.parts {
            match p {
                ChatPart::Attachment { id, name, mime, .. } => {
                    let Ok((_, data)) = self.db().chat_file(uid, id).await else {
                        content.push(Content::Text(format!(
                            "[attachment {name} is no longer available]"
                        )));
                        continue;
                    };
                    if mime.starts_with("image/") {
                        content.push(Content::Image {
                            mime: mime.clone(),
                            data: super::llm::b64(&data),
                        });
                    } else if mime == "application/pdf" {
                        content.push(Content::Pdf {
                            name: name.clone(),
                            data: super::llm::b64(&data),
                        });
                    } else {
                        let text = String::from_utf8_lossy(&data);
                        content.push(Content::Text(format!(
                            "<file name=\"{name}\">\n{}\n</file>",
                            truncate(&text, 100_000)
                        )));
                    }
                }
                ChatPart::Text { text } => content.push(Content::Text(text.clone())),
                ChatPart::Tool { .. } => {}
            }
        }
        Ok(Message {
            role: Role::User,
            content,
            raw: None,
        })
    }

    async fn entry_brief(&self, uid: i64, id: i64, full: bool) -> Option<String> {
        self.db().owns("entries", id, uid).await.ok()?;
        let e = self.db().entry(id).await.ok()?;
        let feed = match e.feed_id {
            Some(f) => self
                .db()
                .feed(f)
                .await
                .ok()
                .map(|f| f.display_title().to_string())
                .unwrap_or_default(),
            None => String::new(),
        };
        let date = e
            .published_at
            .and_then(chrono::DateTime::from_timestamp_millis)
            .map(|d| d.format("%Y-%m-%d").to_string())
            .unwrap_or_default();
        let title = e.title.clone().unwrap_or_else(|| "Untitled".into());
        Some(if full {
            format!(
                "<entry id=\"{}\" title=\"{}\" feed=\"{feed}\" date=\"{date}\" url=\"{}\">\n{}\n</entry>",
                e.id,
                title.replace('"', "'"),
                e.url.as_deref().unwrap_or(""),
                truncate(&super::reading::entry_text(&e), CONTEXT_ENTRY_CHARS)
            )
        } else {
            format!(
                "- [{}](/entry/{}) · {feed} · {date}{}",
                title,
                e.id,
                e.description
                    .as_deref()
                    .map(|d| format!(" — {}", truncate(d, 160)))
                    .unwrap_or_default()
            )
        })
    }

    async fn recent_list(&self, uid: i64, q: lumen_types::EntryQuery, limit: usize) -> String {
        let Ok(page) = self.db().list_entries(uid, &q).await else {
            return String::new();
        };
        let mut lines = vec![];
        for e in page.entries.iter().take(limit) {
            if let Some(b) = self.entry_brief(uid, e.id, false).await {
                lines.push(b);
            }
        }
        lines.join("\n")
    }

    /// What the context chips and @-mentions refer to, as text.
    pub(crate) async fn context_text(&self, uid: i64, c: &ChatContext) -> EngineResult<String> {
        if c.is_empty() {
            return Ok(String::new());
        }
        let filter = if c.unread_only {
            lumen_types::Filter::Unread
        } else {
            lumen_types::Filter::All
        };
        let mut parts: Vec<String> = vec![];
        if let Some(id) = c.entry_id
            && let Some(b) = self.entry_brief(uid, id, true).await
        {
            parts.push(format!("The user is reading this entry:\n{b}"));
        }
        if !c.entry_ids.is_empty() {
            let mut lines = vec![];
            for id in c.entry_ids.iter().take(100) {
                if let Some(b) = self.entry_brief(uid, *id, false).await {
                    lines.push(b);
                }
            }
            parts.push(format!(
                "Entries in the user's current timeline:\n{}",
                lines.join("\n")
            ));
        } else if let Some(fid) = c.feed_id {
            self.db().owns("feeds", fid, uid).await?;
            let name = self
                .db()
                .feed(fid)
                .await
                .map(|f| f.display_title().to_string())
                .unwrap_or_default();
            let list = self
                .recent_list(
                    uid,
                    lumen_types::EntryQuery {
                        feed_id: Some(fid),
                        filter,
                        limit: Some(30),
                        ..Default::default()
                    },
                    30,
                )
                .await;
            parts.push(format!(
                "The user is looking at the feed “{name}” (id {fid}). Recent entries:\n{list}"
            ));
        } else if let Some(fid) = c.folder_id {
            self.db().owns("folders", fid, uid).await?;
            let name = self
                .db()
                .folder(fid)
                .await
                .map(|f| f.name)
                .unwrap_or_default();
            let list = self
                .recent_list(
                    uid,
                    lumen_types::EntryQuery {
                        folder_id: Some(fid),
                        filter,
                        limit: Some(30),
                        ..Default::default()
                    },
                    30,
                )
                .await;
            parts.push(format!(
                "The user is looking at the folder “{name}” (id {fid}). Recent entries:\n{list}"
            ));
        } else if let Some(v) = c.view {
            parts.push(format!("The user is in the {} view.", v.label()));
        }
        if c.unread_only {
            parts.push("The user is only showing unread entries.".into());
        }
        for m in &c.mentions {
            match m {
                Mention::Entry { id, .. } => {
                    if let Some(b) = self.entry_brief(uid, *id, true).await {
                        parts.push(format!("Mentioned entry:\n{b}"));
                    }
                }
                Mention::Feed { id, label } => {
                    let list = self
                        .recent_list(
                            uid,
                            lumen_types::EntryQuery {
                                feed_id: Some(*id),
                                limit: Some(20),
                                ..Default::default()
                            },
                            20,
                        )
                        .await;
                    parts.push(format!(
                        "Mentioned feed “{label}” (id {id}), recent entries:\n{list}"
                    ));
                }
                Mention::Folder { id, label } => {
                    let list = self
                        .recent_list(
                            uid,
                            lumen_types::EntryQuery {
                                folder_id: Some(*id),
                                limit: Some(20),
                                ..Default::default()
                            },
                            20,
                        )
                        .await;
                    parts.push(format!(
                        "Mentioned folder “{label}” (id {id}), recent entries:\n{list}"
                    ));
                }
                Mention::View { view } => {
                    let list = self
                        .recent_list(
                            uid,
                            lumen_types::EntryQuery {
                                view: Some(*view),
                                limit: Some(20),
                                ..Default::default()
                            },
                            20,
                        )
                        .await;
                    parts.push(format!(
                        "Mentioned the {} view, recent entries:\n{list}",
                        view.label()
                    ));
                }
                Mention::Range { label, from, to } => {
                    let page = self
                        .db()
                        .list_entries(
                            uid,
                            &lumen_types::EntryQuery {
                                limit: Some(300),
                                ..Default::default()
                            },
                        )
                        .await
                        .map(|p| p.entries)
                        .unwrap_or_default();
                    let mut lines = vec![];
                    for e in page
                        .iter()
                        .filter(|e| {
                            let t = e.published_at.unwrap_or(e.inserted_at);
                            t >= *from && t < *to
                        })
                        .take(60)
                    {
                        if let Some(b) = self.entry_brief(uid, e.id, false).await {
                            lines.push(b);
                        }
                    }
                    parts.push(format!("Entries from “{label}”:\n{}", lines.join("\n")));
                }
            }
        }
        Ok(format!("<context>\n{}\n</context>", parts.join("\n\n")))
    }
}

/// An assistant message as plain text (for other providers or models).
fn flatten_assistant(m: &ChatMessage) -> Message {
    let mut text = String::new();
    for p in &m.parts {
        match p {
            ChatPart::Text { text: t } => {
                if !text.is_empty() {
                    text.push_str("\n\n");
                }
                text.push_str(t);
            }
            ChatPart::Tool {
                name,
                input,
                output,
                is_error,
                ..
            } => {
                text.push_str(&format!(
                    "\n\n[{} `{name}` {input} → {}]",
                    if *is_error { "Failed" } else { "Used" },
                    truncate(output.as_deref().unwrap_or(""), 600)
                ));
            }
            ChatPart::Attachment { .. } => {}
        }
    }
    if text.trim().is_empty() {
        text = "(no answer)".into();
    }
    Message {
        role: Role::Assistant,
        content: vec![Content::Text(text.trim().to_string())],
        raw: None,
    }
}

/// Append, merging consecutive messages of the same role.
fn push_merged(out: &mut Vec<Message>, m: Message) {
    if let Some(last) = out.last_mut()
        && last.role == m.role
        && last.raw.is_none()
        && m.raw.is_none()
    {
        last.content.extend(m.content);
        return;
    }
    out.push(m);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markdown_export_and_flattening() {
        let m = ChatMessage {
            id: 1,
            session_id: 1,
            role: ChatRole::Assistant,
            parts: vec![
                ChatPart::Text {
                    text: "Looking.".into(),
                },
                ChatPart::Tool {
                    id: "t".into(),
                    name: "search_entries".into(),
                    input: json!({"query": "rust"}),
                    output: Some("{\"results\":[]}".into()),
                    is_error: false,
                },
                ChatPart::Text {
                    text: "Nothing found.".into(),
                },
            ],
            context: Default::default(),
            html: String::new(),
            status: MessageStatus::Done,
            error: None,
            model: None,
            provider: None,
            usage: None,
            duration_ms: None,
            created_at: 0,
        };
        let flat = flatten_assistant(&m);
        let Content::Text(t) = &flat.content[0] else {
            panic!()
        };
        assert!(t.contains("Used `search_entries`") && t.ends_with("Nothing found."));
        let md = to_markdown(&ChatThread {
            session: ChatSession {
                id: 1,
                title: "T".into(),
                kind: SessionKind::Chat,
                task_id: None,
                unread: false,
                created_at: 0,
                updated_at: 0,
            },
            messages: vec![m],
        });
        assert!(md.starts_with("# T\n\n## Assistant"));
        assert!(md.contains("> Used `search_entries`"));
        let mut out = vec![Message::user("a")];
        push_merged(&mut out, Message::user("b"));
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].content.len(), 2);
    }
}
