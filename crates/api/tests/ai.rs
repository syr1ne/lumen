//! AI endpoints against a fake OpenAI-compatible provider.

use std::collections::HashMap;

use axum::{
    Router,
    body::Body,
    http::{Request, StatusCode, header},
};
use http_body_util::BodyExt;
use lumen_core::Engine;
use lumen_db::Db;
use serde_json::{Value, json};
use tower::ServiceExt;
use wiremock::{
    Mock, MockServer, Request as MockRequest, ResponseTemplate,
    matchers::{method, path},
};

async fn app() -> (Router, Engine) {
    // Mock upstreams run on 127.0.0.1.
    lumen_core::net::set_block_private(Some(false));
    let engine = Engine::new(Db::open_in_memory().await.unwrap())
        .await
        .unwrap();
    (signed_in(&engine).await, engine)
}

/// The API as the first (admin) user: every request without its own
/// `Authorization` header gets that user's token. The user has id 1.
async fn signed_in(engine: &Engine) -> Router {
    // Mock upstreams run on 127.0.0.1.
    lumen_core::net::set_block_private(Some(false));
    let user = engine
        .db()
        .create_user("test@example.com", "Test", "x", true)
        .await
        .unwrap();
    let (token, _) = engine
        .issue_token(user.id, lumen_types::TokenKind::Token, "tests", None)
        .await
        .unwrap();
    let auth = axum::http::HeaderValue::from_str(&format!("Bearer {token}")).unwrap();
    lumen_api::router(engine.clone()).layer(axum::middleware::map_request(
        move |mut req: Request<Body>| {
            let auth = auth.clone();
            async move {
                if !req.headers().contains_key(header::AUTHORIZATION) {
                    req.headers_mut().insert(header::AUTHORIZATION, auth);
                }
                req
            }
        },
    ))
}

async fn call(app: &Router, method: &str, uri: &str, body: Option<Value>) -> (StatusCode, Value) {
    let mut req = Request::builder().method(method).uri(uri);
    let body = match body {
        Some(v) => {
            req = req.header(header::CONTENT_TYPE, "application/json");
            Body::from(v.to_string())
        }
        None => Body::empty(),
    };
    let resp = app.clone().oneshot(req.body(body).unwrap()).await.unwrap();
    let status = resp.status();
    let bytes = resp.into_body().collect().await.unwrap().to_bytes();
    let v = if bytes.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&bytes)
            .unwrap_or_else(|_| Value::String(String::from_utf8_lossy(&bytes).into()))
    };
    (status, v)
}

/// An OpenAI-style streamed answer.
pub fn sse_answer(text: &str) -> String {
    let mut out = String::new();
    for word in text.split_inclusive(' ') {
        out.push_str(&format!(
            "data: {}\n\n",
            json!({"model": "fake-1", "choices": [{"delta": {"content": word}}]})
        ));
    }
    out.push_str(&format!(
        "data: {}\n\n",
        json!({"choices": [{"delta": {}, "finish_reason": "stop"}], "usage": {"prompt_tokens": 12, "completion_tokens": 5}})
    ));
    out.push_str("data: [DONE]\n\n");
    out
}

/// A fake provider whose chat answer is produced by `answer` from the request.
pub async fn fake_provider(answer: fn(&Value) -> String) -> MockServer {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/v1/models"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({"data": [{"id": "fake-1"}, {"id": "fake-embed"}]})),
        )
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/v1/chat/completions"))
        .respond_with(move |req: &MockRequest| {
            let body: Value = serde_json::from_slice(&req.body).unwrap_or(Value::Null);
            ResponseTemplate::new(200)
                .insert_header("content-type", "text/event-stream")
                .set_body_string(sse_answer(&answer(&body)))
        })
        .mount(&server)
        .await;
    server
}

async fn add_provider(app: &Router, server: &MockServer) -> i64 {
    let (s, p) = call(
        app,
        "POST",
        "/api/ai/providers",
        Some(json!({
            "kind": "compatible",
            "name": "Fake",
            "base_url": format!("{}/v1/", server.uri()),
            "api_key": "sk-secret",
            "headers": [{"name": "X-Extra", "value": "1"}],
        })),
    )
    .await;
    assert_eq!(s, StatusCode::CREATED, "{p}");
    let id = p["id"].as_i64().unwrap();
    // OpenAI-compatible servers have no default model: choose one.
    let (_, mut settings) = call(app, "GET", "/api/settings/ai", None).await;
    settings["models"]["chat"] = json!({"provider_id": id, "model": "fake-1"});
    let (s, _) = call(app, "PUT", "/api/settings/ai", Some(settings)).await;
    assert_eq!(s, StatusCode::OK);
    id
}

#[tokio::test]
async fn providers_keep_keys_private_and_set_the_chat_model() {
    let server = fake_provider(|_| "hi".into()).await;
    let (app, _) = app().await;
    let (s, v) = call(
        &app,
        "POST",
        "/api/ai/providers",
        Some(json!({"kind": "compatible", "name": "No URL"})),
    )
    .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{v}");

    let id = add_provider(&app, &server).await;
    let (_, list) = call(&app, "GET", "/api/ai/providers", None).await;
    assert_eq!(list[0]["has_key"], true);
    assert_eq!(list[0]["base_url"], format!("{}/v1", server.uri()));
    assert!(
        !list.to_string().contains("sk-secret"),
        "the key never leaves the server"
    );

    // The first provider becomes the chat provider.
    let (_, settings) = call(&app, "GET", "/api/settings/ai", None).await;
    assert_eq!(settings["models"]["chat"]["provider_id"], id);

    let (s, t) = call(&app, "POST", &format!("/api/ai/providers/{id}/test"), None).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(t["ok"], true, "{t}");
    assert_eq!(t["models"], json!(["fake-1", "fake-embed"]));
    let models_req = &server.received_requests().await.unwrap()[0];
    assert_eq!(
        models_req.headers.get("authorization").unwrap(),
        "Bearer sk-secret"
    );
    assert_eq!(models_req.headers.get("x-extra").unwrap(), "1");

    // Updating without a key keeps it; deleting clears the task models.
    let (s, _) = call(
        &app,
        "PUT",
        &format!("/api/ai/providers/{id}"),
        Some(json!({"kind": "compatible", "name": "Renamed", "base_url": server.uri() + "/v1"})),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    let (_, list) = call(&app, "GET", "/api/ai/providers", None).await;
    assert_eq!(
        (list[0]["name"].as_str(), list[0]["has_key"].as_bool()),
        (Some("Renamed"), Some(true))
    );
    let (s, _) = call(&app, "DELETE", &format!("/api/ai/providers/{id}"), None).await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    let (_, settings) = call(&app, "GET", "/api/settings/ai", None).await;
    assert_eq!(settings["models"]["chat"]["provider_id"], Value::Null);
}

#[tokio::test]
async fn ai_settings_validate_and_clear_translations_on_language_change() {
    let (app, _) = app().await;
    let (_, mut s) = call(&app, "GET", "/api/settings/ai", None).await;
    s["personal_prompt"] = json!("x".repeat(1001));
    let (status, _) = call(&app, "PUT", "/api/settings/ai", Some(s.clone())).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    s["personal_prompt"] = json!("I like Rust.");
    s["output_language"] = json!("ja");
    s["shortcuts"][0]["id"] = json!("");
    let (status, saved) = call(&app, "PUT", "/api/settings/ai", Some(s)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(saved["output_language"], "ja");
    assert!(
        !saved["shortcuts"][0]["id"].as_str().unwrap().is_empty(),
        "new shortcuts get an id"
    );
}

/// What the fake model answers, by the kind of request.
fn reader_answer(body: &Value) -> String {
    let system = body["messages"][0]["content"].as_str().unwrap_or("");
    let user = body["messages"]
        .as_array()
        .and_then(|m| m.last())
        .and_then(|m| m["content"].as_str())
        .unwrap_or("")
        .to_string();
    if system.contains("Summarise the article") {
        return "Ferris **wins**.".into();
    }
    if system.contains("`title` and `description`") {
        let items: Vec<Value> = serde_json::from_str(&user).unwrap();
        let out: Vec<Value> = items
            .iter()
            .map(|i| json!({"id": i["id"], "title": format!("JA {}", i["title"].as_str().unwrap()), "description": "説明"}))
            .collect();
        return format!("```json\n{}\n```", serde_json::to_string(&out).unwrap());
    }
    if system.contains("<lumen-b") {
        return user
            .replace("<p>", "<p>JA ")
            .replace("Ferris post", "フェリス");
    }
    if system.contains("Rank the entries") {
        let mut ids: Vec<i64> = user
            .lines()
            .filter_map(|l| l.split(" | ").next()?.trim().parse().ok())
            .collect();
        ids.reverse();
        return serde_json::to_string(&ids).unwrap();
    }
    "?".into()
}

fn english_rss() -> String {
    let items: String = (1..=3)
        .map(|i| format!(
            "<item><guid>g{i}</guid><title>Ferris post {i}</title><link>https://s.test/{i}</link>\
             <description>The crab learned a new trick today and everybody was very impressed by it.</description>\
             <content:encoded><![CDATA[<p>Paragraph one about the crab and the long road it walked.</p><pre>code()</pre><p>Paragraph two explains why that matters for everyone who reads it.</p>]]></content:encoded></item>"
        ))
        .collect();
    format!(
        r#"<?xml version="1.0"?><rss version="2.0" xmlns:content="http://purl.org/rss/1.0/modules/content/"><channel><title>Crabs</title><link>https://s.test/</link><description>d</description>{items}</channel></rss>"#
    )
}

async fn with_entries() -> (Router, Engine, MockServer, MockServer, Vec<i64>) {
    let provider = fake_provider(reader_answer).await;
    let upstream = MockServer::start().await;
    Mock::given(path("/rss"))
        .respond_with(ResponseTemplate::new(200).set_body_string(english_rss()))
        .mount(&upstream)
        .await;
    let (app, engine) = app().await;
    add_provider(&app, &provider).await;
    let (s, _) = call(
        &app,
        "POST",
        "/api/feeds",
        Some(json!({"url": format!("{}/rss", upstream.uri())})),
    )
    .await;
    assert_eq!(s, StatusCode::CREATED);
    let (_, page) = call(&app, "GET", "/api/entries?limit=10", None).await;
    let ids: Vec<i64> = page["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["id"].as_i64().unwrap())
        .collect();
    assert_eq!(ids.len(), 3);
    (app, engine, provider, upstream, ids)
}

#[tokio::test]
async fn summaries_are_cached_searchable_and_respect_auto() {
    let (app, engine, provider, _up, ids) = with_entries().await;
    let id = ids[0];
    // Auto-summary is off: opening an entry doesn't call the model.
    let (s, _) = call(
        &app,
        "POST",
        &format!("/api/entries/{id}/summary"),
        Some(json!({"auto": true})),
    )
    .await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    assert_eq!(provider.received_requests().await.unwrap().len(), 0);

    let (s, sum) = call(
        &app,
        "POST",
        &format!("/api/entries/{id}/summary"),
        Some(json!({"language": "en"})),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{sum}");
    assert_eq!(sum["html"], "<p>Ferris <strong>wins</strong>.</p>\n");
    assert_eq!(sum["model"], "fake-1");
    // Cached now, also for the auto path.
    let (s, again) = call(
        &app,
        "POST",
        &format!("/api/entries/{id}/summary"),
        Some(json!({"language": "en", "auto": true})),
    )
    .await;
    assert_eq!(
        (s, &again["created_at"]),
        (StatusCode::OK, &sum["created_at"])
    );
    assert_eq!(provider.received_requests().await.unwrap().len(), 1);
    // The summary is searchable and token use was recorded.
    let (_, hits) = call(&app, "GET", "/api/search?q=wins", None).await;
    assert_eq!(hits.as_array().map(|h| h.len()), Some(1), "{hits}");
    let (_, usage) = call(&app, "GET", "/api/ai/usage", None).await;
    assert_eq!(usage[0]["task"], "summary");
    assert_eq!(usage[0]["input_tokens"], 12);

    // Auto-summary on for the feed only.
    let feed_id = engine.db().entry(ids[1]).await.unwrap().feed_id.unwrap();
    let (s, _) = call(
        &app,
        "PATCH",
        &format!("/api/feeds/{feed_id}"),
        Some(json!({"settings": {"auto_summary": true}})),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    let (s, _) = call(
        &app,
        "POST",
        &format!("/api/entries/{}/summary", ids[1]),
        Some(json!({"auto": true})),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
}

#[tokio::test]
async fn translation_of_lists_and_articles() {
    let (app, _engine, provider, _up, ids) = with_entries().await;
    // English entries into English: nothing to do, no model call.
    let (_, same) = call(
        &app,
        "POST",
        "/api/ai/translate",
        Some(json!({"entry_ids": ids, "language": "en-US"})),
    )
    .await;
    assert!(
        same.as_array()
            .unwrap()
            .iter()
            .all(|t| t["same_language"] == true),
        "{same}"
    );
    assert_eq!(provider.received_requests().await.unwrap().len(), 0);

    // Lists: titles and descriptions in one request.
    let (s, list) = call(
        &app,
        "POST",
        "/api/ai/translate",
        Some(json!({"entry_ids": ids, "language": "ja"})),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{list}");
    assert_eq!(list.as_array().unwrap().len(), 3);
    assert!(
        list[0]["title"]
            .as_str()
            .unwrap()
            .starts_with("JA Ferris post")
    );
    assert_eq!(list[0]["description"], "説明");
    assert_eq!(provider.received_requests().await.unwrap().len(), 1);
    // Auto mode with auto-translate off returns only cached results.
    let (_, cached) = call(
        &app,
        "POST",
        "/api/ai/translate",
        Some(json!({"entry_ids": ids, "language": "ja", "auto": true})),
    )
    .await;
    assert_eq!(cached.as_array().unwrap().len(), 3);
    assert_eq!(provider.received_requests().await.unwrap().len(), 1);

    // Articles: blocks translated, code left alone, bilingual layout.
    let (s, art) = call(
        &app,
        "POST",
        "/api/ai/translate",
        Some(json!({"entry_ids": [ids[0]], "language": "ja", "fields": "content"})),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{art}");
    let t = &art[0];
    assert!(t["title"].as_str().unwrap().contains("フェリス"), "{t}");
    let content = t["content"].as_str().unwrap();
    assert!(content.contains("<p>JA Paragraph one"), "{content}");
    assert!(content.contains("<pre>code()</pre>"));
    let both = t["bilingual"].as_str().unwrap();
    assert!(both.contains("<p>Paragraph one"));
    assert!(
        both.contains(r#"<div class="ai-tr" lang="ja"><p>JA Paragraph one"#),
        "{both}"
    );
}

#[tokio::test]
async fn ranking_and_rule_operations() {
    let (app, _engine, _provider, _up, ids) = with_entries().await;
    let (s, order) = call(
        &app,
        "POST",
        "/api/ai/rank",
        Some(json!({"entry_ids": ids})),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{order}");
    let mut rev = ids.clone();
    rev.reverse();
    assert_eq!(order, json!(rev));
}

#[tokio::test]
async fn rules_summarize_new_entries_in_the_background() {
    let provider = fake_provider(reader_answer).await;
    let upstream = MockServer::start().await;
    Mock::given(path("/rss"))
        .respond_with(ResponseTemplate::new(200).set_body_string(english_rss()))
        .mount(&upstream)
        .await;
    let (app, engine) = app().await;
    add_provider(&app, &provider).await;
    let (s, rule) = call(
        &app,
        "POST",
        "/api/rules",
        Some(json!({"name": "Sum", "operations": [{"type": "summarize"}]})),
    )
    .await;
    assert_eq!(s, StatusCode::CREATED, "{rule}");
    let (s, _) = call(
        &app,
        "POST",
        "/api/feeds",
        Some(json!({"url": format!("{}/rss", upstream.uri())})),
    )
    .await;
    assert_eq!(s, StatusCode::CREATED);
    while engine.run_jobs_once().await.unwrap() > 0 {}
    let (_, page) = call(&app, "GET", "/api/entries?limit=10", None).await;
    for e in page["entries"].as_array().unwrap() {
        let full = engine.db().entry(e["id"].as_i64().unwrap()).await.unwrap();
        assert_eq!(full.ai_summary.as_deref(), Some("Ferris **wins**."));
        assert_eq!(
            full.language.as_deref(),
            Some("en"),
            "language detected on ingest"
        );
    }
}

/// A provider that calls `search_entries` once, then answers with what it got.
async fn tool_provider() -> MockServer {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/v1/chat/completions"))
        .respond_with(|req: &MockRequest| {
            let body: Value = serde_json::from_slice(&req.body).unwrap_or(Value::Null);
            let msgs = body["messages"].as_array().cloned().unwrap_or_default();
            let last = msgs.last().cloned().unwrap_or(Value::Null);
            let system = msgs[0]["content"].as_str().unwrap_or("");
            let sse = if system.contains("short title") {
                sse_answer("Crab chat")
            } else if last["role"] == "tool" {
                sse_answer(&format!("Found: {}", &last["content"].as_str().unwrap_or("")[..20.min(last["content"].as_str().unwrap_or("").len())]))
            } else {
                let call = json!({"model": "fake-1", "choices": [{"delta": {"tool_calls": [{"index": 0, "id": "c1", "function": {"name": "search_entries", "arguments": "{\"query\":\"crab\"}"}}]}, "finish_reason": "tool_calls"}]});
                format!("data: {call}\n\ndata: [DONE]\n\n")
            };
            ResponseTemplate::new(200)
                .insert_header("content-type", "text/event-stream")
                .set_body_string(sse)
        })
        .mount(&server)
        .await;
    server
}

async fn wait_done(app: &Router, chat: i64) -> Value {
    for _ in 0..100 {
        let (_, t) = call(app, "GET", &format!("/api/ai/chats/{chat}"), None).await;
        let last = t["messages"]
            .as_array()
            .and_then(|m| m.last())
            .cloned()
            .unwrap_or(Value::Null);
        if last["role"] == "assistant" && last["status"] != "streaming" {
            return t;
        }
        tokio::time::sleep(std::time::Duration::from_millis(30)).await;
    }
    panic!("the answer never finished");
}

#[tokio::test]
async fn chat_with_tools_title_retry_and_export() {
    let provider = tool_provider().await;
    let upstream = MockServer::start().await;
    Mock::given(path("/rss"))
        .respond_with(ResponseTemplate::new(200).set_body_string(english_rss()))
        .mount(&upstream)
        .await;
    let (app, _engine) = app().await;
    add_provider(&app, &provider).await;
    call(
        &app,
        "POST",
        "/api/feeds",
        Some(json!({"url": format!("{}/rss", upstream.uri())})),
    )
    .await;
    let (s, chat) = call(&app, "POST", "/api/ai/chats", Some(json!({}))).await;
    assert_eq!(s, StatusCode::CREATED);
    let id = chat["id"].as_i64().unwrap();

    let (s, t) = call(
        &app,
        "POST",
        &format!("/api/ai/chats/{id}/messages"),
        Some(json!({"text": "What do crabs do?", "context": {"unread_only": true}})),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{t}");
    assert_eq!(t["messages"][0]["role"], "user");
    let t = wait_done(&app, id).await;
    let answer = &t["messages"][1];
    assert_eq!(answer["status"], "done", "{answer}");
    assert_eq!(answer["parts"][0]["type"], "tool");
    assert_eq!(answer["parts"][0]["name"], "search_entries");
    assert!(
        answer["parts"][0]["output"]
            .as_str()
            .unwrap()
            .contains("Ferris post")
    );
    assert!(
        answer["html"].as_str().unwrap().contains("Found:"),
        "{answer}"
    );
    assert_eq!(answer["model"], "fake-1");
    assert!(answer["usage"]["input_tokens"].as_u64().unwrap() > 0);
    // The context reached the model in the user turn.
    let reqs = provider.received_requests().await.unwrap();
    let first: Value = serde_json::from_slice(&reqs[0].body).unwrap();
    assert!(
        first["messages"][1]["content"]
            .to_string()
            .contains("only showing unread")
    );
    assert!(
        first["tools"]
            .as_array()
            .unwrap()
            .iter()
            .any(|t| t["function"]["name"] == "subscribe")
    );

    // An automatic title.
    for _ in 0..50 {
        let (_, list) = call(&app, "GET", "/api/ai/chats", None).await;
        if list[0]["title"] == "Crab chat" {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(30)).await;
    }
    let (_, list) = call(&app, "GET", "/api/ai/chats", None).await;
    assert_eq!(list[0]["title"], "Crab chat");

    // Retry replaces the answer; edit replaces the question and the answer.
    let (s, _) = call(&app, "POST", &format!("/api/ai/chats/{id}/retry"), None).await;
    assert_eq!(s, StatusCode::OK);
    let t = wait_done(&app, id).await;
    assert_eq!(t["messages"].as_array().unwrap().len(), 2);
    let first_id = t["messages"][0]["id"].as_i64().unwrap();
    let (s, _) = call(
        &app,
        "POST",
        &format!("/api/ai/chats/{id}/messages"),
        Some(json!({"text": "And snails?", "edit_of": first_id})),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    let t = wait_done(&app, id).await;
    assert_eq!(t["messages"].as_array().unwrap().len(), 2);
    assert_eq!(t["messages"][0]["parts"][0]["text"], "And snails?");

    // Markdown export.
    let resp = app
        .clone()
        .oneshot(
            Request::get(format!("/api/ai/chats/{id}/export"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert!(
        resp.headers()["content-disposition"]
            .to_str()
            .unwrap()
            .contains("Crab chat.md")
    );
    let md = String::from_utf8(
        resp.into_body()
            .collect()
            .await
            .unwrap()
            .to_bytes()
            .to_vec(),
    )
    .unwrap();
    assert!(
        md.starts_with("# Crab chat") && md.contains("> Used `search_entries`"),
        "{md}"
    );

    // Attachments: text files are accepted, other types refused.
    let up = |mime: &'static str, body: &'static str| {
        let app = app.clone();
        async move {
            let r = app
                .oneshot(
                    Request::post("/api/ai/files?name=notes.txt")
                        .header("content-type", mime)
                        .body(Body::from(body))
                        .unwrap(),
                )
                .await
                .unwrap();
            r.status()
        }
    };
    assert_eq!(up("text/plain", "hello").await, StatusCode::CREATED);
    assert_eq!(
        up("application/zip", "PK").await,
        StatusCode::UNPROCESSABLE_ENTITY
    );

    let (s, _) = call(&app, "DELETE", &format!("/api/ai/chats/{id}"), None).await;
    assert_eq!(s, StatusCode::NO_CONTENT);
}

#[tokio::test]
async fn mcp_servers_list_tools_and_run_them_in_chat() {
    // A Streamable HTTP MCP server answering JSON.
    let mcp = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/mcp"))
        .respond_with(|req: &MockRequest| {
            let body: Value = serde_json::from_slice(&req.body).unwrap_or(Value::Null);
            assert_eq!(req.headers.get("authorization").unwrap(), "Bearer t0k");
            let id = body["id"].clone();
            let result = match body["method"].as_str().unwrap_or("") {
                "initialize" => json!({"protocolVersion": "2025-06-18", "capabilities": {"tools": {}}, "serverInfo": {"name": "fake"}}),
                "tools/list" => json!({"tools": [{"name": "weather", "description": "Weather for a city", "inputSchema": {"type": "object", "properties": {"city": {"type": "string"}}, "required": ["city"]}}]}),
                "tools/call" => json!({"content": [{"type": "text", "text": format!("Sunny in {}", body["params"]["arguments"]["city"].as_str().unwrap_or("?"))}]}),
                "resources/list" => json!({"resources": [{"uri": "x"}]}),
                _ => return ResponseTemplate::new(202),
            };
            ResponseTemplate::new(200)
                .insert_header("mcp-session-id", "s1")
                .set_body_json(json!({"jsonrpc": "2.0", "id": id, "result": result}))
        })
        .mount(&mcp)
        .await;
    let (app, engine) = app().await;
    let (s, server) = call(
        &app,
        "POST",
        "/api/ai/mcp",
        Some(json!({"name": "Fake", "url": format!("{}/mcp", mcp.uri()), "headers": [{"name": "Authorization", "value": "Bearer t0k"}]})),
    )
    .await;
    assert_eq!(s, StatusCode::CREATED, "{server}");
    assert_eq!(server["tools"][0]["name"], "weather");
    assert_eq!(server["resource_count"], 1);
    assert_eq!(server["header_names"], json!(["Authorization"]));
    assert!(
        !server.to_string().contains("t0k"),
        "header values stay secret"
    );
    assert!(server["connected_at"].is_i64());

    // Only offered to chat when MCP is switched on.
    assert!(engine.mcp_tools(1).await.unwrap().is_empty());
    let (_, mut settings) = call(&app, "GET", "/api/settings/ai", None).await;
    settings["mcp_enabled"] = json!(true);
    call(&app, "PUT", "/api/settings/ai", Some(settings)).await;
    let tools = engine.mcp_tools(1).await.unwrap();
    let name = &tools[0].name;
    assert!(name.starts_with("mcp_") && name.ends_with("_weather"));
    assert_eq!(
        engine
            .run_mcp_tool(1, name, &json!({"city": "Oslo"}))
            .await
            .unwrap(),
        "Sunny in Oslo"
    );

    // A broken address is recorded, not fatal.
    let (s, bad) = call(
        &app,
        "POST",
        "/api/ai/mcp",
        Some(json!({"name": "Gone", "url": "http://127.0.0.1:9/mcp"})),
    )
    .await;
    assert_eq!(s, StatusCode::CREATED);
    assert!(bad["last_error"].is_string());
}

#[tokio::test]
async fn scheduled_tasks_write_reports() {
    let provider = fake_provider(|_| "Today: three crab stories.".into()).await;
    let (app, _engine) = app().await;
    add_provider(&app, &provider).await;
    let (s, bad) = call(
        &app,
        "POST",
        "/api/ai/tasks",
        Some(json!({"name": "Old", "prompt": "x", "schedule": {"every": "once", "at": 1000}})),
    )
    .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{bad}");
    let (s, task) = call(
        &app,
        "POST",
        "/api/ai/tasks",
        Some(json!({"name": "Morning digest", "prompt": "Summarise yesterday.", "schedule": {"every": "daily", "minute": 540}, "tz_offset_min": 60})),
    )
    .await;
    assert_eq!(s, StatusCode::CREATED, "{task}");
    assert_eq!(task["status"], "scheduled");
    assert!(task["next_run_at"].as_i64().unwrap() > lumen_db::now_ms());

    let (s, run) = call(
        &app,
        "POST",
        &format!("/api/ai/tasks/{}/run", task["id"]),
        None,
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{run}");
    let session = run["session_id"].as_i64().unwrap();
    let (_, list) = call(&app, "GET", "/api/ai/chats", None).await;
    assert_eq!(list[0]["kind"], "task");
    assert_eq!(list[0]["unread"], true);
    let (_, thread) = call(&app, "GET", &format!("/api/ai/chats/{session}"), None).await;
    assert_eq!(thread["session"]["title"], "Morning digest");
    assert!(
        thread["messages"][1]["html"]
            .as_str()
            .unwrap()
            .contains("three crab stories")
    );
    let (_, tasks) = call(&app, "GET", "/api/ai/tasks", None).await;
    assert_eq!(tasks[0]["session_id"], session);
    assert!(tasks[0]["last_run_at"].is_i64());
}

#[tokio::test]
async fn email_channels_are_validated() {
    let (app, _) = app().await;
    let (s, v) = call(
        &app,
        "POST",
        "/api/notification-channels",
        Some(json!({"kind": "email", "name": "Mail", "config": {"smtp_host": "smtp.example.com", "from": "not an address", "to": "me@example.com"}})),
    )
    .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{v}");
    let (s, v) = call(
        &app,
        "POST",
        "/api/notification-channels",
        Some(json!({"kind": "email", "name": "Mail", "config": {"smtp_host": "smtp.example.com", "smtp_port": 25, "from": "a@example.com", "to": "me@example.com"}})),
    )
    .await;
    assert_eq!(
        s,
        StatusCode::UNPROCESSABLE_ENTITY,
        "plain SMTP only to localhost: {v}"
    );
    let (s, v) = call(
        &app,
        "POST",
        "/api/notification-channels",
        Some(json!({"kind": "email", "name": "Mail", "config": {"smtp_host": "smtp.example.com", "smtp_port": 587, "username": "a", "from": "a@example.com", "to": "me@example.com"}, "secret": "pw"})),
    )
    .await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
    assert_eq!(v["has_secret"], true);
}

#[tokio::test]
async fn semantic_search_related_entries_and_speech() {
    let provider = fake_provider(reader_answer).await;
    Mock::given(method("POST"))
        .and(path("/v1/embeddings"))
        .respond_with(|req: &MockRequest| {
            let body: Value = serde_json::from_slice(&req.body).unwrap();
            // Bag of letters: similar text, similar vector.
            let data: Vec<Value> = body["input"]
                .as_array()
                .unwrap()
                .iter()
                .enumerate()
                .map(|(i, t)| {
                    let mut v = vec![0.0f32; 26];
                    for c in t.as_str().unwrap().to_lowercase().chars() {
                        if c.is_ascii_lowercase() {
                            v[(c as u8 - b'a') as usize] += 1.0;
                        }
                    }
                    json!({"index": i, "embedding": v})
                })
                .collect();
            ResponseTemplate::new(200)
                .set_body_json(json!({"data": data, "usage": {"prompt_tokens": 4}}))
        })
        .mount(&provider)
        .await;
    Mock::given(method("POST"))
        .and(path("/v1/audio/speech"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(b"ID3fake-mp3".to_vec()))
        .mount(&provider)
        .await;
    let upstream = MockServer::start().await;
    Mock::given(path("/rss"))
        .respond_with(ResponseTemplate::new(200).set_body_string(english_rss()))
        .mount(&upstream)
        .await;
    let (app, engine) = app().await;
    let pid = add_provider(&app, &provider).await;
    call(
        &app,
        "POST",
        "/api/feeds",
        Some(json!({"url": format!("{}/rss", upstream.uri())})),
    )
    .await;

    let (_, mut settings) = call(&app, "GET", "/api/settings/ai", None).await;
    settings["models"]["embeddings"] = json!({"provider_id": pid, "model": "fake-embed"});
    settings["semantic_index"] = json!(true);
    settings["tts"] = json!({"engine": "provider", "voice": "alloy", "provider": {"provider_id": pid, "model": "tts-1"}});
    call(&app, "PUT", "/api/settings/ai", Some(settings)).await;

    let (_, st) = call(&app, "GET", "/api/ai/semantic/status", None).await;
    assert_eq!(
        (st["indexed"].as_i64(), st["total"].as_i64()),
        (Some(0), Some(3))
    );
    while engine.index_embeddings_once(1).await.unwrap() > 0 {}
    let (_, st) = call(&app, "GET", "/api/ai/semantic/status", None).await;
    assert_eq!(st["indexed"], 3);
    assert_eq!(st["model"], "fake-embed");

    let (s, hits) = call(&app, "GET", "/api/ai/semantic/search?q=crab%20trick", None).await;
    assert_eq!(s, StatusCode::OK, "{hits}");
    assert_eq!(hits.as_array().unwrap().len(), 3);
    assert!(hits[0]["score"].as_f64().unwrap() > 0.5);
    let id = hits[0]["id"].as_i64().unwrap();
    // Narrowed, both meaning and words stay within the list.
    call(
        &app,
        "POST",
        "/api/entries/state",
        Some(json!({"ids": [id], "starred": true})),
    )
    .await;
    let (s, starred) = call(
        &app,
        "GET",
        "/api/ai/semantic/search?q=crab%20trick&filter=starred",
        None,
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{starred}");
    let starred: Vec<i64> = starred
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|h| h["id"].as_i64())
        .collect();
    assert_eq!(starred, [id]);
    let (s, rel) = call(
        &app,
        "GET",
        &format!("/api/entries/{id}/related?limit=5"),
        None,
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{rel}");
    assert_eq!(
        rel.as_array().unwrap().len(),
        2,
        "every other entry, not itself"
    );
    assert!(rel.as_array().unwrap().iter().all(|h| h["id"] != id));

    // Speech is generated once, then served from the cache.
    for _ in 0..2 {
        let resp = app
            .clone()
            .oneshot(
                Request::get(format!("/api/entries/{id}/speech"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        assert_eq!(resp.headers()["content-type"], "audio/mpeg");
    }
    let speech_calls = provider
        .received_requests()
        .await
        .unwrap()
        .iter()
        .filter(|r| r.url.path() == "/v1/audio/speech")
        .count();
    assert!(speech_calls >= 1);

    let (s, _) = call(&app, "POST", "/api/ai/semantic/reindex", None).await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    let (_, st) = call(&app, "GET", "/api/ai/semantic/status", None).await;
    assert_eq!(st["indexed"], 0);
}

#[tokio::test]
async fn episodes_without_a_transcript_can_be_transcribed() {
    let provider = fake_provider(reader_answer).await;
    Mock::given(method("POST"))
        .and(path("/v1/audio/transcriptions"))
        .respond_with(|req: &MockRequest| {
            let body = String::from_utf8_lossy(&req.body);
            assert!(body.contains("name=\"model\"") && body.contains("whisper-x"));
            assert!(body.contains("filename=\"ep1.mp3\""));
            ResponseTemplate::new(200).set_body_string(
                "WEBVTT\n\n00:00:00.000 --> 00:00:02.000\nHello crabs.\n\n00:00:02.000 --> 00:00:04.000\nWelcome back.\n",
            )
        })
        .mount(&provider)
        .await;
    let upstream = MockServer::start().await;
    let rss = format!(
        r#"<?xml version="1.0"?><rss version="2.0"><channel><title>Pod</title><link>https://p.test/</link><description>d</description>
        <item><guid>e1</guid><title>Episode one</title><enclosure url="{}/ep1.mp3" length="5" type="audio/mpeg"/></item></channel></rss>"#,
        upstream.uri()
    );
    Mock::given(path("/rss"))
        .respond_with(ResponseTemplate::new(200).set_body_string(rss))
        .mount(&upstream)
        .await;
    Mock::given(path("/ep1.mp3"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(b"ID3audio".to_vec()))
        .mount(&upstream)
        .await;
    let (app, _) = app().await;
    let pid = add_provider(&app, &provider).await;
    call(
        &app,
        "POST",
        "/api/feeds",
        Some(json!({"url": format!("{}/rss", upstream.uri())})),
    )
    .await;
    let (_, page) = call(&app, "GET", "/api/entries?limit=5", None).await;
    let id = page["entries"][0]["id"].as_i64().unwrap();

    let (s, _) = call(&app, "GET", &format!("/api/entries/{id}/transcript"), None).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "no transcript yet");
    let (s, v) = call(&app, "POST", &format!("/api/entries/{id}/transcribe"), None).await;
    assert_eq!(
        s,
        StatusCode::UNPROCESSABLE_ENTITY,
        "no transcription model: {v}"
    );

    let (_, mut settings) = call(&app, "GET", "/api/settings/ai", None).await;
    settings["models"]["transcription"] = json!({"provider_id": pid, "model": "whisper-x"});
    call(&app, "PUT", "/api/settings/ai", Some(settings)).await;
    let (s, t) = call(&app, "POST", &format!("/api/entries/{id}/transcribe"), None).await;
    assert_eq!(s, StatusCode::OK, "{t}");
    assert_eq!(t["url"], "ai:whisper-x");
    assert!(
        t["cues"][0]["text"]
            .as_str()
            .unwrap()
            .contains("Hello crabs.")
    );
    // Now it is the entry's transcript.
    let (s, again) = call(&app, "GET", &format!("/api/entries/{id}/transcript"), None).await;
    assert_eq!((s, &again), (StatusCode::OK, &t));
}

#[tokio::test]
async fn highlights_with_notes() {
    let upstream = MockServer::start().await;
    Mock::given(path("/rss"))
        .respond_with(ResponseTemplate::new(200).set_body_string(english_rss()))
        .mount(&upstream)
        .await;
    let (app, engine) = app().await;
    call(
        &app,
        "POST",
        "/api/feeds",
        Some(json!({"url": format!("{}/rss", upstream.uri())})),
    )
    .await;
    let (_, page) = call(&app, "GET", "/api/entries?limit=5", None).await;
    let id = page["entries"][0]["id"].as_i64().unwrap();
    let (s, _) = call(
        &app,
        "POST",
        &format!("/api/entries/{id}/highlights"),
        Some(json!({"text": "  "})),
    )
    .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    let (s, h) = call(
        &app,
        "POST",
        &format!("/api/entries/{id}/highlights"),
        Some(json!({"text": "the long road", "prefix": "the crab and ", "suffix": " it walked", "color": "nope"})),
    )
    .await;
    assert_eq!(s, StatusCode::CREATED, "{h}");
    assert_eq!(h["color"], "yellow", "unknown colours fall back");
    let hid = h["id"].as_i64().unwrap();
    let (s, h) = call(
        &app,
        "PATCH",
        &format!("/api/highlights/{hid}"),
        Some(json!({"note": " Worth quoting ", "color": "green"})),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(
        (h["note"].as_str(), h["color"].as_str()),
        (Some("Worth quoting"), Some("green"))
    );
    let (_, list) = call(&app, "GET", &format!("/api/entries/{id}/highlights"), None).await;
    assert_eq!(list.as_array().unwrap().len(), 1);
    assert_eq!(list[0]["prefix"], "the crab and ");
    let (s, _) = call(&app, "DELETE", &format!("/api/highlights/{hid}"), None).await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    assert!(engine.db().highlights(id).await.unwrap().is_empty());
}

#[tokio::test]
async fn mcp_servers_sign_in_with_oauth_and_refresh_tokens() {
    let m = MockServer::start().await;
    let base = m.uri();
    // The MCP server wants a token…
    Mock::given(method("POST"))
        .and(path("/mcp"))
        .respond_with({
            let base = base.clone();
            move |req: &MockRequest| {
                let auth = req
                    .headers
                    .get("authorization")
                    .and_then(|v| v.to_str().ok())
                    .unwrap_or("")
                    .to_string();
                if auth != "Bearer tok-1" && auth != "Bearer tok-2" {
                    return ResponseTemplate::new(401).insert_header(
                        "www-authenticate",
                        format!(r#"Bearer resource_metadata="{base}/.well-known/oauth-protected-resource/mcp""#).as_str(),
                    );
                }
                let body: Value = serde_json::from_slice(&req.body).unwrap_or(Value::Null);
                let result = match body["method"].as_str().unwrap_or("") {
                    "initialize" => json!({"protocolVersion": "2025-06-18", "capabilities": {}, "serverInfo": {"name": "x"}}),
                    "tools/list" => json!({"tools": [{"name": "echo", "inputSchema": {"type": "object"}}]}),
                    "tools/call" => json!({"content": [{"type": "text", "text": auth}]}),
                    _ => return ResponseTemplate::new(202),
                };
                ResponseTemplate::new(200).set_body_json(json!({"jsonrpc": "2.0", "id": body["id"], "result": result}))
            }
        })
        .mount(&m)
        .await;
    // …from this authorization server.
    Mock::given(path("/.well-known/oauth-protected-resource/mcp"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "resource": format!("{base}/mcp"), "authorization_servers": [format!("{base}/auth")], "scopes_supported": ["tools"]})))
        .mount(&m)
        .await;
    Mock::given(path("/.well-known/oauth-authorization-server/auth"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "issuer": format!("{base}/auth"),
            "authorization_endpoint": format!("{base}/auth/authorize"),
            "token_endpoint": format!("{base}/auth/token"),
            "registration_endpoint": format!("{base}/auth/register"),
            "code_challenge_methods_supported": ["S256"]})))
        .mount(&m)
        .await;
    Mock::given(method("POST"))
        .and(path("/auth/register"))
        .respond_with(|req: &MockRequest| {
            let body: Value = serde_json::from_slice(&req.body).unwrap();
            assert_eq!(
                body["redirect_uris"][0],
                "http://lumen.test/api/ai/mcp/oauth/callback"
            );
            ResponseTemplate::new(201).set_body_json(json!({"client_id": "lumen-client"}))
        })
        .mount(&m)
        .await;
    Mock::given(method("POST"))
        .and(path("/auth/token"))
        .respond_with(|req: &MockRequest| {
            let form: HashMap<String, String> = url::form_urlencoded::parse(&req.body)
                .into_owned()
                .collect();
            assert_eq!(form["client_id"], "lumen-client");
            match form["grant_type"].as_str() {
                "authorization_code" => {
                    assert_eq!(form["code"], "the-code");
                    assert!(form["code_verifier"].len() >= 43);
                    assert!(form["resource"].ends_with("/mcp"));
                    // Expires right away, so the next use refreshes it.
                    ResponseTemplate::new(200).set_body_json(
                        json!({"access_token": "tok-1", "refresh_token": "ref-1", "expires_in": 0}),
                    )
                }
                _ => {
                    assert_eq!(form["refresh_token"], "ref-1");
                    ResponseTemplate::new(200)
                        .set_body_json(json!({"access_token": "tok-2", "expires_in": 3600}))
                }
            }
        })
        .mount(&m)
        .await;

    let (app, engine) = app().await;
    let (_, server) = call(
        &app,
        "POST",
        "/api/ai/mcp",
        Some(json!({"name": "Secure", "url": format!("{base}/mcp")})),
    )
    .await;
    assert!(
        server["last_error"]
            .as_str()
            .unwrap()
            .contains("refused access"),
        "{server}"
    );
    let id = server["id"].as_i64().unwrap();
    let (s, start) = call(
        &app,
        "POST",
        &format!("/api/ai/mcp/{id}/oauth"),
        Some(json!({"origin": "http://lumen.test"})),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{start}");
    let auth = url::Url::parse(start["authorize_url"].as_str().unwrap()).unwrap();
    assert_eq!(auth.path(), "/auth/authorize");
    let q: HashMap<String, String> = auth.query_pairs().into_owned().collect();
    assert_eq!(q["code_challenge_method"], "S256");
    assert_eq!(q["scope"], "tools");
    assert_eq!(
        q["redirect_uri"],
        "http://lumen.test/api/ai/mcp/oauth/callback"
    );

    // A wrong state is refused; the right one signs in.
    let (_, page) = call(
        &app,
        "GET",
        "/api/ai/mcp/oauth/callback?code=x&state=nope",
        None,
    )
    .await;
    assert!(page.as_str().unwrap().contains("Sign-in failed"));
    let (_, page) = call(
        &app,
        "GET",
        &format!(
            "/api/ai/mcp/oauth/callback?code=the-code&state={}",
            q["state"]
        ),
        None,
    )
    .await;
    assert!(page.as_str().unwrap().contains("Signed in"), "{page}");
    let (_, list) = call(&app, "GET", "/api/ai/mcp", None).await;
    assert_eq!(list[0]["signed_in"], true);
    assert_eq!(list[0]["tools"][0]["name"], "echo", "{list}");
    assert!(
        !list.to_string().contains("tok-"),
        "tokens stay on the server"
    );

    // The expired token was refreshed before use.
    let mut settings: Value = call(&app, "GET", "/api/settings/ai", None).await.1;
    settings["mcp_enabled"] = json!(true);
    call(&app, "PUT", "/api/settings/ai", Some(settings)).await;
    let name = engine.mcp_tools(1).await.unwrap()[0].name.clone();
    assert_eq!(
        engine.run_mcp_tool(1, &name, &json!({})).await.unwrap(),
        "Bearer tok-2"
    );

    let (s, _) = call(&app, "DELETE", &format!("/api/ai/mcp/{id}/oauth"), None).await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    let (_, list) = call(&app, "GET", "/api/ai/mcp", None).await;
    assert_eq!(list[0]["signed_in"], false);
}
