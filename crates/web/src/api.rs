//! Typed client for the Lumen HTTP API. The UI talks to the server only
//! through these functions (same origin, so no configuration is needed).

use gloo_net::http::{Method, Request, RequestBuilder};
use lumen_types::*;
use serde::{Serialize, de::DeserializeOwned};

#[derive(Debug, Clone, PartialEq)]
pub struct ApiError {
    pub status: u16,
    pub message: String,
}

impl std::fmt::Display for ApiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

pub type ApiResult<T> = Result<T, ApiError>;

fn net(e: gloo_net::Error) -> ApiError {
    ApiError {
        status: 0,
        message: format!("network error: {e}"),
    }
}

/// `body` is `(content, content_type)`.
async fn send<T: DeserializeOwned>(
    req: RequestBuilder,
    body: Option<(String, &str)>,
) -> ApiResult<T> {
    let req = match body {
        Some((b, ct)) => req.header("content-type", ct).body(b).map_err(net)?,
        None => req.build().map_err(net)?,
    };
    let resp = req.send().await.map_err(net)?;
    let status = resp.status();
    // The session ended (signed out elsewhere, expired, password changed):
    // start over at the sign-in screen.
    if status == 401 && !resp.url().contains("/api/auth/") {
        let _ = web_sys::window().map(|w| w.location().reload());
    }
    let text = resp.text().await.map_err(net)?;
    if !(200..300).contains(&status) {
        let message = serde_json::from_str::<serde_json::Value>(&text)
            .ok()
            .and_then(|v| v.get("message").and_then(|m| m.as_str()).map(String::from))
            .unwrap_or_else(|| format!("HTTP {status}"));
        return Err(ApiError { status, message });
    }
    // 204 / empty bodies deserialise from `null`.
    let text = if text.trim().is_empty() {
        "null"
    } else {
        &text
    };
    serde_json::from_str(text).map_err(|e| ApiError {
        status,
        message: format!("bad response: {e}"),
    })
}

async fn get<T: DeserializeOwned>(path: &str) -> ApiResult<T> {
    send(Request::get(path), None).await
}

/// Stale-while-revalidate: `on_cached` gets the answer saved on this device
/// (if there is one and the network hasn't answered first), then this
/// returns the network's answer as usual.
async fn get_swr<T: DeserializeOwned + 'static>(
    path: &str,
    on_cached: impl FnOnce(T) + 'static,
) -> ApiResult<T> {
    let done = std::rc::Rc::new(std::cell::Cell::new(false));
    let early = done.clone();
    let cache_path = path.to_string();
    leptos::task::spawn_local(async move {
        if let Some(v) = crate::offline::cached::<T>(&cache_path).await
            && !early.get()
        {
            on_cached(v);
        }
    });
    let r = get(path).await;
    done.set(true);
    r
}

async fn with_body<B: Serialize, T: DeserializeOwned>(
    method: Method,
    path: &str,
    body: &B,
) -> ApiResult<T> {
    let json = serde_json::to_string(body).map_err(|e| ApiError {
        status: 0,
        message: e.to_string(),
    })?;
    send(
        RequestBuilder::new(path).method(method),
        Some((json, "application/json")),
    )
    .await
}

async fn delete(path: &str) -> ApiResult<()> {
    send::<serde_json::Value>(Request::delete(path), None)
        .await
        .map(|_| ())
}

// ── Accounts ────────────────────────────────────────────────────────────────

pub async fn auth_status() -> ApiResult<AuthStatus> {
    get("/api/auth/status").await
}

pub async fn setup(a: &NewAccount) -> ApiResult<User> {
    with_body(Method::POST, "/api/auth/setup", a).await
}

pub async fn signup(a: &NewAccount) -> ApiResult<User> {
    with_body(Method::POST, "/api/auth/signup", a).await
}

pub async fn login(r: &LoginRequest) -> ApiResult<User> {
    with_body(Method::POST, "/api/auth/login", r).await
}

pub async fn logout() -> ApiResult<()> {
    send::<serde_json::Value>(Request::post("/api/auth/logout"), None)
        .await
        .map(|_| ())
}

pub async fn update_account(p: &ProfilePatch) -> ApiResult<User> {
    with_body(Method::PATCH, "/api/account", p).await
}

pub async fn change_password(p: &PasswordChange) -> ApiResult<()> {
    with_body(Method::POST, "/api/account/password", p).await
}

pub async fn delete_account(password: &str) -> ApiResult<()> {
    with_body(
        Method::DELETE,
        "/api/account",
        &serde_json::json!({ "password": password }),
    )
    .await
}

pub async fn sessions() -> ApiResult<Vec<SessionInfo>> {
    get("/api/account/sessions").await
}

pub async fn end_session(id: i64) -> ApiResult<()> {
    delete(&format!("/api/account/sessions/{id}")).await
}

pub async fn create_token(name: &str) -> ApiResult<IssuedToken> {
    with_body(
        Method::POST,
        "/api/account/tokens",
        &NewToken { name: name.into() },
    )
    .await
}

pub async fn users() -> ApiResult<Vec<User>> {
    get("/api/admin/users").await
}

pub async fn create_user(u: &AdminNewUser) -> ApiResult<User> {
    with_body(Method::POST, "/api/admin/users", u).await
}

pub async fn update_user(id: i64, p: &AdminUserPatch) -> ApiResult<User> {
    with_body(Method::PATCH, &format!("/api/admin/users/{id}"), p).await
}

pub async fn delete_user(id: i64) -> ApiResult<()> {
    delete(&format!("/api/admin/users/{id}")).await
}

pub async fn server_settings() -> ApiResult<ServerSettings> {
    get("/api/settings/server").await
}

pub async fn save_server_settings(s: &ServerSettings) -> ApiResult<ServerSettings> {
    with_body(Method::PUT, "/api/settings/server", s).await
}

// ── Subscriptions ───────────────────────────────────────────────────────────

pub async fn tree_swr(on_cached: impl FnOnce(Tree) + 'static) -> ApiResult<Tree> {
    get_swr("/api/tree", on_cached).await
}

pub async fn tree() -> ApiResult<Tree> {
    get("/api/tree").await
}

pub async fn create_folder(f: &NewFolder) -> ApiResult<Folder> {
    with_body(Method::POST, "/api/folders", f).await
}

pub async fn update_folder(id: i64, p: &FolderPatch) -> ApiResult<Folder> {
    with_body(Method::PATCH, &format!("/api/folders/{id}"), p).await
}

pub async fn delete_folder(id: i64, mode: DeleteMode) -> ApiResult<()> {
    let m = match mode {
        DeleteMode::MoveChildrenUp => "move_children_up",
        DeleteMode::DeleteFeeds => "delete_feeds",
    };
    delete(&format!("/api/folders/{id}?mode={m}")).await
}

pub async fn update_feed(id: i64, p: &FeedPatch) -> ApiResult<Feed> {
    with_body(Method::PATCH, &format!("/api/feeds/{id}"), p).await
}

pub async fn unsubscribe(id: i64) -> ApiResult<()> {
    delete(&format!("/api/feeds/{id}")).await
}

pub async fn discover(url: &str) -> ApiResult<Vec<Candidate>> {
    with_body(
        Method::POST,
        "/api/discover",
        &serde_json::json!({ "url": url }),
    )
    .await
}

pub async fn preview(url: &str) -> ApiResult<FeedPreview> {
    with_body(
        Method::POST,
        "/api/feeds/preview",
        &serde_json::json!({ "url": url }),
    )
    .await
}

pub async fn subscribe(r: &SubscribeRequest) -> ApiResult<Feed> {
    with_body(Method::POST, "/api/feeds", r).await
}

/// Queue a refresh of one feed, one folder subtree, or everything.
pub async fn refresh(feed_id: Option<i64>, folder_id: Option<i64>) -> ApiResult<serde_json::Value> {
    with_body(
        Method::POST,
        "/api/refresh",
        &serde_json::json!({ "feed_id": feed_id, "folder_id": folder_id }),
    )
    .await
}

// ── Entries ─────────────────────────────────────────────────────────────────

pub async fn entries(q: &EntryQuery) -> ApiResult<EntryPage> {
    get(&format!("/api/entries?{}", q.to_query_string())).await
}

pub async fn entries_swr(
    q: &EntryQuery,
    on_cached: impl FnOnce(EntryPage) + 'static,
) -> ApiResult<EntryPage> {
    get_swr(&format!("/api/entries?{}", q.to_query_string()), on_cached).await
}

pub async fn entry_swr(id: i64, on_cached: impl FnOnce(Entry) + 'static) -> ApiResult<Entry> {
    get_swr(&format!("/api/entries/{id}"), on_cached).await
}

pub async fn set_state(p: &EntryStatePatch) -> ApiResult<serde_json::Value> {
    with_body(Method::POST, "/api/entries/state", p).await
}

pub async fn mark_read(r: &MarkReadRequest) -> ApiResult<MarkReadResponse> {
    with_body(Method::POST, "/api/entries/mark-read", r).await
}

/// `{endpoint}?q=…` narrowed to what `scope` lists, with up to `scope.limit`
/// (else `limit`) results.
fn search_url(endpoint: &str, q: &str, limit: i64, scope: EntryQuery) -> String {
    let scope = EntryQuery {
        limit: scope.limit.or(Some(limit)),
        ..scope
    };
    format!(
        "{endpoint}?q={}&{}",
        encode_component(q),
        scope.to_query_string()
    )
}

/// Full-text search within what `scope` lists (all of it if it doesn't narrow).
pub async fn search(q: &str, scope: EntryQuery) -> ApiResult<Vec<SearchHit>> {
    get(&search_url("/api/search", q, 200, scope)).await
}

// ── Data & settings ─────────────────────────────────────────────────────────

pub async fn media_settings() -> ApiResult<MediaSettings> {
    get("/api/settings/media").await
}

pub async fn ui_settings() -> ApiResult<UiSettings> {
    get("/api/settings/ui").await
}

pub async fn ui_settings_swr(
    on_cached: impl FnOnce(UiSettings) + 'static,
) -> ApiResult<UiSettings> {
    get_swr("/api/settings/ui", on_cached).await
}

pub async fn save_ui_settings(s: &UiSettings) -> ApiResult<UiSettings> {
    with_body(Method::PUT, "/api/settings/ui", s).await
}

pub async fn fetch_settings() -> ApiResult<FetchSettings> {
    get("/api/settings/fetch").await
}

pub async fn save_fetch_settings(s: &FetchSettings) -> ApiResult<FetchSettings> {
    with_body(Method::PUT, "/api/settings/fetch", s).await
}

pub async fn save_media_settings(s: &MediaSettings) -> ApiResult<MediaSettings> {
    with_body(Method::PUT, "/api/settings/media", s).await
}

/// Reset `fetch`, `media` or `ui` to defaults; returns the defaults.
pub async fn reset_settings(group: &str) -> ApiResult<serde_json::Value> {
    send(Request::post(&format!("/api/settings/{group}/reset")), None).await
}

pub async fn full_text(id: i64) -> ApiResult<Entry> {
    send(Request::post(&format!("/api/entries/{id}/full-text")), None).await
}

pub async fn refetch(id: i64) -> ApiResult<RefreshReport> {
    send(Request::post(&format!("/api/feeds/{id}/refetch")), None).await
}

pub async fn feed_health() -> ApiResult<Vec<Feed>> {
    get("/api/feeds/health").await
}

pub async fn opml_preview(xml: String) -> ApiResult<OpmlPreview> {
    send(
        Request::post("/api/opml/preview"),
        Some((xml, "text/x-opml")),
    )
    .await
}

pub async fn opml_import(r: &OpmlImportRequest) -> ApiResult<ImportReport> {
    with_body(Method::POST, "/api/opml/import", r).await
}

pub async fn vacuum() -> ApiResult<()> {
    send::<serde_json::Value>(Request::post("/api/maintenance/vacuum"), None)
        .await
        .map(|_| ())
}

pub async fn clear_cache() -> ApiResult<serde_json::Value> {
    send(Request::post("/api/maintenance/clear-cache"), None).await
}

pub async fn health() -> ApiResult<serde_json::Value> {
    get("/api/health").await
}

pub async fn reindex() -> ApiResult<()> {
    send::<serde_json::Value>(Request::post("/api/maintenance/reindex"), None)
        .await
        .map(|_| ())
}

pub async fn save_playback(id: i64, p: &Playback) -> ApiResult<()> {
    with_body(Method::PUT, &format!("/api/entries/{id}/playback"), p).await
}

pub async fn transcript(id: i64) -> ApiResult<Transcript> {
    get(&format!("/api/entries/{id}/transcript")).await
}

pub async fn rules() -> ApiResult<Vec<Rule>> {
    get("/api/rules").await
}

pub async fn create_rule(r: &RuleInput) -> ApiResult<Rule> {
    with_body(Method::POST, "/api/rules", r).await
}

pub async fn update_rule(id: i64, r: &RuleInput) -> ApiResult<Rule> {
    with_body(Method::PUT, &format!("/api/rules/{id}"), r).await
}

pub async fn delete_rule(id: i64) -> ApiResult<()> {
    delete(&format!("/api/rules/{id}")).await
}

pub async fn test_rule(r: &RuleInput) -> ApiResult<RuleTestResult> {
    with_body(Method::POST, "/api/rules/test", r).await
}

pub async fn run_rule(id: i64) -> ApiResult<RuleRunResult> {
    send(Request::post(&format!("/api/rules/{id}/run")), None).await
}

pub async fn import_rules(rules: &[RuleInput]) -> ApiResult<serde_json::Value> {
    with_body(Method::POST, "/api/rules/import", &rules).await
}

pub async fn inboxes() -> ApiResult<Vec<Inbox>> {
    get("/api/inboxes").await
}

pub async fn create_inbox(n: &NewInbox) -> ApiResult<Inbox> {
    with_body(Method::POST, "/api/inboxes", n).await
}

pub async fn update_inbox(id: i64, p: &InboxPatch) -> ApiResult<Inbox> {
    with_body(Method::PATCH, &format!("/api/inboxes/{id}"), p).await
}

pub async fn rotate_inbox_secret(id: i64) -> ApiResult<Inbox> {
    send(Request::post(&format!("/api/inboxes/{id}/secret")), None).await
}

pub async fn delete_inbox(id: i64) -> ApiResult<()> {
    delete(&format!("/api/inboxes/{id}")).await
}

pub async fn delete_entry(id: i64) -> ApiResult<()> {
    delete(&format!("/api/entries/{id}")).await
}

pub async fn lists() -> ApiResult<Vec<FeedList>> {
    get("/api/lists").await
}

pub async fn create_list(l: &ListInput) -> ApiResult<FeedList> {
    with_body(Method::POST, "/api/lists", l).await
}

pub async fn update_list(id: i64, l: &ListInput) -> ApiResult<FeedList> {
    with_body(Method::PUT, &format!("/api/lists/{id}"), l).await
}

pub async fn patch_list_feeds(id: i64, p: &ListFeedsPatch) -> ApiResult<FeedList> {
    with_body(Method::POST, &format!("/api/lists/{id}/feeds"), p).await
}

pub async fn delete_list(id: i64) -> ApiResult<()> {
    delete(&format!("/api/lists/{id}")).await
}

pub async fn smart_folders() -> ApiResult<Vec<SmartFolder>> {
    get("/api/smart-folders").await
}

pub async fn create_smart(s: &SmartFolderInput) -> ApiResult<SmartFolder> {
    with_body(Method::POST, "/api/smart-folders", s).await
}

pub async fn update_smart(id: i64, s: &SmartFolderInput) -> ApiResult<SmartFolder> {
    with_body(Method::PUT, &format!("/api/smart-folders/{id}"), s).await
}

pub async fn delete_smart(id: i64) -> ApiResult<()> {
    delete(&format!("/api/smart-folders/{id}")).await
}

pub async fn channels() -> ApiResult<Vec<Channel>> {
    get("/api/notification-channels").await
}

pub async fn create_channel(c: &ChannelInput) -> ApiResult<Channel> {
    with_body(Method::POST, "/api/notification-channels", c).await
}

pub async fn update_channel(id: i64, c: &ChannelInput) -> ApiResult<Channel> {
    with_body(Method::PUT, &format!("/api/notification-channels/{id}"), c).await
}

pub async fn delete_channel(id: i64) -> ApiResult<()> {
    delete(&format!("/api/notification-channels/{id}")).await
}

pub async fn test_channel(id: i64) -> ApiResult<()> {
    send(
        Request::post(&format!("/api/notification-channels/{id}/test")),
        None,
    )
    .await
}

pub async fn vapid_key() -> ApiResult<serde_json::Value> {
    get("/api/notification-channels/vapid").await
}

pub async fn notifications_list() -> ApiResult<Vec<Notification>> {
    get("/api/notifications?limit=20").await
}

pub async fn integrations() -> ApiResult<Vec<IntegrationState>> {
    get("/api/integrations").await
}

pub async fn save_integration(kind: &str, i: &IntegrationInput) -> ApiResult<IntegrationState> {
    with_body(Method::PUT, &format!("/api/integrations/{kind}"), i).await
}

pub async fn save_entry(id: i64, kind: &str, r: &SaveRequest) -> ApiResult<SaveResult> {
    with_body(Method::POST, &format!("/api/entries/{id}/save/{kind}"), r).await
}

pub async fn custom_integrations() -> ApiResult<Vec<CustomIntegration>> {
    get("/api/integrations/custom").await
}

pub async fn create_custom(c: &CustomIntegrationInput) -> ApiResult<CustomIntegration> {
    with_body(Method::POST, "/api/integrations/custom", c).await
}

pub async fn update_custom(id: i64, c: &CustomIntegrationInput) -> ApiResult<CustomIntegration> {
    with_body(Method::PUT, &format!("/api/integrations/custom/{id}"), c).await
}

pub async fn delete_custom(id: i64) -> ApiResult<()> {
    delete(&format!("/api/integrations/custom/{id}")).await
}

pub async fn preview_custom(
    c: &CustomIntegrationInput,
    entry_id: i64,
) -> ApiResult<RenderedRequest> {
    with_body(
        Method::POST,
        "/api/integrations/custom/preview",
        &serde_json::json!({ "integration": c, "entry_id": entry_id }),
    )
    .await
}

pub async fn run_custom(entry_id: i64, cid: i64, r: &SaveRequest) -> ApiResult<SaveResult> {
    with_body(
        Method::POST,
        &format!("/api/entries/{entry_id}/custom/{cid}"),
        r,
    )
    .await
}

pub async fn import_integrations(x: &IntegrationsExport) -> ApiResult<serde_json::Value> {
    with_body(Method::POST, "/api/integrations/import", x).await
}

pub async fn notion_databases(token: Option<String>) -> ApiResult<Vec<(String, String)>> {
    let v: Vec<serde_json::Value> = with_body(
        Method::POST,
        "/api/integrations/notion/databases",
        &serde_json::json!({ "token": token }),
    )
    .await?;
    Ok(v.into_iter()
        .filter_map(|d| {
            Some((
                d["id"].as_str()?.to_string(),
                d["name"].as_str()?.to_string(),
            ))
        })
        .collect())
}

pub async fn notion_properties(db: &str) -> ApiResult<Vec<(String, String)>> {
    let v: Vec<serde_json::Value> = get(&format!(
        "/api/integrations/notion/databases/{}/properties",
        encode_component(db)
    ))
    .await?;
    Ok(v.into_iter()
        .filter_map(|d| {
            Some((
                d["name"].as_str()?.to_string(),
                d["id"].as_str()?.to_string(),
            ))
        })
        .collect())
}

pub async fn feed_stats() -> ApiResult<Vec<FeedStats>> {
    get("/api/feeds/stats").await
}

/// `op` is the operation object, e.g. `{"op": "unsubscribe"}`.
pub async fn bulk_feeds(ids: &[i64], op: serde_json::Value) -> ApiResult<()> {
    let mut body = op;
    body["feed_ids"] = serde_json::json!(ids);
    with_body(Method::POST, "/api/feeds/bulk", &body).await
}

pub async fn rsshub_routes(q: &str, category: &str, lang: &str) -> ApiResult<RouteSearch> {
    get(&format!(
        "/api/rsshub/routes?q={}&category={}&lang={}&limit=80",
        encode_component(q),
        encode_component(category),
        encode_component(lang)
    ))
    .await
}

pub async fn fetch_opml(url: &str) -> ApiResult<String> {
    with_body(
        Method::POST,
        "/api/opml/fetch",
        &serde_json::json!({ "url": url }),
    )
    .await
}

pub async fn scrape_preview(url: &str, config: &ScrapeConfig) -> ApiResult<ScrapePreview> {
    with_body(
        Method::POST,
        "/api/scrape/preview",
        &serde_json::json!({ "url": url, "config": config }),
    )
    .await
}

pub async fn set_inbox_imap(id: i64, i: &ImapInput) -> ApiResult<Inbox> {
    with_body(Method::PUT, &format!("/api/inboxes/{id}/imap"), i).await
}

pub async fn check_inbox_mail(id: i64) -> ApiResult<serde_json::Value> {
    send(
        Request::post(&format!("/api/inboxes/{id}/imap/check")),
        None,
    )
    .await
}

// ── AI ──────────────────────────────────────────────────────────────────────

pub async fn ai_settings() -> ApiResult<AiSettings> {
    get("/api/settings/ai").await
}

pub async fn save_ai_settings(s: &AiSettings) -> ApiResult<AiSettings> {
    with_body(Method::PUT, "/api/settings/ai", s).await
}

pub async fn ai_providers() -> ApiResult<Vec<AiProvider>> {
    get("/api/ai/providers").await
}

pub async fn create_ai_provider(p: &AiProviderInput) -> ApiResult<AiProvider> {
    with_body(Method::POST, "/api/ai/providers", p).await
}

pub async fn update_ai_provider(id: i64, p: &AiProviderInput) -> ApiResult<AiProvider> {
    with_body(Method::PUT, &format!("/api/ai/providers/{id}"), p).await
}

pub async fn delete_ai_provider(id: i64) -> ApiResult<()> {
    delete(&format!("/api/ai/providers/{id}")).await
}

pub async fn test_ai_provider(id: i64) -> ApiResult<ProviderTest> {
    send(Request::post(&format!("/api/ai/providers/{id}/test")), None).await
}

pub async fn ai_usage(days: i64) -> ApiResult<Vec<UsageRow>> {
    get(&format!("/api/ai/usage?days={days}")).await
}

pub async fn summarize(id: i64, req: &SummaryRequest) -> ApiResult<Option<AiSummary>> {
    with_body(Method::POST, &format!("/api/entries/{id}/summary"), req).await
}

pub async fn translate(req: &TranslateRequest) -> ApiResult<Vec<EntryTranslation>> {
    with_body(Method::POST, "/api/ai/translate", req).await
}

pub async fn rank(ids: &[i64]) -> ApiResult<Vec<i64>> {
    with_body(
        Method::POST,
        "/api/ai/rank",
        &RankRequest {
            entry_ids: ids.to_vec(),
        },
    )
    .await
}

pub async fn chats() -> ApiResult<Vec<ChatSession>> {
    get("/api/ai/chats").await
}

pub async fn create_chat() -> ApiResult<ChatSession> {
    with_body(Method::POST, "/api/ai/chats", &NewChat::default()).await
}

pub async fn chat(id: i64) -> ApiResult<ChatThread> {
    get(&format!("/api/ai/chats/{id}")).await
}

pub async fn delete_chat(id: i64) -> ApiResult<()> {
    delete(&format!("/api/ai/chats/{id}")).await
}

pub async fn send_chat(id: i64, input: &ChatInput) -> ApiResult<ChatThread> {
    with_body(Method::POST, &format!("/api/ai/chats/{id}/messages"), input).await
}

pub async fn retry_chat(id: i64) -> ApiResult<ChatThread> {
    send(Request::post(&format!("/api/ai/chats/{id}/retry")), None).await
}

pub async fn stop_chat(id: i64) -> ApiResult<()> {
    send::<serde_json::Value>(Request::post(&format!("/api/ai/chats/{id}/stop")), None)
        .await
        .map(|_| ())
}

/// Upload a file for a chat message (the browser's `File`).
pub async fn upload_chat_file(file: &web_sys::File) -> ApiResult<UploadedFile> {
    let url = format!("/api/ai/files?name={}", encode_component(&file.name()));
    let mime = file.type_();
    let req = Request::post(&url)
        .header(
            "content-type",
            if mime.is_empty() {
                "application/octet-stream"
            } else {
                &mime
            },
        )
        .body(wasm_bindgen::JsValue::from(file.clone()))
        .map_err(net)?;
    let resp = req.send().await.map_err(net)?;
    let status = resp.status();
    let text = resp.text().await.map_err(net)?;
    if !(200..300).contains(&status) {
        let message = serde_json::from_str::<serde_json::Value>(&text)
            .ok()
            .and_then(|v| v.get("message").and_then(|m| m.as_str()).map(String::from))
            .unwrap_or_else(|| format!("HTTP {status}"));
        return Err(ApiError { status, message });
    }
    serde_json::from_str(&text).map_err(|e| ApiError {
        status,
        message: e.to_string(),
    })
}

pub async fn mcp_servers() -> ApiResult<Vec<McpServer>> {
    get("/api/ai/mcp").await
}

pub async fn create_mcp(m: &McpServerInput) -> ApiResult<McpServer> {
    with_body(Method::POST, "/api/ai/mcp", m).await
}

pub async fn update_mcp(id: i64, m: &McpServerInput) -> ApiResult<McpServer> {
    with_body(Method::PUT, &format!("/api/ai/mcp/{id}"), m).await
}

pub async fn delete_mcp(id: i64) -> ApiResult<()> {
    delete(&format!("/api/ai/mcp/{id}")).await
}

pub async fn refresh_mcp(id: i64) -> ApiResult<McpServer> {
    send(Request::post(&format!("/api/ai/mcp/{id}/refresh")), None).await
}

pub async fn ai_tasks() -> ApiResult<Vec<AiTaskDef>> {
    get("/api/ai/tasks").await
}

pub async fn create_ai_task(t: &AiTaskInput) -> ApiResult<AiTaskDef> {
    with_body(Method::POST, "/api/ai/tasks", t).await
}

pub async fn update_ai_task(id: i64, t: &AiTaskInput) -> ApiResult<AiTaskDef> {
    with_body(Method::PUT, &format!("/api/ai/tasks/{id}"), t).await
}

pub async fn delete_ai_task(id: i64) -> ApiResult<()> {
    delete(&format!("/api/ai/tasks/{id}")).await
}

pub async fn run_ai_task(id: i64) -> ApiResult<serde_json::Value> {
    send(Request::post(&format!("/api/ai/tasks/{id}/run")), None).await
}

/// Search by meaning within what `scope` lists (see [`search`]).
pub async fn semantic_search(q: &str, scope: EntryQuery) -> ApiResult<Vec<SemanticHit>> {
    get(&search_url("/api/ai/semantic/search", q, 100, scope)).await
}

pub async fn semantic_status() -> ApiResult<SemanticStatus> {
    get("/api/ai/semantic/status").await
}

pub async fn semantic_reindex() -> ApiResult<()> {
    send::<serde_json::Value>(Request::post("/api/ai/semantic/reindex"), None)
        .await
        .map(|_| ())
}

pub async fn related(id: i64) -> ApiResult<Vec<SemanticHit>> {
    get(&format!("/api/entries/{id}/related?limit=6")).await
}

pub async fn piper_voices() -> ApiResult<Vec<PiperVoice>> {
    get("/api/ai/piper/voices").await
}

pub async fn install_voice(key: &str) -> ApiResult<()> {
    send::<serde_json::Value>(
        Request::post(&format!("/api/ai/piper/voices/{}", encode_component(key))),
        None,
    )
    .await
    .map(|_| ())
}

pub async fn remove_voice(key: &str) -> ApiResult<()> {
    delete(&format!("/api/ai/piper/voices/{}", encode_component(key))).await
}

pub async fn transcribe(id: i64) -> ApiResult<Transcript> {
    send(
        Request::post(&format!("/api/entries/{id}/transcribe")),
        None,
    )
    .await
}

pub async fn highlights(entry_id: i64) -> ApiResult<Vec<Highlight>> {
    get(&format!("/api/entries/{entry_id}/highlights")).await
}

pub async fn create_highlight(entry_id: i64, h: &HighlightInput) -> ApiResult<Highlight> {
    with_body(
        Method::POST,
        &format!("/api/entries/{entry_id}/highlights"),
        h,
    )
    .await
}

pub async fn update_highlight(id: i64, p: &HighlightPatch) -> ApiResult<Highlight> {
    with_body(Method::PATCH, &format!("/api/highlights/{id}"), p).await
}

pub async fn delete_highlight(id: i64) -> ApiResult<()> {
    delete(&format!("/api/highlights/{id}")).await
}

pub async fn start_mcp_oauth(id: i64, origin: &str) -> ApiResult<OauthRedirect> {
    with_body(
        Method::POST,
        &format!("/api/ai/mcp/{id}/oauth"),
        &OauthStart {
            origin: origin.to_string(),
        },
    )
    .await
}

pub async fn sign_out_mcp(id: i64) -> ApiResult<()> {
    delete(&format!("/api/ai/mcp/{id}/oauth")).await
}
