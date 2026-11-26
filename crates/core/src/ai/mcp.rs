//! A small MCP client so chat can use tools from remote MCP servers. Both
//! transports are supported: Streamable HTTP (POST JSON-RPC; the answer is
//! JSON or an SSE stream) and the older HTTP+SSE transport (an SSE stream
//! that names an endpoint to POST to). Each operation opens its own session.

use std::time::Duration;

use futures::StreamExt;
use lumen_types::{HeaderPair, McpServer, McpServerInput, McpTool, McpTransport};
use serde_json::{Value, json};

use super::llm::Tool;
use crate::{Engine, EngineError, EngineResult};

const PROTOCOL_VERSION: &str = "2025-06-18";
const TIMEOUT: Duration = Duration::from_secs(60);

fn invalid(m: impl Into<String>) -> EngineError {
    EngineError::Invalid(m.into())
}

/// The name a tool has in chat: `mcp_<server>_<tool>`, within the 64
/// characters and `[A-Za-z0-9_-]` providers allow.
pub fn tool_name(server_id: i64, tool: &str) -> String {
    let clean: String = tool
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let mut name = format!("mcp_{server_id}_{clean}");
    name.truncate(64);
    name
}

/// What one session learnt about a server.
#[derive(Debug, Default)]
pub struct Inventory {
    pub tools: Vec<McpTool>,
    pub resources: u32,
    pub prompts: u32,
}

/// An open MCP session.
struct Session {
    client: reqwest::Client,
    transport: McpTransport,
    url: String,
    headers: Vec<HeaderPair>,
    session_id: Option<String>,
    next_id: u64,
    /// Legacy SSE: the stream the answers arrive on.
    sse: Option<SseReader>,
}

struct SseReader {
    stream: futures::stream::BoxStream<'static, reqwest::Result<bytes::Bytes>>,
    buf: String,
}

impl SseReader {
    /// The next event as (event, data).
    async fn next_event(&mut self) -> Result<(String, String), String> {
        loop {
            if let Some(i) = self.buf.find("\n\n") {
                let block: String = self.buf.drain(..i + 2).collect();
                let (mut ev, mut data) = (String::new(), String::new());
                for line in block.lines() {
                    if let Some(v) = line.strip_prefix("event:") {
                        ev = v.trim().to_string();
                    } else if let Some(v) = line.strip_prefix("data:") {
                        if !data.is_empty() {
                            data.push('\n');
                        }
                        data.push_str(v.strip_prefix(' ').unwrap_or(v));
                    }
                }
                if !data.is_empty() || !ev.is_empty() {
                    return Ok((ev, data));
                }
                continue;
            }
            match self.stream.next().await {
                Some(Ok(b)) => {
                    self.buf
                        .push_str(&String::from_utf8_lossy(&b).replace("\r\n", "\n"));
                }
                Some(Err(e)) => return Err(format!("the event stream broke: {e}")),
                None => return Err("the server closed the event stream".into()),
            }
        }
    }

    /// Wait for the JSON-RPC response with `id`.
    async fn response(&mut self, id: u64) -> Result<Value, String> {
        loop {
            let (_, data) = self.next_event().await?;
            if let Ok(v) = serde_json::from_str::<Value>(&data)
                && v.get("id").and_then(Value::as_u64) == Some(id)
            {
                return Ok(v);
            }
        }
    }
}

fn rpc_result(v: Value) -> Result<Value, String> {
    if let Some(e) = v.get("error") {
        let msg = e.get("message").and_then(Value::as_str).unwrap_or("error");
        return Err(format!("the MCP server answered: {msg}"));
    }
    Ok(v.get("result").cloned().unwrap_or(Value::Null))
}

impl Session {
    fn request(&self, url: &str) -> reqwest::RequestBuilder {
        let mut r = self
            .client
            .post(url)
            .timeout(TIMEOUT)
            .header("accept", "application/json, text/event-stream")
            .header("mcp-protocol-version", PROTOCOL_VERSION);
        if let Some(s) = &self.session_id {
            r = r.header("mcp-session-id", s);
        }
        for h in &self.headers {
            r = r.header(h.name.as_str(), h.value.as_str());
        }
        r
    }

    async fn open(
        client: reqwest::Client,
        transport: McpTransport,
        url: &str,
        headers: Vec<HeaderPair>,
    ) -> Result<Self, String> {
        let mut s = Session {
            client,
            transport,
            url: url.to_string(),
            headers,
            session_id: None,
            next_id: 1,
            sse: None,
        };
        if transport == McpTransport::Sse {
            let mut r = s.client.get(url).header("accept", "text/event-stream");
            for h in &s.headers {
                r = r.header(h.name.as_str(), h.value.as_str());
            }
            let resp = r
                .send()
                .await
                .map_err(|e| format!("couldn't connect: {e}"))?;
            if !resp.status().is_success() {
                return Err(format!("the server answered {}", resp.status()));
            }
            let mut reader = SseReader {
                stream: resp.bytes_stream().boxed(),
                buf: String::new(),
            };
            // The first event names the endpoint for requests.
            let endpoint = loop {
                let (ev, data) = tokio::time::timeout(TIMEOUT, reader.next_event())
                    .await
                    .map_err(|_| "the server sent no endpoint".to_string())??;
                if ev == "endpoint" {
                    break data;
                }
            };
            let base = url::Url::parse(url).map_err(|e| e.to_string())?;
            s.url = base
                .join(endpoint.trim())
                .map_err(|e| e.to_string())?
                .to_string();
            s.sse = Some(reader);
        }
        let init = s
            .call(
                "initialize",
                json!({
                    "protocolVersion": PROTOCOL_VERSION,
                    "capabilities": {},
                    "clientInfo": {"name": "Lumen", "version": env!("CARGO_PKG_VERSION")},
                }),
            )
            .await?;
        if init.get("protocolVersion").is_none() {
            return Err("the server didn't answer the MCP handshake".into());
        }
        s.notify("notifications/initialized").await?;
        Ok(s)
    }

    async fn notify(&mut self, method: &str) -> Result<(), String> {
        let url = self.url.clone();
        let resp = self
            .request(&url)
            .json(&json!({"jsonrpc": "2.0", "method": method}))
            .send()
            .await
            .map_err(|e| e.to_string())?;
        if !resp.status().is_success() {
            return Err(format!("the server answered {}", resp.status()));
        }
        Ok(())
    }

    async fn call(&mut self, method: &str, params: Value) -> Result<Value, String> {
        let id = self.next_id;
        self.next_id += 1;
        let url = self.url.clone();
        let resp = self
            .request(&url)
            .json(&json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}))
            .send()
            .await
            .map_err(|e| format!("couldn't reach the MCP server: {e}"))?;
        let status = resp.status();
        if status == reqwest::StatusCode::UNAUTHORIZED || status == reqwest::StatusCode::FORBIDDEN {
            return Err(format!(
                "the server refused access ({status}); check the Authorization header"
            ));
        }
        if !status.is_success() {
            let body = crate::net::text_limited(resp, 64 * 1024)
                .await
                .unwrap_or_default();
            return Err(format!(
                "the server answered {status}: {}",
                body.chars().take(200).collect::<String>()
            ));
        }
        if let Some(sid) = resp
            .headers()
            .get("mcp-session-id")
            .and_then(|v| v.to_str().ok())
        {
            self.session_id = Some(sid.to_string());
        }
        if self.transport == McpTransport::Sse {
            let reader = self.sse.as_mut().ok_or("no event stream")?;
            let v = tokio::time::timeout(TIMEOUT, reader.response(id))
                .await
                .map_err(|_| "the MCP server didn't answer in time".to_string())??;
            return rpc_result(v);
        }
        let is_sse = resp
            .headers()
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .is_some_and(|c| c.starts_with("text/event-stream"));
        if is_sse {
            let mut reader = SseReader {
                stream: resp.bytes_stream().boxed(),
                buf: String::new(),
            };
            let v = tokio::time::timeout(TIMEOUT, reader.response(id))
                .await
                .map_err(|_| "the MCP server didn't answer in time".to_string())??;
            return rpc_result(v);
        }
        let v: Value = crate::net::json_limited(resp, crate::net::BODY_LIMIT)
            .await
            .map_err(|e| format!("not a JSON-RPC answer: {e}"))?;
        rpc_result(v)
    }

    async fn list_all(&mut self, method: &str, key: &str) -> Result<Vec<Value>, String> {
        let mut out = vec![];
        let mut cursor: Option<String> = None;
        for _ in 0..20 {
            let params = match &cursor {
                Some(c) => json!({"cursor": c}),
                None => json!({}),
            };
            let r = self.call(method, params).await?;
            out.extend(
                r.get(key)
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default(),
            );
            cursor = r
                .get("nextCursor")
                .and_then(Value::as_str)
                .map(String::from);
            if cursor.is_none() {
                break;
            }
        }
        Ok(out)
    }

    async fn close(self) {
        if let Some(sid) = &self.session_id
            && self.transport == McpTransport::StreamableHttp
        {
            let mut r = self
                .client
                .delete(&self.url)
                .timeout(Duration::from_secs(5))
                .header("mcp-session-id", sid);
            for h in &self.headers {
                r = r.header(h.name.as_str(), h.value.as_str());
            }
            let _ = r.send().await;
        }
    }
}

/// Text of a `tools/call` result.
fn call_output(r: &Value) -> (String, bool) {
    let is_error = r.get("isError").and_then(Value::as_bool).unwrap_or(false);
    let mut parts = vec![];
    for c in r
        .get("content")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        match c.get("type").and_then(Value::as_str) {
            Some("text") => parts.push(c["text"].as_str().unwrap_or("").to_string()),
            Some("resource") => parts.push(
                c.pointer("/resource/text")
                    .and_then(Value::as_str)
                    .unwrap_or("[resource]")
                    .to_string(),
            ),
            Some(other) => parts.push(format!("[{other} content]")),
            None => {}
        }
    }
    if parts.is_empty()
        && let Some(sc) = r.get("structuredContent")
    {
        parts.push(sc.to_string());
    }
    (parts.join("\n"), is_error)
}

fn validate(s: &McpServerInput) -> EngineResult<()> {
    if s.name.trim().is_empty() {
        return Err(invalid("give the server a name"));
    }
    let ok = url::Url::parse(s.url.trim())
        .map(|u| matches!(u.scheme(), "http" | "https"))
        .unwrap_or(false);
    if !ok {
        return Err(invalid("the server address must be an http(s) URL"));
    }
    for h in s.headers.iter().flatten() {
        let n = h.name.trim();
        if !n.is_empty()
            && (reqwest::header::HeaderName::from_bytes(n.as_bytes()).is_err()
                || reqwest::header::HeaderValue::from_str(h.value.trim()).is_err())
        {
            return Err(invalid(format!("“{n}” isn't a valid HTTP header")));
        }
    }
    Ok(())
}

impl Engine {
    async fn mcp_headers(&self, id: i64) -> EngineResult<Vec<HeaderPair>> {
        let mut headers: Vec<HeaderPair> = self
            .db()
            .mcp_headers(id)
            .await?
            .and_then(|b| self.unseal(&b))
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
        // A signed-in server's OAuth token replaces any pasted one.
        if let Some(bearer) = self.mcp_bearer(id).await? {
            headers.retain(|h| !h.name.eq_ignore_ascii_case("authorization"));
            headers.push(bearer);
        }
        Ok(headers)
    }

    async fn mcp_session(&self, s: &McpServer) -> Result<Session, String> {
        let headers = self.mcp_headers(s.id).await.map_err(|e| e.to_string())?;
        Session::open(super::http(), s.transport, &s.url, headers).await
    }

    pub async fn create_mcp_server(&self, uid: i64, s: &McpServerInput) -> EngineResult<McpServer> {
        validate(s)?;
        let headers = s.headers.clone().unwrap_or_default();
        let (names, enc) = self.seal_headers(&headers)?;
        let created = self.db().create_mcp_server(uid, s, &names, enc).await?;
        // Connect right away; errors are recorded on the server.
        let _ = self.refresh_mcp_server(created.id).await;
        self.emit_to(Some(uid), lumen_types::Event::AiChanged);
        Ok(self.db().mcp_server(created.id).await?)
    }

    pub async fn update_mcp_server(
        &self,
        uid: i64,
        id: i64,
        s: &McpServerInput,
    ) -> EngineResult<McpServer> {
        self.db().owns("mcp_servers", id, uid).await?;
        validate(s)?;
        let headers = match &s.headers {
            Some(h) => Some(self.seal_headers(h)?),
            None => None,
        };
        self.db().update_mcp_server(id, s, headers).await?;
        if s.enabled {
            let _ = self.refresh_mcp_server(id).await;
        }
        self.emit_to(Some(uid), lumen_types::Event::AiChanged);
        Ok(self.db().mcp_server(id).await?)
    }

    fn seal_headers(&self, h: &[HeaderPair]) -> EngineResult<(Vec<String>, Option<Vec<u8>>)> {
        let h: Vec<HeaderPair> = h
            .iter()
            .filter(|p| !p.name.trim().is_empty())
            .map(|p| HeaderPair {
                name: p.name.trim().to_string(),
                value: p.value.trim().to_string(),
            })
            .collect();
        let names = h.iter().map(|p| p.name.clone()).collect();
        let enc = (!h.is_empty())
            .then(|| serde_json::to_string(&h).map(|j| self.seal(&j)))
            .transpose()
            .map_err(|e| EngineError::Other(e.into()))?;
        Ok((names, enc))
    }

    /// Connect, list tools, resources and prompts, and remember them.
    pub async fn refresh_mcp_server(&self, id: i64) -> EngineResult<McpServer> {
        let server = self.db().mcp_server(id).await?;
        let result: Result<Inventory, String> = async {
            let mut s = self.mcp_session(&server).await?;
            let tools = s.list_all("tools/list", "tools").await?;
            let resources = s
                .list_all("resources/list", "resources")
                .await
                .unwrap_or_default();
            let prompts = s
                .list_all("prompts/list", "prompts")
                .await
                .unwrap_or_default();
            s.close().await;
            Ok(Inventory {
                tools: tools
                    .iter()
                    .filter_map(|t| {
                        Some(McpTool {
                            name: t.get("name")?.as_str()?.to_string(),
                            description: t
                                .get("description")
                                .and_then(Value::as_str)
                                .unwrap_or("")
                                .to_string(),
                            input_schema: t
                                .get("inputSchema")
                                .cloned()
                                .unwrap_or(json!({"type": "object"})),
                        })
                    })
                    .collect(),
                resources: resources.len() as u32,
                prompts: prompts.len() as u32,
            })
        }
        .await;
        match result {
            Ok(inv) => {
                self.db()
                    .record_mcp_inventory(id, &inv.tools, inv.resources, inv.prompts)
                    .await?;
            }
            Err(e) => {
                self.db().record_mcp_error(id, &e).await?;
                return Err(invalid(e));
            }
        }
        Ok(self.db().mcp_server(id).await?)
    }

    /// Tools from enabled MCP servers, as chat tools.
    pub async fn mcp_tools(&self, uid: i64) -> EngineResult<Vec<Tool>> {
        if !self.ai_settings(uid).await?.mcp_enabled {
            return Ok(vec![]);
        }
        let mut out = vec![];
        for s in self.db().mcp_servers(uid).await? {
            if !s.enabled {
                continue;
            }
            for t in &s.tools {
                let mut schema = t.input_schema.clone();
                if schema.get("type").is_none() {
                    schema["type"] = json!("object");
                }
                out.push(Tool {
                    name: tool_name(s.id, &t.name),
                    description: format!(
                        "[{}] {}",
                        s.name,
                        if t.description.is_empty() {
                            &t.name
                        } else {
                            &t.description
                        }
                    ),
                    schema,
                });
            }
        }
        Ok(out)
    }

    /// Call an MCP tool by its chat name.
    pub async fn run_mcp_tool(
        &self,
        uid: i64,
        name: &str,
        input: &Value,
    ) -> Result<String, String> {
        let rest = name.strip_prefix("mcp_").ok_or("not an MCP tool")?;
        let (sid, _) = rest.split_once('_').ok_or("bad tool name")?;
        let sid: i64 = sid.parse().map_err(|_| "bad tool name")?;
        self.db()
            .owns("mcp_servers", sid, uid)
            .await
            .map_err(|_| "that MCP server was removed".to_string())?;
        let server = self
            .db()
            .mcp_server(sid)
            .await
            .map_err(|_| "that MCP server was removed".to_string())?;
        let tool = server
            .tools
            .iter()
            .find(|t| tool_name(sid, &t.name) == name)
            .ok_or("that tool is no longer offered")?;
        let mut s = self.mcp_session(&server).await?;
        let r = s
            .call("tools/call", json!({"name": tool.name, "arguments": input}))
            .await;
        s.close().await;
        let _ = self.db().touch_mcp_server(sid).await;
        let (text, is_error) = call_output(&r?);
        if is_error { Err(text) } else { Ok(text) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tool_names_are_safe() {
        assert_eq!(tool_name(3, "search issues"), "mcp_3_search_issues");
        assert!(tool_name(1, &"x".repeat(100)).len() <= 64);
    }

    #[test]
    fn tool_results() {
        let (t, e) = call_output(
            &json!({"content": [{"type": "text", "text": "a"}, {"type": "image"}], "isError": false}),
        );
        assert_eq!((t.as_str(), e), ("a\n[image content]", false));
        let (t, e) =
            call_output(&json!({"content": [], "structuredContent": {"x": 1}, "isError": true}));
        assert_eq!((t.as_str(), e), ("{\"x\":1}", true));
    }
}
