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
    p["id"].as_i64().unwrap()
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
