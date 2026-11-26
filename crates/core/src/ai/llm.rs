//! Talking to model providers. Two wire protocols cover every provider kind:
//! Anthropic's Messages API (native) and the OpenAI chat-completions API
//! (OpenAI, Google's OpenAI-compatible endpoint, OpenRouter, Ollama and any
//! compatible server). Every request streams, so long answers never hit a
//! request timeout, and one code path serves both chat and one-shot calls.

use std::time::Duration;

use base64::Engine as _;
use futures::StreamExt;
use lumen_types::{HeaderPair, ProviderKind, Usage};
use serde_json::{Value, json};

/// The Anthropic API version this client speaks.
const ANTHROPIC_VERSION: &str = "2026-10-21";
/// Server-side refusal fallbacks (on a policy decline the API re-runs the
/// request on a fallback model inside the same call).
const FALLBACK_BETA: &str = "server-side-fallback-2026-07-01";
/// Models that accept `fallbacks: "default"`.
const FALLBACK_MODELS: &[&str] = &[
    "claude-fable-5-2",
    "claude-fable-5-1",
    "claude-opus-5-5",
    "claude-opus-5",
    "claude-sonnet-5-5",
];

#[derive(Debug, thiserror::Error)]
pub enum LlmError {
    #[error("{0}")]
    Http(String),
    #[error("{provider} answered {status}: {message}")]
    Api {
        provider: String,
        status: u16,
        message: String,
    },
    #[error("the model declined to answer this request")]
    Refusal,
    #[error("unexpected answer from the provider: {0}")]
    Protocol(String),
}

impl From<reqwest::Error> for LlmError {
    fn from(e: reqwest::Error) -> Self {
        let mut msg = e.to_string();
        let mut src = std::error::Error::source(&e);
        while let Some(s) = src {
            msg = format!("{msg}: {s}");
            src = s.source();
        }
        LlmError::Http(msg)
    }
}

pub type LlmResult<T> = Result<T, LlmError>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    User,
    Assistant,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Content {
    Text(String),
    /// Base64 image data.
    Image {
        mime: String,
        data: String,
    },
    /// Base64 PDF data.
    Pdf {
        name: String,
        data: String,
    },
    ToolUse {
        id: String,
        name: String,
        input: Value,
    },
    ToolResult {
        id: String,
        output: String,
        is_error: bool,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct Message {
    pub role: Role,
    pub content: Vec<Content>,
    /// Provider-native assistant blocks (Anthropic: thinking, text, tool_use,
    /// fallback…) to replay unchanged instead of `content`.
    pub raw: Option<Value>,
}

impl Message {
    pub fn user(text: impl Into<String>) -> Self {
        Message {
            role: Role::User,
            content: vec![Content::Text(text.into())],
            raw: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Tool {
    pub name: String,
    pub description: String,
    pub schema: Value,
}

#[derive(Debug, Clone, Default)]
pub struct Request {
    pub system: String,
    pub messages: Vec<Message>,
    pub tools: Vec<Tool>,
    /// `None`: a generous default for the model.
    pub max_tokens: Option<u32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stop {
    End,
    ToolUse,
    MaxTokens,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ToolCall {
    pub id: String,
    pub name: String,
    /// `Err` holds the raw text when the arguments weren't valid JSON.
    pub input: Result<Value, String>,
}

#[derive(Debug, Clone)]
pub struct Reply {
    pub text: String,
    pub tool_calls: Vec<ToolCall>,
    /// Native blocks to replay (Anthropic).
    pub raw: Option<Value>,
    pub usage: Usage,
    pub stop: Stop,
    /// The model that answered (may differ after a fallback).
    pub model: String,
}

/// A configured provider and model.
#[derive(Clone)]
pub struct Llm {
    pub kind: ProviderKind,
    /// The user whose provider this is (token use is logged for them).
    pub owner: Option<i64>,
    pub provider_name: String,
    pub model: String,
    base: String,
    key: Option<String>,
    headers: Vec<HeaderPair>,
    client: reqwest::Client,
}

impl std::fmt::Debug for Llm {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Llm")
            .field("kind", &self.kind)
            .field("model", &self.model)
            .field("base", &self.base)
            .finish_non_exhaustive()
    }
}

pub fn build_client() -> reqwest::Client {
    reqwest::Client::builder()
        .user_agent(concat!("Lumen/", env!("CARGO_PKG_VERSION")))
        .connect_timeout(Duration::from_secs(15))
        .read_timeout(Duration::from_secs(180))
        .redirect(crate::net::redirect_policy(5))
        .dns_resolver(crate::net::resolver())
        .build()
        .expect("the AI HTTP client builds")
}

fn api_error(provider: &str, status: u16, body: &str) -> LlmError {
    let v: Option<Value> = serde_json::from_str(body).ok();
    let message = v
        .as_ref()
        .and_then(|v| {
            v.pointer("/error/message")
                .or_else(|| v.get("error").filter(|e| e.is_string()))
                .or_else(|| v.get("message"))
                .or_else(|| v.get("detail"))
        })
        .and_then(Value::as_str)
        .map(String::from)
        .unwrap_or_else(|| {
            let t = body.trim();
            if t.is_empty() {
                "no details".into()
            } else {
                t.chars().take(300).collect()
            }
        });
    LlmError::Api {
        provider: provider.to_string(),
        status,
        message,
    }
}

/// A server-sent event.
#[derive(Debug, Default, PartialEq)]
struct Sse {
    event: String,
    data: String,
}

/// Most bytes read from one streamed answer.
const STREAM_LIMIT: usize = 64 * 1024 * 1024;

/// Incremental SSE parser.
#[derive(Default)]
struct SseParser {
    buf: String,
}

impl SseParser {
    fn push(&mut self, chunk: &[u8]) -> Vec<Sse> {
        self.buf.push_str(&String::from_utf8_lossy(chunk));
        // One unfinished event this large is not a real answer: drop it.
        if self.buf.len() > 8 * 1024 * 1024 {
            self.buf.clear();
            return vec![];
        }
        if self.buf.contains('\r') {
            self.buf = self.buf.replace("\r\n", "\n").replace('\r', "\n");
        }
        let mut out = vec![];
        while let Some(i) = self.buf.find("\n\n") {
            let block: String = self.buf.drain(..i + 2).collect();
            let mut ev = Sse::default();
            for line in block.lines() {
                if let Some(v) = line.strip_prefix("event:") {
                    ev.event = v.trim().to_string();
                } else if let Some(v) = line.strip_prefix("data:") {
                    if !ev.data.is_empty() {
                        ev.data.push('\n');
                    }
                    ev.data.push_str(v.strip_prefix(' ').unwrap_or(v));
                }
            }
            if !ev.data.is_empty() || !ev.event.is_empty() {
                out.push(ev);
            }
        }
        out
    }
}

fn is_old_claude(model: &str) -> bool {
    model.contains("claude-3") || model.contains("claude-2") || model.contains("claude-instant")
}

impl Llm {
    pub fn new(
        kind: ProviderKind,
        provider_name: String,
        base: String,
        key: Option<String>,
        headers: Vec<HeaderPair>,
        model: String,
        client: reqwest::Client,
    ) -> Self {
        Llm {
            kind,
            owner: None,
            provider_name,
            model,
            base: base.trim_end_matches('/').to_string(),
            key: key.filter(|k| !k.trim().is_empty()),
            headers,
            client,
        }
    }

    fn with_headers(&self, mut req: reqwest::RequestBuilder) -> reqwest::RequestBuilder {
        for h in &self.headers {
            req = req.header(h.name.as_str(), h.value.as_str());
        }
        req
    }

    fn anthropic_base(&self) -> &str {
        self.base.strip_suffix("/v1").unwrap_or(&self.base)
    }

    fn openai_request(&self, path: &str) -> reqwest::RequestBuilder {
        let mut req = self.client.post(format!("{}{path}", self.base));
        if let Some(k) = &self.key {
            req = req.bearer_auth(k);
        }
        if self.kind == ProviderKind::OpenRouter {
            req = req
                .header("HTTP-Referer", "https://github.com/S1ngularitarians/lumen")
                .header("X-Title", "Lumen");
        }
        self.with_headers(req)
    }

    /// The models the provider offers.
    pub async fn list_models(&self) -> LlmResult<Vec<String>> {
        let req = if self.kind == ProviderKind::Anthropic {
            let mut r = self
                .client
                .get(format!("{}/v1/models?limit=1000", self.anthropic_base()))
                .header("anthropic-version", ANTHROPIC_VERSION);
            if let Some(k) = &self.key {
                r = r.header("x-api-key", k);
            }
            self.with_headers(r)
        } else {
            let mut r = self.client.get(format!("{}/models", self.base));
            if let Some(k) = &self.key {
                r = r.bearer_auth(k);
            }
            self.with_headers(r)
        };
        let resp = req.timeout(Duration::from_secs(30)).send().await?;
        let status = resp.status().as_u16();
        let body = crate::net::text_limited(resp, crate::net::BODY_LIMIT).await?;
        if !(200..300).contains(&status) {
            return Err(api_error(&self.provider_name, status, &body));
        }
        let v: Value =
            serde_json::from_str(&body).map_err(|e| LlmError::Protocol(e.to_string()))?;
        let mut ids: Vec<String> = v
            .get("data")
            .or_else(|| v.get("models"))
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(|m| {
                        m.get("id")
                            .or_else(|| m.get("name"))
                            .and_then(Value::as_str)
                            .map(|s| s.trim_start_matches("models/").to_string())
                    })
                    .collect()
            })
            .unwrap_or_default();
        ids.sort();
        ids.dedup();
        Ok(ids)
    }

    /// Stream a reply; `on_text` sees each piece of text as it arrives.
    pub async fn stream(
        &self,
        req: &Request,
        on_text: &mut (dyn FnMut(&str) + Send),
    ) -> LlmResult<Reply> {
        match self.kind {
            ProviderKind::Anthropic => self.stream_anthropic(req, on_text).await,
            _ => self.stream_openai(req, on_text).await,
        }
    }

    /// One-shot completion (still streamed underneath).
    pub async fn complete(&self, system: &str, user: &str, max_tokens: u32) -> LlmResult<Reply> {
        let req = Request {
            system: system.to_string(),
            messages: vec![Message::user(user)],
            tools: vec![],
            max_tokens: Some(max_tokens),
        };
        self.stream(&req, &mut |_| {}).await
    }

    // ── Anthropic ──────────────────────────────────────────────────────────

    fn anthropic_body(&self, req: &Request) -> Value {
        let messages: Vec<Value> = req.messages.iter().map(anthropic_message).collect();
        let max_tokens = req.max_tokens.unwrap_or(if is_old_claude(&self.model) {
            8192
        } else {
            64000
        });
        let mut body = json!({
            "model": self.model,
            "max_tokens": max_tokens,
            "stream": true,
            "messages": messages,
            // Cache the stable prefix (system prompt, tools, earlier turns).
            "cache_control": {"type": "ephemeral"},
        });
        if !req.system.trim().is_empty() {
            body["system"] = json!(req.system);
        }
        if !req.tools.is_empty() {
            body["tools"] = req
                .tools
                .iter()
                .map(|t| {
                    json!({
                        "name": t.name,
                        "description": t.description,
                        "input_schema": t.schema,
                        "eager_input_streaming": true,
                    })
                })
                .collect();
        }
        if FALLBACK_MODELS.contains(&self.model.as_str()) {
            body["fallbacks"] = json!("default");
        }
        body
    }

    async fn stream_anthropic(
        &self,
        req: &Request,
        on_text: &mut (dyn FnMut(&str) + Send),
    ) -> LlmResult<Reply> {
        let body = self.anthropic_body(req);
        let mut r = self
            .client
            .post(format!("{}/v1/messages", self.anthropic_base()))
            .header("anthropic-version", ANTHROPIC_VERSION)
            .json(&body);
        if body.get("fallbacks").is_some() {
            r = r.header("anthropic-beta", FALLBACK_BETA);
        }
        if let Some(k) = &self.key {
            r = r.header("x-api-key", k);
        }
        let resp = self.with_headers(r).send().await?;
        let status = resp.status().as_u16();
        if !(200..300).contains(&status) {
            let body = crate::net::text_limited(resp, 64 * 1024)
                .await
                .unwrap_or_default();
            return Err(api_error(&self.provider_name, status, &body));
        }
        let mut acc = AnthropicAcc {
            model: self.model.clone(),
            ..Default::default()
        };
        let mut parser = SseParser::default();
        let mut stream = resp.bytes_stream();
        let mut total = 0usize;
        while let Some(chunk) = stream.next().await {
            let chunk = chunk?;
            // A stream that never ends is cut off rather than buffered forever.
            total += chunk.len();
            if total > STREAM_LIMIT {
                break;
            }
            for ev in parser.push(&chunk) {
                if acc.handle(&ev, on_text)? {
                    return acc.finish();
                }
            }
        }
        acc.finish()
    }

    // ── OpenAI-compatible ──────────────────────────────────────────────────

    fn openai_body(&self, req: &Request) -> Value {
        let mut messages = vec![];
        if !req.system.trim().is_empty() {
            messages.push(json!({"role": "system", "content": req.system}));
        }
        for m in &req.messages {
            openai_messages(m, &mut messages);
        }
        let mut body = json!({
            "model": self.model,
            "messages": messages,
            "stream": true,
            "stream_options": {"include_usage": true},
        });
        if let Some(n) = req.max_tokens {
            let key = if self.kind == ProviderKind::OpenAi {
                "max_completion_tokens"
            } else {
                "max_tokens"
            };
            body[key] = json!(n);
        }
        if !req.tools.is_empty() {
            body["tools"] = req
                .tools
                .iter()
                .map(|t| {
                    json!({
                        "type": "function",
                        "function": {
                            "name": t.name,
                            "description": t.description,
                            "parameters": t.schema,
                        }
                    })
                })
                .collect();
        }
        body
    }

    async fn stream_openai(
        &self,
        req: &Request,
        on_text: &mut (dyn FnMut(&str) + Send),
    ) -> LlmResult<Reply> {
        let resp = self
            .openai_request("/chat/completions")
            .json(&self.openai_body(req))
            .send()
            .await?;
        let status = resp.status().as_u16();
        if !(200..300).contains(&status) {
            let body = crate::net::text_limited(resp, 64 * 1024)
                .await
                .unwrap_or_default();
            return Err(api_error(&self.provider_name, status, &body));
        }
        let mut acc = OpenAiAcc {
            model: self.model.clone(),
            ..Default::default()
        };
        let mut parser = SseParser::default();
        let mut stream = resp.bytes_stream();
        let mut total = 0usize;
        'outer: while let Some(chunk) = stream.next().await {
            let chunk = chunk?;
            total += chunk.len();
            if total > STREAM_LIMIT {
                break;
            }
            for ev in parser.push(&chunk) {
                if ev.data.trim() == "[DONE]" {
                    break 'outer;
                }
                acc.handle(&ev.data, on_text)?;
            }
        }
        acc.finish()
    }

    // ── Embeddings and speech ──────────────────────────────────────────────

    pub async fn embed(&self, inputs: &[String]) -> LlmResult<(Vec<Vec<f32>>, Usage)> {
        if !self.kind.has_embeddings() {
            return Err(LlmError::Protocol(format!(
                "{} has no embeddings endpoint",
                self.kind.label()
            )));
        }
        let resp = self
            .openai_request("/embeddings")
            .timeout(Duration::from_secs(120))
            .json(&json!({"model": self.model, "input": inputs}))
            .send()
            .await?;
        let status = resp.status().as_u16();
        let body = crate::net::text_limited(resp, crate::net::BODY_LIMIT).await?;
        if !(200..300).contains(&status) {
            return Err(api_error(&self.provider_name, status, &body));
        }
        let v: Value =
            serde_json::from_str(&body).map_err(|e| LlmError::Protocol(e.to_string()))?;
        let mut rows: Vec<(usize, Vec<f32>)> = v
            .get("data")
            .and_then(Value::as_array)
            .ok_or_else(|| LlmError::Protocol("no `data` in the embeddings answer".into()))?
            .iter()
            .enumerate()
            .map(|(i, d)| {
                let idx = d
                    .get("index")
                    .and_then(Value::as_u64)
                    .map_or(i, |x| x as usize);
                let vec = d
                    .get("embedding")
                    .and_then(Value::as_array)
                    .map(|a| {
                        a.iter()
                            .filter_map(Value::as_f64)
                            .map(|x| x as f32)
                            .collect()
                    })
                    .unwrap_or_default();
                (idx, vec)
            })
            .collect();
        rows.sort_by_key(|r| r.0);
        if rows.len() != inputs.len() || rows.iter().any(|r| r.1.is_empty()) {
            return Err(LlmError::Protocol(
                "the embeddings answer doesn't match the inputs".into(),
            ));
        }
        let usage = Usage {
            input_tokens: v
                .pointer("/usage/prompt_tokens")
                .and_then(Value::as_u64)
                .unwrap_or(0),
            output_tokens: 0,
        };
        Ok((rows.into_iter().map(|r| r.1).collect(), usage))
    }

    /// Speech to text (OpenAI-compatible `/audio/transcriptions`); returns WebVTT.
    pub async fn transcribe(
        &self,
        audio: Vec<u8>,
        file_name: &str,
        mime: &str,
    ) -> LlmResult<String> {
        let part = reqwest::multipart::Part::bytes(audio)
            .file_name(file_name.to_string())
            .mime_str(mime)
            .map_err(|e| LlmError::Protocol(e.to_string()))?;
        let form = reqwest::multipart::Form::new()
            .text("model", self.model.clone())
            .text("response_format", "vtt")
            .part("file", part);
        let resp = self
            .openai_request("/audio/transcriptions")
            .timeout(Duration::from_secs(1800))
            .multipart(form)
            .send()
            .await?;
        let status = resp.status().as_u16();
        let body = crate::net::text_limited(resp, crate::net::BODY_LIMIT).await?;
        if !(200..300).contains(&status) {
            return Err(api_error(&self.provider_name, status, &body));
        }
        // Some servers wrap the text in JSON even when asked for VTT.
        if let Ok(v) = serde_json::from_str::<Value>(&body)
            && let Some(t) = v.get("text").and_then(Value::as_str)
        {
            return Ok(t.to_string());
        }
        Ok(body)
    }

    /// Text to speech (OpenAI-compatible `/audio/speech`); returns MP3 bytes.
    pub async fn speech(&self, voice: &str, text: &str) -> LlmResult<Vec<u8>> {
        let resp = self
            .openai_request("/audio/speech")
            .timeout(Duration::from_secs(300))
            .json(&json!({
                "model": self.model,
                "voice": if voice.trim().is_empty() { "alloy" } else { voice.trim() },
                "input": text,
                "response_format": "mp3",
            }))
            .send()
            .await?;
        let status = resp.status().as_u16();
        if !(200..300).contains(&status) {
            let body = crate::net::text_limited(resp, 64 * 1024)
                .await
                .unwrap_or_default();
            return Err(api_error(&self.provider_name, status, &body));
        }
        Ok(crate::net::bytes_limited(resp, 64 * 1024 * 1024).await?)
    }
}

// ── Anthropic wire format ───────────────────────────────────────────────────

fn anthropic_message(m: &Message) -> Value {
    let role = match m.role {
        Role::User => "user",
        Role::Assistant => "assistant",
    };
    if let (Role::Assistant, Some(raw)) = (m.role, &m.raw) {
        return json!({"role": role, "content": echo_blocks(raw)});
    }
    let content: Vec<Value> = m
        .content
        .iter()
        .map(|c| match c {
            Content::Text(t) => json!({"type": "text", "text": t}),
            Content::Image { mime, data } => json!({
                "type": "image",
                "source": {"type": "base64", "media_type": mime, "data": data},
            }),
            Content::Pdf { data, .. } => json!({
                "type": "document",
                "source": {"type": "base64", "media_type": "application/pdf", "data": data},
            }),
            Content::ToolUse { id, name, input } => {
                json!({"type": "tool_use", "id": id, "name": name, "input": input})
            }
            Content::ToolResult {
                id,
                output,
                is_error,
            } => json!({
                "type": "tool_result",
                "tool_use_id": id,
                "content": output,
                "is_error": is_error,
            }),
        })
        .collect();
    json!({"role": role, "content": content})
}

/// Blocks to send back for an assistant turn. After a mid-output fallback,
/// thinking, tool_use and other model-internal blocks *before* the last
/// `fallback` block are omitted; the fallback block itself stays in place.
pub fn echo_blocks(raw: &Value) -> Value {
    let Some(blocks) = raw.as_array() else {
        return raw.clone();
    };
    let last_fallback = blocks
        .iter()
        .rposition(|b| b.get("type").and_then(Value::as_str) == Some("fallback"));
    let Some(boundary) = last_fallback else {
        return raw.clone();
    };
    let out: Vec<Value> = blocks
        .iter()
        .enumerate()
        .filter(|(i, b)| {
            *i >= boundary
                || matches!(
                    b.get("type").and_then(Value::as_str),
                    Some("text" | "fallback")
                )
        })
        .map(|(_, b)| b.clone())
        .collect();
    Value::Array(out)
}

#[derive(Default)]
struct AnthropicAcc {
    model: String,
    /// Content blocks as they will be replayed.
    blocks: Vec<Value>,
    /// Partial JSON of tool_use inputs, by block index.
    partial: std::collections::HashMap<usize, String>,
    text: String,
    usage: Usage,
    stop: Option<String>,
}

impl AnthropicAcc {
    /// Returns `true` at the end of the message.
    fn handle(&mut self, ev: &Sse, on_text: &mut (dyn FnMut(&str) + Send)) -> LlmResult<bool> {
        let v: Value = match serde_json::from_str(&ev.data) {
            Ok(v) => v,
            Err(_) => return Ok(false),
        };
        let kind = v.get("type").and_then(Value::as_str).unwrap_or(&ev.event);
        match kind {
            "message_start" => {
                if let Some(m) = v.pointer("/message/model").and_then(Value::as_str) {
                    self.model = m.to_string();
                }
                let u = |k: &str| {
                    v.pointer(&format!("/message/usage/{k}"))
                        .and_then(Value::as_u64)
                        .unwrap_or(0)
                };
                self.usage.input_tokens = u("input_tokens")
                    + u("cache_creation_input_tokens")
                    + u("cache_read_input_tokens");
            }
            "content_block_start" => {
                let idx = v.get("index").and_then(Value::as_u64).unwrap_or(0) as usize;
                let block = v.get("content_block").cloned().unwrap_or(json!({}));
                while self.blocks.len() <= idx {
                    self.blocks.push(Value::Null);
                }
                if block.get("type").and_then(Value::as_str) == Some("tool_use") {
                    self.partial.insert(idx, String::new());
                }
                self.blocks[idx] = block;
            }
            "content_block_delta" => {
                let idx = v.get("index").and_then(Value::as_u64).unwrap_or(0) as usize;
                let Some(delta) = v.get("delta") else {
                    return Ok(false);
                };
                let Some(block) = self.blocks.get_mut(idx) else {
                    return Ok(false);
                };
                match delta.get("type").and_then(Value::as_str) {
                    Some("text_delta") => {
                        let t = delta.get("text").and_then(Value::as_str).unwrap_or("");
                        append_str(block, "text", t);
                        self.text.push_str(t);
                        on_text(t);
                    }
                    Some("input_json_delta") => {
                        let t = delta
                            .get("partial_json")
                            .and_then(Value::as_str)
                            .unwrap_or("");
                        self.partial.entry(idx).or_default().push_str(t);
                    }
                    Some("thinking_delta") => {
                        let t = delta.get("thinking").and_then(Value::as_str).unwrap_or("");
                        append_str(block, "thinking", t);
                    }
                    Some("signature_delta") => {
                        let t = delta.get("signature").and_then(Value::as_str).unwrap_or("");
                        append_str(block, "signature", t);
                    }
                    Some("citations_delta") => {}
                    _ => {}
                }
            }
            "content_block_stop" => {
                let idx = v.get("index").and_then(Value::as_u64).unwrap_or(0) as usize;
                if let (Some(raw), Some(block)) =
                    (self.partial.remove(&idx), self.blocks.get_mut(idx))
                {
                    let input = if raw.trim().is_empty() {
                        Ok(json!({}))
                    } else {
                        serde_json::from_str::<Value>(&raw).map_err(|_| raw.clone())
                    };
                    match input {
                        Ok(i) => block["input"] = i,
                        Err(raw) => {
                            block["input"] = json!({});
                            block["_invalid_input"] = json!(raw);
                        }
                    }
                }
            }
            "message_delta" => {
                if let Some(s) = v.pointer("/delta/stop_reason").and_then(Value::as_str) {
                    self.stop = Some(s.to_string());
                }
                if let Some(n) = v.pointer("/usage/output_tokens").and_then(Value::as_u64) {
                    self.usage.output_tokens = n;
                }
            }
            "message_stop" => return Ok(true),
            "error" => {
                let msg = v
                    .pointer("/error/message")
                    .and_then(Value::as_str)
                    .unwrap_or("stream error");
                return Err(LlmError::Api {
                    provider: "Anthropic".into(),
                    status: 0,
                    message: msg.to_string(),
                });
            }
            _ => {}
        }
        Ok(false)
    }

    fn finish(mut self) -> LlmResult<Reply> {
        let stop = match self.stop.as_deref() {
            Some("refusal") => return Err(LlmError::Refusal),
            Some("tool_use") => Stop::ToolUse,
            Some("max_tokens") => Stop::MaxTokens,
            Some(_) => Stop::End,
            None if self.blocks.is_empty() => {
                return Err(LlmError::Protocol(
                    "the stream ended without an answer".into(),
                ));
            }
            None => Stop::End,
        };
        self.blocks.retain(|b| !b.is_null());
        // Tool calls after the last fallback boundary are the live ones.
        let boundary = self
            .blocks
            .iter()
            .rposition(|b| b.get("type").and_then(Value::as_str) == Some("fallback"))
            .map_or(0, |i| i + 1);
        let tool_calls = self.blocks[boundary..]
            .iter()
            .filter(|b| b.get("type").and_then(Value::as_str) == Some("tool_use"))
            .map(|b| ToolCall {
                id: b["id"].as_str().unwrap_or_default().to_string(),
                name: b["name"].as_str().unwrap_or_default().to_string(),
                input: match b.get("_invalid_input").and_then(Value::as_str) {
                    Some(raw) => Err(raw.to_string()),
                    None => Ok(b.get("input").cloned().unwrap_or(json!({}))),
                },
            })
            .collect();
        for b in &mut self.blocks {
            if let Some(o) = b.as_object_mut() {
                o.remove("_invalid_input");
            }
        }
        Ok(Reply {
            text: self.text,
            tool_calls,
            raw: Some(Value::Array(self.blocks)),
            usage: self.usage,
            stop,
            model: self.model,
        })
    }
}

fn append_str(block: &mut Value, key: &str, t: &str) {
    let cur = block.get(key).and_then(Value::as_str).unwrap_or("");
    block[key] = json!(format!("{cur}{t}"));
}

// ── OpenAI wire format ──────────────────────────────────────────────────────

fn openai_messages(m: &Message, out: &mut Vec<Value>) {
    match m.role {
        Role::Assistant => {
            let text: String = m
                .content
                .iter()
                .filter_map(|c| match c {
                    Content::Text(t) => Some(t.as_str()),
                    _ => None,
                })
                .collect::<Vec<_>>()
                .join("\n");
            let calls: Vec<Value> = m
                .content
                .iter()
                .filter_map(|c| match c {
                    Content::ToolUse { id, name, input } => Some(json!({
                        "id": id,
                        "type": "function",
                        "function": {"name": name, "arguments": input.to_string()},
                    })),
                    _ => None,
                })
                .collect();
            let mut msg = json!({"role": "assistant", "content": if text.is_empty() { Value::Null } else { json!(text) }});
            if !calls.is_empty() {
                msg["tool_calls"] = Value::Array(calls);
            }
            out.push(msg);
        }
        Role::User => {
            // Tool results become `tool` messages; the rest one user message.
            let mut parts = vec![];
            for c in &m.content {
                match c {
                    Content::ToolResult {
                        id,
                        output,
                        is_error,
                    } => out.push(json!({
                        "role": "tool",
                        "tool_call_id": id,
                        "content": if *is_error { format!("Error: {output}") } else { output.clone() },
                    })),
                    Content::Text(t) => parts.push(json!({"type": "text", "text": t})),
                    Content::Image { mime, data } => parts.push(json!({
                        "type": "image_url",
                        "image_url": {"url": format!("data:{mime};base64,{data}")},
                    })),
                    Content::Pdf { name, data } => parts.push(json!({
                        "type": "file",
                        "file": {"filename": name, "file_data": format!("data:application/pdf;base64,{data}")},
                    })),
                    Content::ToolUse { .. } => {}
                }
            }
            if parts.is_empty() {
                return;
            }
            let only_text = parts.len() == 1 && parts[0]["type"] == "text";
            out.push(if only_text {
                json!({"role": "user", "content": parts[0]["text"]})
            } else {
                json!({"role": "user", "content": parts})
            });
        }
    }
}

#[derive(Default)]
struct OpenAiAcc {
    model: String,
    text: String,
    /// (id, name, arguments) by index.
    calls: Vec<(String, String, String)>,
    usage: Usage,
    finish: Option<String>,
}

impl OpenAiAcc {
    fn handle(&mut self, data: &str, on_text: &mut (dyn FnMut(&str) + Send)) -> LlmResult<()> {
        let Ok(v) = serde_json::from_str::<Value>(data) else {
            return Ok(());
        };
        if let Some(e) = v.get("error") {
            let msg = e
                .get("message")
                .and_then(Value::as_str)
                .or(e.as_str())
                .unwrap_or("stream error");
            return Err(LlmError::Protocol(msg.to_string()));
        }
        if let Some(m) = v.get("model").and_then(Value::as_str) {
            self.model = m.to_string();
        }
        if let Some(u) = v.get("usage").filter(|u| u.is_object()) {
            self.usage.input_tokens = u.get("prompt_tokens").and_then(Value::as_u64).unwrap_or(0);
            self.usage.output_tokens = u
                .get("completion_tokens")
                .and_then(Value::as_u64)
                .unwrap_or(0);
        }
        let Some(choice) = v.pointer("/choices/0") else {
            return Ok(());
        };
        if let Some(f) = choice.get("finish_reason").and_then(Value::as_str) {
            self.finish = Some(f.to_string());
        }
        let Some(delta) = choice.get("delta") else {
            return Ok(());
        };
        if let Some(t) = delta.get("content").and_then(Value::as_str)
            && !t.is_empty()
        {
            self.text.push_str(t);
            on_text(t);
        }
        if let Some(calls) = delta.get("tool_calls").and_then(Value::as_array) {
            for (n, c) in calls.iter().enumerate() {
                let idx = c
                    .get("index")
                    .and_then(Value::as_u64)
                    .map_or(n, |i| i as usize);
                while self.calls.len() <= idx {
                    self.calls.push(Default::default());
                }
                let slot = &mut self.calls[idx];
                if let Some(id) = c.get("id").and_then(Value::as_str) {
                    slot.0 = id.to_string();
                }
                if let Some(name) = c.pointer("/function/name").and_then(Value::as_str) {
                    slot.1.push_str(name);
                }
                if let Some(args) = c.pointer("/function/arguments").and_then(Value::as_str) {
                    slot.2.push_str(args);
                }
            }
        }
        Ok(())
    }

    fn finish(self) -> LlmResult<Reply> {
        if self.finish.as_deref() == Some("content_filter") && self.text.is_empty() {
            return Err(LlmError::Refusal);
        }
        if self.finish.is_none() && self.text.is_empty() && self.calls.is_empty() {
            return Err(LlmError::Protocol(
                "the stream ended without an answer".into(),
            ));
        }
        let tool_calls: Vec<ToolCall> = self
            .calls
            .into_iter()
            .filter(|c| !c.1.is_empty())
            .enumerate()
            .map(|(i, (id, name, args))| ToolCall {
                id: if id.is_empty() {
                    format!("call_{i}")
                } else {
                    id
                },
                name,
                input: if args.trim().is_empty() {
                    Ok(json!({}))
                } else {
                    serde_json::from_str(&args).map_err(|_| args)
                },
            })
            .collect();
        let stop = if !tool_calls.is_empty() {
            Stop::ToolUse
        } else if self.finish.as_deref() == Some("length") {
            Stop::MaxTokens
        } else {
            Stop::End
        };
        Ok(Reply {
            text: self.text,
            tool_calls,
            raw: None,
            usage: self.usage,
            stop,
            model: self.model,
        })
    }
}

/// Base64-encode bytes for image or PDF content.
pub fn b64(data: &[u8]) -> String {
    base64::engine::general_purpose::STANDARD.encode(data)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn feed_anthropic(events: &[(&str, Value)]) -> LlmResult<Reply> {
        let mut acc = AnthropicAcc::default();
        let mut seen = String::new();
        for (e, v) in events {
            let ev = Sse {
                event: e.to_string(),
                data: v.to_string(),
            };
            if acc.handle(&ev, &mut |t| seen.push_str(t))? {
                break;
            }
        }
        let r = acc.finish()?;
        assert_eq!(seen, r.text);
        Ok(r)
    }

    #[test]
    fn sse_parser_handles_split_chunks() {
        let mut p = SseParser::default();
        assert!(p.push(b"event: a\r\ndata: {\"x\"").is_empty());
        let evs = p.push(b":1}\r\n\r\ndata: two\n\n");
        assert_eq!(
            evs,
            vec![
                Sse {
                    event: "a".into(),
                    data: "{\"x\":1}".into()
                },
                Sse {
                    event: String::new(),
                    data: "two".into()
                }
            ]
        );
    }

    #[test]
    fn anthropic_stream_with_thinking_and_tools() {
        let r = feed_anthropic(&[
            ("message_start", json!({"type":"message_start","message":{"model":"claude-opus-5-5","usage":{"input_tokens":10,"cache_read_input_tokens":5}}})),
            ("content_block_start", json!({"type":"content_block_start","index":0,"content_block":{"type":"thinking","thinking":""}})),
            ("content_block_delta", json!({"type":"content_block_delta","index":0,"delta":{"type":"signature_delta","signature":"sig"}})),
            ("content_block_stop", json!({"type":"content_block_stop","index":0})),
            ("content_block_start", json!({"type":"content_block_start","index":1,"content_block":{"type":"text","text":""}})),
            ("content_block_delta", json!({"type":"content_block_delta","index":1,"delta":{"type":"text_delta","text":"Let me "}})),
            ("content_block_delta", json!({"type":"content_block_delta","index":1,"delta":{"type":"text_delta","text":"look."}})),
            ("content_block_stop", json!({"type":"content_block_stop","index":1})),
            ("content_block_start", json!({"type":"content_block_start","index":2,"content_block":{"type":"tool_use","id":"t1","name":"search","input":{}}})),
            ("content_block_delta", json!({"type":"content_block_delta","index":2,"delta":{"type":"input_json_delta","partial_json":"{\"q\":"}})),
            ("content_block_delta", json!({"type":"content_block_delta","index":2,"delta":{"type":"input_json_delta","partial_json":"\"rust\"}"}})),
            ("content_block_stop", json!({"type":"content_block_stop","index":2})),
            ("message_delta", json!({"type":"message_delta","delta":{"stop_reason":"tool_use"},"usage":{"output_tokens":7}})),
            ("message_stop", json!({"type":"message_stop"})),
        ])
        .unwrap();
        assert_eq!(r.text, "Let me look.");
        assert_eq!(r.stop, Stop::ToolUse);
        assert_eq!(r.usage.input_tokens, 15);
        assert_eq!(r.usage.output_tokens, 7);
        assert_eq!(r.tool_calls[0].input, Ok(json!({"q":"rust"})));
        let raw = r.raw.unwrap();
        assert_eq!(raw[0]["signature"], "sig", "thinking kept for replay");
        assert_eq!(raw[2]["input"], json!({"q":"rust"}));
    }

    #[test]
    fn anthropic_refusal_and_truncated_tool_input() {
        let refused = feed_anthropic(&[
            (
                "message_start",
                json!({"type":"message_start","message":{"model":"m","usage":{}}}),
            ),
            (
                "message_delta",
                json!({"type":"message_delta","delta":{"stop_reason":"refusal"},"usage":{"output_tokens":0}}),
            ),
        ]);
        assert!(matches!(refused, Err(LlmError::Refusal)));
        let r = feed_anthropic(&[
            ("content_block_start", json!({"type":"content_block_start","index":0,"content_block":{"type":"tool_use","id":"t","name":"x","input":{}}})),
            ("content_block_delta", json!({"type":"content_block_delta","index":0,"delta":{"type":"input_json_delta","partial_json":"{\"q\":\"tr"}})),
            ("content_block_stop", json!({"type":"content_block_stop","index":0})),
            ("message_delta", json!({"type":"message_delta","delta":{"stop_reason":"max_tokens"}})),
        ])
        .unwrap();
        assert_eq!(r.stop, Stop::MaxTokens);
        assert!(r.tool_calls[0].input.is_err());
        assert!(r.raw.unwrap()[0].get("_invalid_input").is_none());
    }

    #[test]
    fn echo_drops_internal_blocks_before_a_fallback() {
        let raw = json!([
            {"type":"thinking","thinking":"","signature":"a"},
            {"type":"text","text":"partial"},
            {"type":"tool_use","id":"x","name":"n","input":{}},
            {"type":"fallback","from":{"model":"a"},"to":{"model":"b"}},
            {"type":"thinking","thinking":"","signature":"b"},
            {"type":"text","text":"rest"},
        ]);
        let e = echo_blocks(&raw);
        let types: Vec<&str> = e
            .as_array()
            .unwrap()
            .iter()
            .map(|b| b["type"].as_str().unwrap())
            .collect();
        assert_eq!(types, ["text", "fallback", "thinking", "text"]);
        let plain = json!([{"type":"thinking"},{"type":"text","text":"x"}]);
        assert_eq!(echo_blocks(&plain), plain);
    }

    #[test]
    fn openai_stream_with_tool_calls() {
        let mut acc = OpenAiAcc::default();
        let mut seen = String::new();
        for d in [
            r#"{"model":"gpt","choices":[{"delta":{"content":"Hi"}}]}"#,
            r#"{"choices":[{"delta":{"tool_calls":[{"index":0,"id":"c1","function":{"name":"search","arguments":"{\"q\""}}]}}]}"#,
            r#"{"choices":[{"delta":{"tool_calls":[{"index":0,"function":{"arguments":":\"x\"}"}}]},"finish_reason":"tool_calls"}]}"#,
            r#"{"choices":[],"usage":{"prompt_tokens":3,"completion_tokens":4}}"#,
        ] {
            acc.handle(d, &mut |t| seen.push_str(t)).unwrap();
        }
        let r = acc.finish().unwrap();
        assert_eq!(seen, "Hi");
        assert_eq!(r.stop, Stop::ToolUse);
        assert_eq!(r.tool_calls[0].id, "c1");
        assert_eq!(r.tool_calls[0].input, Ok(json!({"q":"x"})));
        assert_eq!(r.usage.output_tokens, 4);
    }

    #[test]
    fn request_bodies() {
        let llm = Llm::new(
            ProviderKind::Anthropic,
            "A".into(),
            "https://api.anthropic.com/".into(),
            Some("k".into()),
            vec![],
            "claude-opus-5-5".into(),
            reqwest::Client::new(),
        );
        let req = Request {
            system: "sys".into(),
            messages: vec![Message::user("hi")],
            tools: vec![Tool {
                name: "t".into(),
                description: "d".into(),
                schema: json!({"type":"object"}),
            }],
            max_tokens: None,
        };
        let b = llm.anthropic_body(&req);
        assert_eq!(b["max_tokens"], 64000);
        assert_eq!(b["fallbacks"], "default");
        assert_eq!(b["tools"][0]["eager_input_streaming"], true);
        assert_eq!(b["system"], "sys");
        assert!(
            b.get("thinking").is_none(),
            "adaptive thinking is the default"
        );

        let oa = Llm {
            kind: ProviderKind::Ollama,
            ..llm.clone()
        };
        let mut msgs = req.messages.clone();
        msgs.push(Message {
            role: Role::Assistant,
            content: vec![Content::ToolUse {
                id: "c".into(),
                name: "t".into(),
                input: json!({"a":1}),
            }],
            raw: None,
        });
        msgs.push(Message {
            role: Role::User,
            content: vec![Content::ToolResult {
                id: "c".into(),
                output: "ok".into(),
                is_error: false,
            }],
            raw: None,
        });
        let b = oa.openai_body(&Request {
            messages: msgs,
            ..req
        });
        assert_eq!(b["messages"][0]["role"], "system");
        assert_eq!(b["messages"][1]["content"], "hi");
        assert_eq!(
            b["messages"][2]["tool_calls"][0]["function"]["arguments"],
            "{\"a\":1}"
        );
        assert_eq!(b["messages"][3]["role"], "tool");
        assert_eq!(b["tools"][0]["function"]["name"], "t");
    }
}
