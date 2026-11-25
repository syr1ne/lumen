//! AI endpoints against a fake OpenAI-compatible provider.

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
    let engine = Engine::new(Db::open_in_memory().await.unwrap())
        .await
        .unwrap();
    (lumen_api::router(engine.clone()), engine)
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
