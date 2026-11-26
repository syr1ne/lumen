use axum::{
    Json,
    extract::{Path, Query, State},
    http::{StatusCode, header},
    response::IntoResponse,
};
use lumen_core::{
    Event, FeedPreview, ImportReport, RefreshReport, SubscribeRequest, discover::Candidate,
};
use lumen_db::{
    Entry, Feed, Folder, Tree, ViewType,
    entries::{EntryPage, EntryQuery, EntryStatePatch, MarkReadRequest, Scope, SearchHit},
    feeds::FeedPatch,
    folders::{DeleteMode, FolderPatch, NewFolder},
    settings::{FetchSettings, MediaSettings, UiSettings},
};
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, OpenApi, ToSchema};

use crate::{
    AppState,
    auth::{Admin, CurrentUser},
    error::{ApiError, ApiResult, ErrorBody},
};

#[derive(OpenApi)]
#[openapi(
    info(title = "Lumen API", description = "Self-hosted RSS reader API. Sign in with a session cookie (`/api/auth/login`) or send a personal API token as `Authorization: Bearer`."),
    paths(
        health, crate::auth::status, crate::auth::setup, crate::auth::signup, crate::auth::login,
        crate::auth::token_login, crate::auth::logout, crate::auth::account, crate::auth::update_account,
        crate::auth::change_password, crate::auth::delete_account, crate::auth::sessions,
        crate::auth::delete_session, crate::auth::create_token, crate::auth::list_users,
        crate::auth::create_user, crate::auth::update_user, crate::auth::delete_user,
        crate::auth::get_server_settings, crate::auth::put_server_settings, tree, create_folder, get_folder, update_folder, delete_folder, export_folder_opml,
        list_feeds, subscribe, feed_health, feed_stats, preview_feed, bulk_feeds, get_feed, update_feed, delete_feed,
        discover, refresh, list_entries, set_entry_state, mark_read, get_entry, search,
        get_fetch_settings, put_fetch_settings, get_media_settings, put_media_settings, proxy_image,
        get_ui_settings, put_ui_settings, reset_settings, full_text, refetch_feed, preview_opml,
        get_playback, put_playback, transcript, transcribe, rsshub_routes, fetch_opml, scrape_preview,
        crate::rules::list_rules, crate::rules::create_rule, crate::rules::get_rule,
        crate::rules::update_rule, crate::rules::delete_rule, crate::rules::test_rule,
        crate::rules::run_rule, crate::rules::export_rules, crate::rules::import_rules,
        crate::rules::notifications, crate::rules::read_notifications,
        crate::integrations::list, crate::integrations::save, crate::integrations::save_entry,
        crate::integrations::notion_databases, crate::integrations::notion_properties,
        crate::integrations::list_custom, crate::integrations::create_custom, crate::integrations::update_custom,
        crate::integrations::delete_custom, crate::integrations::preview_custom, crate::integrations::run_custom,
        crate::integrations::export, crate::integrations::import,
        crate::rules::list_channels, crate::rules::create_channel, crate::rules::update_channel,
        crate::rules::delete_channel, crate::rules::test_channel, crate::rules::vapid_key,
        crate::collections::list_inboxes, crate::collections::create_inbox, crate::collections::update_inbox,
        crate::collections::rotate_inbox_secret, crate::collections::delete_inbox, crate::collections::inbox_webhook,
        crate::collections::delete_entry, crate::collections::set_inbox_imap, crate::collections::check_inbox_mail, crate::collections::list_lists, crate::collections::create_list,
        crate::collections::get_list, crate::collections::update_list, crate::collections::patch_list_feeds,
        crate::collections::delete_list, crate::collections::list_smart, crate::collections::create_smart,
        crate::collections::update_smart, crate::collections::delete_smart,
        import_opml_selected, export_opml, import_opml, vacuum, reindex, backup, clear_cache,
        crate::ai::get_settings, crate::ai::put_settings, crate::ai::list_providers,
        crate::ai::create_provider, crate::ai::update_provider, crate::ai::delete_provider,
        crate::ai::test_provider, crate::ai::usage, crate::ai::summarize, crate::ai::translate,
        crate::ai::rank, crate::ai::list_chats, crate::ai::create_chat, crate::ai::get_chat,
        crate::ai::update_chat, crate::ai::delete_chat, crate::ai::send_message, crate::ai::retry_chat,
        crate::ai::stop_chat, crate::ai::export_chat, crate::ai::upload_file, crate::ai::list_mcp,
        crate::ai::create_mcp, crate::ai::update_mcp, crate::ai::delete_mcp, crate::ai::refresh_mcp,
        crate::ai::list_tasks, crate::ai::create_task, crate::ai::update_task, crate::ai::delete_task,
        crate::ai::run_task, crate::ai::semantic_status, crate::ai::semantic_search,
        crate::ai::semantic_reindex, crate::ai::related, crate::ai::speech, crate::ai::piper_voices,
        crate::ai::install_voice, crate::ai::remove_voice, crate::ai::highlights,
        crate::ai::create_highlight, crate::ai::update_highlight, crate::ai::delete_highlight,
        crate::ai::start_oauth, crate::ai::sign_out_oauth, crate::ai::oauth_callback,
        crate::events,
    ),
    components(schemas(ErrorBody, Scope, ViewType)),
    tags(
        (name = "accounts", description = "Sign-in, your account, API tokens and user administration"),
        (name = "subscriptions", description = "Folders and feeds"),
        (name = "entries", description = "Timeline, reading state and search"),
        (name = "rules", description = "Automation rules and notifications"),
        (name = "collections", description = "Inboxes, lists and smart folders"),
        (name = "integrations", description = "Send entries to other services"),
        (name = "ai", description = "AI providers, summaries, translation, chat and tasks"),
        (name = "settings"), (name = "data"), (name = "events")
    )
)]
pub struct ApiDoc;

/// Most ids accepted in one bulk request.
const MAX_IDS: usize = 10_000;

#[derive(Serialize, ToSchema)]
pub struct Health {
    status: &'static str,
    version: &'static str,
}

#[utoipa::path(get, path = "/api/health", tag = "data", responses((status = 200, body = Health)))]
pub async fn health() -> Json<Health> {
    Json(Health {
        status: "ok",
        version: env!("CARGO_PKG_VERSION"),
    })
}

// ── Subscriptions ───────────────────────────────────────────────────────────

/// The full sidebar tree: nested folders, feeds and rolled-up unread counts.
#[utoipa::path(get, path = "/api/tree", tag = "subscriptions", responses((status = 200, body = Tree)))]
pub async fn tree(State(s): State<AppState>, u: CurrentUser) -> ApiResult<Json<Tree>> {
    Ok(Json(s.engine.db().tree(u.id).await?))
}

#[utoipa::path(post, path = "/api/folders", tag = "subscriptions", request_body = NewFolder,
    responses((status = 201, body = Folder), (status = 404, body = ErrorBody), (status = 422, body = ErrorBody)))]
pub async fn create_folder(
    State(s): State<AppState>,
    u: CurrentUser,
    Json(body): Json<NewFolder>,
) -> ApiResult<(StatusCode, Json<Folder>)> {
    let f = s.engine.db().create_folder(u.id, body).await?;
    u.emit(&s, Event::TreeChanged);
    Ok((StatusCode::CREATED, Json(f)))
}

#[utoipa::path(get, path = "/api/folders/{id}", tag = "subscriptions", params(("id" = i64, Path)),
    responses((status = 200, body = Folder), (status = 404, body = ErrorBody)))]
pub async fn get_folder(
    State(s): State<AppState>,
    u: CurrentUser,
    Path(id): Path<i64>,
) -> ApiResult<Json<Folder>> {
    u.owns(&s, "folders", id).await?;
    Ok(Json(s.engine.db().folder(id).await?))
}

/// Rename, re-style, re-parent (cycle-safe) or reorder a folder.
#[utoipa::path(patch, path = "/api/folders/{id}", tag = "subscriptions", params(("id" = i64, Path)),
    request_body = FolderPatch,
    responses((status = 200, body = Folder), (status = 404, body = ErrorBody), (status = 422, body = ErrorBody)))]
pub async fn update_folder(
    State(s): State<AppState>,
    u: CurrentUser,
    Path(id): Path<i64>,
    Json(body): Json<FolderPatch>,
) -> ApiResult<Json<Folder>> {
    u.owns(&s, "folders", id).await?;
    let f = s.engine.db().update_folder(id, body).await?;
    u.emit(&s, Event::TreeChanged);
    Ok(Json(f))
}

#[derive(Deserialize, IntoParams)]
pub struct DeleteFolderParams {
    #[serde(default)]
    mode: DeleteMode,
}

#[utoipa::path(delete, path = "/api/folders/{id}", tag = "subscriptions",
    params(("id" = i64, Path), DeleteFolderParams),
    responses((status = 204), (status = 404, body = ErrorBody)))]
pub async fn delete_folder(
    State(s): State<AppState>,
    u: CurrentUser,
    Path(id): Path<i64>,
    Query(p): Query<DeleteFolderParams>,
) -> ApiResult<StatusCode> {
    u.owns(&s, "folders", id).await?;
    s.engine.db().delete_folder(id, p.mode).await?;
    u.emit(&s, Event::TreeChanged);
    u.emit(&s, Event::UnreadChanged);
    Ok(StatusCode::NO_CONTENT)
}

/// Export one folder subtree as OPML.
#[utoipa::path(get, path = "/api/folders/{id}/opml", tag = "data", params(("id" = i64, Path)),
    responses((status = 200, content_type = "text/x-opml", body = String), (status = 404, body = ErrorBody)))]
pub async fn export_folder_opml(
    State(s): State<AppState>,
    u: CurrentUser,
    Path(id): Path<i64>,
) -> ApiResult<impl IntoResponse> {
    let tree = s.engine.db().tree(u.id).await?;
    fn find(nodes: &[lumen_db::FolderNode], id: i64) -> Option<&lumen_db::FolderNode> {
        nodes.iter().find_map(|n| {
            if n.folder.id == id {
                Some(n)
            } else {
                find(&n.children, id)
            }
        })
    }
    let node = find(&tree.folders, id).ok_or_else(ApiError::not_found)?;
    Ok(opml_response(
        lumen_core::opml::export_folder(node),
        &node.folder.name,
    ))
}

#[utoipa::path(get, path = "/api/feeds", tag = "subscriptions", responses((status = 200, body = Vec<Feed>)))]
pub async fn list_feeds(State(s): State<AppState>, u: CurrentUser) -> ApiResult<Json<Vec<Feed>>> {
    Ok(Json(s.engine.db().feeds(u.id).await?))
}

/// Subscribe to a feed URL, site URL or `rsshub://` route. Fetches it immediately.
#[utoipa::path(post, path = "/api/feeds", tag = "subscriptions", request_body = SubscribeRequest,
    responses((status = 201, body = Feed), (status = 409, body = ErrorBody, description = "Already subscribed"),
        (status = 422, body = ErrorBody, description = "Not a feed"), (status = 502, body = ErrorBody)))]
pub async fn subscribe(
    State(s): State<AppState>,
    u: CurrentUser,
    Json(body): Json<SubscribeRequest>,
) -> ApiResult<(StatusCode, Json<Feed>)> {
    Ok((
        StatusCode::CREATED,
        Json(s.engine.subscribe(u.id, body).await?),
    ))
}

/// Feeds whose last refresh failed, with their last error.
#[utoipa::path(get, path = "/api/feeds/health", tag = "subscriptions", responses((status = 200, body = Vec<Feed>)))]
pub async fn feed_health(State(s): State<AppState>, u: CurrentUser) -> ApiResult<Json<Vec<Feed>>> {
    Ok(Json(s.engine.db().broken_feeds(u.id).await?))
}

#[derive(Deserialize, ToSchema)]
pub struct UrlBody {
    url: String,
}

/// Fetch and parse a feed without subscribing.
#[utoipa::path(post, path = "/api/feeds/preview", tag = "subscriptions", request_body = UrlBody,
    responses((status = 200, body = FeedPreview), (status = 422, body = ErrorBody), (status = 502, body = ErrorBody)))]
pub async fn preview_feed(
    State(s): State<AppState>,
    u: CurrentUser,
    Json(b): Json<UrlBody>,
) -> ApiResult<Json<FeedPreview>> {
    Ok(Json(s.engine.preview(u.id, &b.url).await?))
}

/// Find feeds on a web page (or confirm the URL is itself a feed).
#[utoipa::path(post, path = "/api/discover", tag = "subscriptions", request_body = UrlBody,
    responses((status = 200, body = Vec<Candidate>), (status = 502, body = ErrorBody)))]
pub async fn discover(
    State(s): State<AppState>,
    Json(b): Json<UrlBody>,
) -> ApiResult<Json<Vec<Candidate>>> {
    Ok(Json(s.engine.discover(&b.url).await?))
}

#[derive(Deserialize, ToSchema)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum BulkOp {
    Move {
        folder_id: Option<i64>,
    },
    SetView {
        view_type: ViewType,
    },
    Pause {
        paused: bool,
    },
    /// Refresh interval in seconds; `null` goes back to automatic.
    SetInterval {
        secs: Option<i64>,
    },
    Unsubscribe,
    Refresh,
}

#[derive(Deserialize, ToSchema)]
pub struct BulkRequest {
    feed_ids: Vec<i64>,
    #[serde(flatten)]
    op: BulkOp,
}

/// Apply one operation to many feeds.
#[utoipa::path(post, path = "/api/feeds/bulk", tag = "subscriptions", request_body = BulkRequest,
    responses((status = 204), (status = 404, body = ErrorBody)))]
pub async fn bulk_feeds(
    State(s): State<AppState>,
    u: CurrentUser,
    Json(b): Json<BulkRequest>,
) -> ApiResult<StatusCode> {
    let db = s.engine.db();
    if b.feed_ids.len() > MAX_IDS {
        return Err(ApiError::bad_request(format!(
            "at most {MAX_IDS} feeds at a time"
        )));
    }
    if db.owned_ids("feeds", &b.feed_ids, u.id).await?.len() != b.feed_ids.len() {
        return Err(ApiError::not_found());
    }
    match b.op {
        BulkOp::Refresh => s.engine.request_refresh(&b.feed_ids).await?,
        op => {
            for id in &b.feed_ids {
                match &op {
                    BulkOp::Move { folder_id } => {
                        db.update_feed(
                            *id,
                            FeedPatch {
                                folder_id: Some(*folder_id),
                                ..Default::default()
                            },
                        )
                        .await?;
                    }
                    BulkOp::SetView { view_type } => {
                        db.update_feed(
                            *id,
                            FeedPatch {
                                view_type: Some(*view_type),
                                ..Default::default()
                            },
                        )
                        .await?;
                    }
                    BulkOp::Pause { paused } => {
                        db.update_feed(
                            *id,
                            FeedPatch {
                                paused: Some(*paused),
                                ..Default::default()
                            },
                        )
                        .await?;
                    }
                    BulkOp::SetInterval { secs } => {
                        db.update_feed(
                            *id,
                            FeedPatch {
                                refresh_interval_override: Some(
                                    secs.filter(|s| *s > 0).map(|s| s.max(60)),
                                ),
                                ..Default::default()
                            },
                        )
                        .await?;
                    }
                    BulkOp::Unsubscribe => db.delete_feed(*id).await?,
                    BulkOp::Refresh => unreachable!(),
                }
            }
            u.emit(&s, Event::TreeChanged);
            u.emit(&s, Event::UnreadChanged);
        }
    }
    Ok(StatusCode::NO_CONTENT)
}

/// Per-feed activity for the feed manager.
#[utoipa::path(get, path = "/api/feeds/stats", tag = "subscriptions",
    responses((status = 200, body = Vec<lumen_types::FeedStats>)))]
pub async fn feed_stats(
    State(s): State<AppState>,
    u: CurrentUser,
) -> ApiResult<Json<Vec<lumen_types::FeedStats>>> {
    Ok(Json(s.engine.db().feed_stats(u.id).await?))
}

#[utoipa::path(get, path = "/api/feeds/{id}", tag = "subscriptions", params(("id" = i64, Path)),
    responses((status = 200, body = Feed), (status = 404, body = ErrorBody)))]
pub async fn get_feed(
    State(s): State<AppState>,
    u: CurrentUser,
    Path(id): Path<i64>,
) -> ApiResult<Json<Feed>> {
    u.owns(&s, "feeds", id).await?;
    Ok(Json(s.engine.db().feed(id).await?))
}

/// Custom title, folder, view, refresh interval, pause and per-feed overrides.
#[utoipa::path(patch, path = "/api/feeds/{id}", tag = "subscriptions", params(("id" = i64, Path)),
    request_body = FeedPatch,
    responses((status = 200, body = Feed), (status = 404, body = ErrorBody), (status = 422, body = ErrorBody)))]
pub async fn update_feed(
    State(s): State<AppState>,
    u: CurrentUser,
    Path(id): Path<i64>,
    Json(body): Json<FeedPatch>,
) -> ApiResult<Json<Feed>> {
    u.owns(&s, "feeds", id).await?;
    let f = s.engine.db().update_feed(id, body).await?;
    u.emit(&s, Event::TreeChanged);
    Ok(Json(f))
}

#[utoipa::path(delete, path = "/api/feeds/{id}", tag = "subscriptions", params(("id" = i64, Path)),
    responses((status = 204), (status = 404, body = ErrorBody)))]
pub async fn delete_feed(
    State(s): State<AppState>,
    u: CurrentUser,
    Path(id): Path<i64>,
) -> ApiResult<StatusCode> {
    u.owns(&s, "feeds", id).await?;
    s.engine.db().delete_feed(id).await?;
    u.emit(&s, Event::TreeChanged);
    u.emit(&s, Event::UnreadChanged);
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize, ToSchema, Default)]
pub struct RefreshRequest {
    feed_id: Option<i64>,
    folder_id: Option<i64>,
    /// Wait for a single feed's refresh and return its report.
    #[serde(default)]
    wait: bool,
}

#[derive(Serialize, ToSchema)]
pub struct RefreshResponse {
    queued: usize,
    report: Option<RefreshReport>,
}

/// Refresh one feed, a folder subtree, or everything (empty body).
#[utoipa::path(post, path = "/api/refresh", tag = "subscriptions", request_body = RefreshRequest,
    responses((status = 202, body = RefreshResponse), (status = 404, body = ErrorBody)))]
pub async fn refresh(
    State(s): State<AppState>,
    u: CurrentUser,
    body: Option<Json<RefreshRequest>>,
) -> ApiResult<(StatusCode, Json<RefreshResponse>)> {
    let req = body.map(|b| b.0).unwrap_or_default();
    let db = s.engine.db();
    if let Some(id) = req.feed_id {
        u.owns(&s, "feeds", id).await?;
    }
    if let Some(id) = req.folder_id {
        u.owns(&s, "folders", id).await?;
    }
    if let (Some(id), true) = (req.feed_id, req.wait) {
        let report = s.engine.refresh_feed(&db.feed(id).await?).await?;
        return Ok((
            StatusCode::OK,
            Json(RefreshResponse {
                queued: 0,
                report: Some(report),
            }),
        ));
    }
    let ids = match (req.feed_id, req.folder_id) {
        (Some(id), _) => vec![db.feed(id).await?.id],
        (None, Some(fid)) => {
            db.folder(fid).await?;
            db.feed_ids_in_folder(fid).await?
        }
        (None, None) => db
            .feeds(u.id)
            .await?
            .into_iter()
            .filter(|f| !f.paused)
            .map(|f| f.id)
            .collect(),
    };
    s.engine.request_refresh(&ids).await?;
    Ok((
        StatusCode::ACCEPTED,
        Json(RefreshResponse {
            queued: ids.len(),
            report: None,
        }),
    ))
}

// ── Entries ─────────────────────────────────────────────────────────────────

/// Timeline page with keyset pagination. Scope with one of `feed_id`, `folder_id`
/// (includes sub-folders), `inbox_id` or `view`.
#[utoipa::path(get, path = "/api/entries", tag = "entries", params(EntryQuery),
    responses((status = 200, body = EntryPage), (status = 422, body = ErrorBody)))]
pub async fn list_entries(
    State(s): State<AppState>,
    u: CurrentUser,
    Query(q): Query<EntryQuery>,
) -> ApiResult<Json<EntryPage>> {
    if let Some(id) = q.smart_id {
        return Ok(Json(s.engine.smart_entries(u.id, id, &q).await?));
    }
    Ok(Json(s.engine.db().list_entries(u.id, &q).await?))
}

#[utoipa::path(get, path = "/api/entries/{id}", tag = "entries", params(("id" = i64, Path)),
    responses((status = 200, body = Entry), (status = 404, body = ErrorBody)))]
pub async fn get_entry(
    State(s): State<AppState>,
    u: CurrentUser,
    Path(id): Path<i64>,
) -> ApiResult<Json<Entry>> {
    u.owns(&s, "entries", id).await?;
    Ok(Json(s.engine.db().entry(id).await?))
}

#[derive(Serialize, ToSchema)]
pub struct Affected {
    affected: u64,
}

/// Set read / starred / read-later on a batch of entries.
#[utoipa::path(post, path = "/api/entries/state", tag = "entries", request_body = EntryStatePatch,
    responses((status = 200, body = Affected)))]
pub async fn set_entry_state(
    State(s): State<AppState>,
    u: CurrentUser,
    Json(p): Json<EntryStatePatch>,
) -> ApiResult<Json<Affected>> {
    if p.ids.len() > MAX_IDS {
        return Err(ApiError::bad_request(format!(
            "at most {MAX_IDS} entries at a time"
        )));
    }
    let affected = s.engine.db().set_entry_state(u.id, &p).await?;
    if p.read.is_some() {
        u.emit(&s, Event::UnreadChanged);
    }
    // "When starred" rules run in the background.
    if p.starred == Some(true) {
        let (engine, ids, uid) = (s.engine.clone(), p.ids.clone(), u.id);
        tokio::spawn(async move {
            if let Err(e) = engine.on_starred(uid, &ids).await {
                tracing::warn!(error = %e, "starred rules failed");
            }
        });
    }
    Ok(Json(Affected { affected }))
}

#[derive(Serialize, ToSchema)]
pub struct MarkReadResponse {
    /// Pass these back to `/api/entries/state` with `read: false` to undo.
    ids: Vec<i64>,
}

/// Mark everything in a scope as read (optionally only older than a timestamp).
#[utoipa::path(post, path = "/api/entries/mark-read", tag = "entries", request_body = MarkReadRequest,
    responses((status = 200, body = MarkReadResponse)))]
pub async fn mark_read(
    State(s): State<AppState>,
    u: CurrentUser,
    Json(r): Json<MarkReadRequest>,
) -> ApiResult<Json<MarkReadResponse>> {
    let ids = s.engine.db().mark_scope_read(u.id, &r).await?;
    u.emit(&s, Event::UnreadChanged);
    Ok(Json(MarkReadResponse { ids }))
}

/// The words of a search; the other parameters are an [`EntryQuery`].
#[derive(Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct SearchParams {
    /// Words to search for.
    pub q: String,
}

/// Full-text search over titles, authors, summaries and content, best match
/// first. Takes the narrowing of `GET /api/entries` (`feed_id`, `folder_id`,
/// `view`, `list_id`, `inbox_id`, `smart_id`, `filter`) to search one list,
/// else searches the whole library. `limit` defaults to 50, at most 200;
/// paging and sort don't apply.
#[utoipa::path(get, path = "/api/search", tag = "entries", params(SearchParams, EntryQuery),
    responses((status = 200, body = Vec<SearchHit>), (status = 422, body = ErrorBody)))]
pub async fn search(
    State(s): State<AppState>,
    u: CurrentUser,
    Query(p): Query<SearchParams>,
    Query(scope): Query<EntryQuery>,
) -> ApiResult<Json<Vec<SearchHit>>> {
    Ok(Json(s.engine.search_entries(u.id, &p.q, &scope).await?))
}

// ── Settings ────────────────────────────────────────────────────────────────

#[utoipa::path(get, path = "/api/settings/fetch", tag = "settings", responses((status = 200, body = FetchSettings)))]
pub async fn get_fetch_settings(
    State(s): State<AppState>,
    _: Admin,
) -> ApiResult<Json<FetchSettings>> {
    Ok(Json(s.engine.db().settings().await?))
}

#[utoipa::path(put, path = "/api/settings/fetch", tag = "settings", request_body = FetchSettings,
    responses((status = 200, body = FetchSettings), (status = 422, body = ErrorBody)))]
pub async fn put_fetch_settings(
    State(s): State<AppState>,
    _: Admin,
    Json(v): Json<FetchSettings>,
) -> ApiResult<Json<FetchSettings>> {
    if v.concurrency == 0 || v.concurrency > 256 {
        return Err(ApiError::bad_request(
            "concurrency must be between 1 and 256",
        ));
    }
    if v.min_interval_secs < 60 || v.max_interval_secs < v.min_interval_secs {
        return Err(ApiError::bad_request(
            "intervals must be >= 60s and max >= min",
        ));
    }
    lumen_core::rsshub::validate_instance(&v.rsshub_url).map_err(ApiError::bad_request)?;
    for i in &v.rsshub_fallbacks {
        lumen_core::rsshub::validate_instance(&i.url).map_err(ApiError::bad_request)?;
    }
    let before: FetchSettings = s.engine.db().settings().await?;
    if before.rsshub_url != v.rsshub_url || before.rsshub_key != v.rsshub_key {
        s.engine.forget_rsshub_catalogue();
    }
    if let Some(p) = v.proxy.as_deref().filter(|p| !p.is_empty()) {
        reqwest_proxy_check(p)?;
    }
    s.engine.db().save_settings(&v).await?;
    Ok(Json(v))
}

fn reqwest_proxy_check(p: &str) -> ApiResult<()> {
    let u = url::Url::parse(p).map_err(|_| ApiError::bad_request("proxy is not a valid URL"))?;
    if !matches!(u.scheme(), "http" | "https" | "socks5" | "socks5h") {
        return Err(ApiError::bad_request("proxy must be http, https or socks5"));
    }
    Ok(())
}

#[utoipa::path(get, path = "/api/settings/media", tag = "settings", responses((status = 200, body = MediaSettings)))]
pub async fn get_media_settings(State(s): State<AppState>) -> ApiResult<Json<MediaSettings>> {
    Ok(Json(s.engine.db().settings().await?))
}

#[utoipa::path(put, path = "/api/settings/media", tag = "settings", request_body = MediaSettings,
    responses((status = 200, body = MediaSettings), (status = 422, body = ErrorBody)))]
pub async fn put_media_settings(
    State(s): State<AppState>,
    _: Admin,
    Json(v): Json<MediaSettings>,
) -> ApiResult<Json<MediaSettings>> {
    if v.image_cache_mb > 100_000 {
        return Err(ApiError::bad_request(
            "image_cache_mb must be at most 100000",
        ));
    }
    s.engine.db().save_settings(&v).await?;
    Ok(Json(v))
}

// ── Media ───────────────────────────────────────────────────────────────────

#[derive(Deserialize, IntoParams)]
pub struct ProxyParams {
    /// Absolute http(s) image URL.
    url: String,
    /// Answer with `Content-Disposition: attachment` (the "Download image" button).
    #[serde(default)]
    download: bool,
}

/// Fetch an image on the reader's behalf (no IP/referrer leak), cached on disk.
/// Responses are sandboxed so a proxied SVG can never run script.
#[utoipa::path(get, path = "/api/proxy/image", tag = "data", params(ProxyParams),
    responses((status = 200, description = "The image bytes", content_type = "image/*"),
        (status = 400, body = ErrorBody), (status = 415, body = ErrorBody), (status = 502, body = ErrorBody)))]
pub async fn proxy_image(
    State(s): State<AppState>,
    Query(p): Query<ProxyParams>,
) -> ApiResult<impl IntoResponse> {
    let img = s.engine.proxied_image(&p.url).await?;
    let disposition = if p.download {
        let name = p
            .url
            .split(['?', '#'])
            .next()
            .and_then(|u| u.rsplit('/').next())
            .filter(|n| !n.is_empty())
            .unwrap_or("image");
        let safe: String = name
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '-' || c == '.' {
                    c
                } else {
                    '_'
                }
            })
            .take(100)
            .collect();
        format!("attachment; filename=\"{safe}\"")
    } else {
        "inline".to_string()
    };
    Ok((
        [
            (header::CONTENT_DISPOSITION, disposition),
            (header::CONTENT_TYPE, img.content_type),
            // Private: the request was authenticated, so shared caches in
            // front of Lumen must not hand the image to anyone else.
            (
                header::CACHE_CONTROL,
                "private, max-age=604800, immutable".to_string(),
            ),
            (
                header::CONTENT_SECURITY_POLICY,
                "default-src 'none'; style-src 'unsafe-inline'; sandbox".to_string(),
            ),
        ],
        img.bytes,
    ))
}

// ── Data ────────────────────────────────────────────────────────────────────

fn opml_response(body: String, name: &str) -> impl IntoResponse + use<> {
    let safe: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect();
    (
        [
            (
                header::CONTENT_TYPE,
                "text/x-opml; charset=utf-8".to_string(),
            ),
            (
                header::CONTENT_DISPOSITION,
                format!("attachment; filename=\"{safe}.opml\""),
            ),
        ],
        body,
    )
}

#[derive(Deserialize, IntoParams)]
pub struct ExportParams {
    #[serde(default)]
    layout: lumen_types::OpmlLayout,
    /// Write `rsshub://` routes as full URLs on the configured instance.
    #[serde(default)]
    resolve_rsshub: bool,
}

#[utoipa::path(get, path = "/api/opml", tag = "data", params(ExportParams),
    responses((status = 200, content_type = "text/x-opml", body = String)))]
pub async fn export_opml(
    State(s): State<AppState>,
    u: CurrentUser,
    Query(p): Query<ExportParams>,
) -> ApiResult<impl IntoResponse> {
    Ok(opml_response(
        s.engine
            .export_opml_with(u.id, p.layout, p.resolve_rsshub)
            .await?,
        "lumen-subscriptions",
    ))
}

#[derive(Deserialize, IntoParams)]
pub struct RouteQuery {
    /// Words to look for (namespace, route name, path, website).
    #[serde(default)]
    q: String,
    category: Option<String>,
    /// Language prefix (`en`, `zh`, `fr`…); `all` or empty for every language.
    lang: Option<String>,
    limit: Option<usize>,
}

/// Search the primary RSSHub instance's route catalogue.
#[utoipa::path(get, path = "/api/rsshub/routes", tag = "subscriptions", params(RouteQuery),
    responses((status = 200, body = lumen_types::RouteSearch), (status = 422, body = ErrorBody)))]
pub async fn rsshub_routes(
    State(s): State<AppState>,
    Query(q): Query<RouteQuery>,
) -> ApiResult<Json<lumen_types::RouteSearch>> {
    let all = s.engine.rsshub_catalogue().await?;
    Ok(Json(lumen_core::rsshub::search(
        &all,
        &q.q,
        q.category.as_deref(),
        q.lang.as_deref(),
        q.limit.unwrap_or(60).clamp(1, 500),
    )))
}

#[derive(Deserialize, ToSchema)]
pub struct FetchOpml {
    url: String,
}

/// Download an OPML file (e.g. a public Lumen list) for the import preview.
#[utoipa::path(post, path = "/api/opml/fetch", tag = "data", request_body = FetchOpml,
    responses((status = 200, body = String, content_type = "text/x-opml"), (status = 422, body = ErrorBody)))]
pub async fn fetch_opml(State(s): State<AppState>, Json(f): Json<FetchOpml>) -> ApiResult<String> {
    Ok(s.engine.fetch_opml(&f.url).await?)
}

#[derive(Deserialize, ToSchema)]
pub struct ScrapeRequest {
    url: String,
    config: lumen_types::ScrapeConfig,
}

/// Fetch a page and preview the entries a scrape configuration finds.
#[utoipa::path(post, path = "/api/scrape/preview", tag = "subscriptions", request_body = ScrapeRequest,
    responses((status = 200, body = lumen_types::ScrapePreview), (status = 422, body = ErrorBody), (status = 502, body = ErrorBody)))]
pub async fn scrape_preview(
    State(s): State<AppState>,
    Json(r): Json<ScrapeRequest>,
) -> ApiResult<Json<lumen_types::ScrapePreview>> {
    Ok(Json(s.engine.scrape_preview(&r.url, &r.config).await?))
}

/// Parse an OPML file (raw XML body) and show what an import would add.
#[utoipa::path(post, path = "/api/opml/preview", tag = "data",
    request_body(content = String, content_type = "text/x-opml"),
    responses((status = 200, body = lumen_types::OpmlPreview), (status = 422, body = ErrorBody)))]
pub async fn preview_opml(
    State(s): State<AppState>,
    u: CurrentUser,
    body: String,
) -> ApiResult<Json<lumen_types::OpmlPreview>> {
    Ok(Json(s.engine.preview_opml(u.id, &body).await?))
}

/// Import selected feeds from an OPML document.
#[utoipa::path(post, path = "/api/opml/import", tag = "data", request_body = lumen_types::OpmlImportRequest,
    responses((status = 200, body = ImportReport), (status = 422, body = ErrorBody)))]
pub async fn import_opml_selected(
    State(s): State<AppState>,
    u: CurrentUser,
    Json(r): Json<lumen_types::OpmlImportRequest>,
) -> ApiResult<Json<ImportReport>> {
    Ok(Json(
        s.engine
            .import_opml_selected(u.id, &r.xml, r.folder_id, r.include.as_deref())
            .await?,
    ))
}

#[derive(Deserialize, IntoParams)]
pub struct ImportParams {
    /// Import under this folder instead of the root.
    folder_id: Option<i64>,
}

/// Import OPML (raw XML body). Nested folders are recreated; existing feeds are skipped.
#[utoipa::path(post, path = "/api/opml", tag = "data", params(ImportParams),
    request_body(content = String, content_type = "text/x-opml"),
    responses((status = 200, body = ImportReport), (status = 422, body = ErrorBody)))]
pub async fn import_opml(
    State(s): State<AppState>,
    u: CurrentUser,
    Query(p): Query<ImportParams>,
    body: String,
) -> ApiResult<Json<ImportReport>> {
    Ok(Json(s.engine.import_opml(u.id, &body, p.folder_id).await?))
}

/// Fetch the original page and extract the article text (cached on the entry).
#[utoipa::path(post, path = "/api/entries/{id}/full-text", tag = "entries", params(("id" = i64, Path)),
    responses((status = 200, body = Entry), (status = 404, body = ErrorBody), (status = 422, body = ErrorBody), (status = 502, body = ErrorBody)))]
pub async fn full_text(
    State(s): State<AppState>,
    u: CurrentUser,
    Path(id): Path<i64>,
) -> ApiResult<Json<Entry>> {
    u.owns(&s, "entries", id).await?;
    Ok(Json(s.engine.extract_full_text(id).await?))
}

/// Re-fetch a feed from scratch, ignoring HTTP caching.
#[utoipa::path(post, path = "/api/feeds/{id}/refetch", tag = "subscriptions", params(("id" = i64, Path)),
    responses((status = 200, body = RefreshReport), (status = 404, body = ErrorBody)))]
pub async fn refetch_feed(
    State(s): State<AppState>,
    u: CurrentUser,
    Path(id): Path<i64>,
) -> ApiResult<Json<RefreshReport>> {
    u.owns(&s, "feeds", id).await?;
    Ok(Json(s.engine.refetch_feed(id).await?))
}

#[utoipa::path(get, path = "/api/settings/ui", tag = "settings", responses((status = 200, body = UiSettings)))]
pub async fn get_ui_settings(
    State(s): State<AppState>,
    u: CurrentUser,
) -> ApiResult<Json<UiSettings>> {
    Ok(Json(s.engine.db().user_settings(u.id).await?))
}

#[utoipa::path(put, path = "/api/settings/ui", tag = "settings", request_body = UiSettings,
    responses((status = 200, body = UiSettings), (status = 422, body = ErrorBody)))]
pub async fn put_ui_settings(
    State(s): State<AppState>,
    u: CurrentUser,
    Json(v): Json<UiSettings>,
) -> ApiResult<Json<UiSettings>> {
    validate_ui(&v)?;
    if v.hover_delay_ms > 10_000 {
        return Err(ApiError::bad_request(
            "hover_delay_ms must be at most 10000",
        ));
    }
    s.engine.db().save_user_settings(u.id, &v).await?;
    Ok(Json(v))
}

fn validate_ui(v: &UiSettings) -> ApiResult<()> {
    const PRESETS: [&str; 9] = [
        "", "orange", "blue", "green", "purple", "pink", "red", "yellow", "gray",
    ];
    let hex = |s: &str| {
        s.len() == 7 && s.starts_with('#') && s[1..].chars().all(|c| c.is_ascii_hexdigit())
    };
    let bad = |m: &str| Err(ApiError::bad_request(m.to_string()));
    if !PRESETS.contains(&v.accent_color.as_str()) && !hex(&v.accent_color) {
        return bad("accent_color must be a preset name or #rrggbb");
    }
    if !(0.85..=1.3).contains(&v.ui_scale) {
        return bad("ui_scale must be between 0.85 and 1.3");
    }
    if !(12..=32).contains(&v.reader_font_size) {
        return bad("reader_font_size must be between 12 and 32");
    }
    if !(1.1..=2.2).contains(&v.reader_line_height) {
        return bad("reader_line_height must be between 1.1 and 2.2");
    }
    if !["default", "high_contrast", "soft", "warm"].contains(&v.reader_text_color.as_str()) {
        return bad("unknown reader_text_color");
    }
    if !["", "ymd", "dmy", "mdy"].contains(&v.date_format.as_str()) {
        return bad("unknown date_format");
    }
    if !["", "en", "zh-CN", "ja"].contains(&v.language.as_str()) {
        return bad("unknown language");
    }
    // Font names end up in CSS: letters, digits, spaces and a few marks only.
    for f in [&v.ui_font, &v.reader_font] {
        if f.len() > 100 || !f.chars().all(|c| c.is_alphanumeric() || " -_.".contains(c)) {
            return bad("font names may only contain letters, digits, spaces, - _ .");
        }
    }
    if v.custom_css.len() > 64 * 1024 {
        return bad("custom CSS is limited to 64 KB");
    }
    if v.trusted_domains.len() > 500 || v.toolbar_hidden.len() > 50 {
        return bad("too many items");
    }
    Ok(())
}

/// Reset a settings group (`fetch`, `media` or `ui`) to its defaults.
#[utoipa::path(post, path = "/api/settings/{group}/reset", tag = "settings", params(("group" = String, Path)),
    responses((status = 200, description = "The group's default values"), (status = 404, body = ErrorBody)))]
pub async fn reset_settings(
    State(s): State<AppState>,
    u: CurrentUser,
    Path(group): Path<String>,
) -> ApiResult<Json<serde_json::Value>> {
    let db = s.engine.db();
    let v = match group.as_str() {
        "fetch" => {
            require_admin(&u)?;
            db.reset_settings::<FetchSettings>().await?;
            serde_json::to_value(FetchSettings::default())
        }
        "media" => {
            require_admin(&u)?;
            db.reset_settings::<MediaSettings>().await?;
            serde_json::to_value(MediaSettings::default())
        }
        "ui" => {
            db.reset_user_settings::<UiSettings>(u.id).await?;
            serde_json::to_value(UiSettings::default())
        }
        _ => return Err(ApiError::not_found()),
    };
    Ok(Json(v.unwrap_or_default()))
}

fn require_admin(u: &CurrentUser) -> ApiResult<()> {
    if u.admin {
        Ok(())
    } else {
        Err(ApiError::new(
            StatusCode::FORBIDDEN,
            "forbidden",
            "only an admin can do this",
        ))
    }
}

#[utoipa::path(post, path = "/api/maintenance/vacuum", tag = "data", responses((status = 204)))]
pub async fn vacuum(State(s): State<AppState>, _: Admin) -> ApiResult<StatusCode> {
    s.engine.db().vacuum().await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Download a consistent copy of the whole database (every account). Keep
/// it with `secret.key` from the data folder: stored tokens need both.
#[utoipa::path(get, path = "/api/admin/backup", tag = "data",
    responses((status = 200, description = "SQLite database file", content_type = "application/vnd.sqlite3"), (status = 403, body = ErrorBody)))]
pub async fn backup(State(s): State<AppState>, _: Admin) -> ApiResult<impl IntoResponse> {
    // A private (0700), unpredictable folder: the copy holds every account.
    let dir = tempfile::Builder::new()
        .prefix("lumen-backup-")
        .tempdir()
        .map_err(|e| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "internal", e.to_string()))?;
    let path = dir.path().join("lumen.db");
    let result = s.engine.db().backup_to(&path).await;
    let bytes = match result {
        Ok(()) => tokio::fs::read(&path).await.map_err(|e| {
            ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "internal", e.to_string())
        }),
        Err(e) => Err(e.into()),
    };
    drop(dir);
    let name = format!("lumen-backup-{}.db", chrono::Utc::now().format("%Y-%m-%d"));
    Ok((
        [
            (header::CONTENT_TYPE, "application/vnd.sqlite3".to_string()),
            (
                header::CONTENT_DISPOSITION,
                format!("attachment; filename=\"{name}\""),
            ),
            (header::CACHE_CONTROL, "no-store".to_string()),
        ],
        bytes?,
    ))
}

#[derive(Serialize, ToSchema)]
pub struct Freed {
    bytes: u64,
}

/// Empty the image cache (it refills as images are viewed).
#[utoipa::path(post, path = "/api/maintenance/clear-cache", tag = "data",
    responses((status = 200, body = Freed), (status = 403, body = ErrorBody)))]
pub async fn clear_cache(State(s): State<AppState>, _: Admin) -> ApiResult<Json<Freed>> {
    Ok(Json(Freed {
        bytes: s.engine.clear_image_cache().await?,
    }))
}

#[utoipa::path(post, path = "/api/maintenance/reindex", tag = "data", responses((status = 204)))]
pub async fn reindex(State(s): State<AppState>, _: Admin) -> ApiResult<StatusCode> {
    s.engine.db().rebuild_search_index().await?;
    Ok(StatusCode::NO_CONTENT)
}

// ── Playback & transcripts ──────────────────────────────────────────────────

/// Saved playback position of an audio/video entry (`null` if none).
#[utoipa::path(get, path = "/api/entries/{id}/playback", tag = "entries", params(("id" = i64, Path)),
    responses((status = 200, body = Option<lumen_types::Playback>)))]
pub async fn get_playback(
    State(s): State<AppState>,
    u: CurrentUser,
    Path(id): Path<i64>,
) -> ApiResult<Json<Option<lumen_types::Playback>>> {
    u.owns(&s, "entries", id).await?;
    Ok(Json(s.engine.db().playback(id).await?))
}

/// Save the playback position (a position of 0 that isn't completed clears it).
#[utoipa::path(put, path = "/api/entries/{id}/playback", tag = "entries", params(("id" = i64, Path)),
    request_body = lumen_types::Playback,
    responses((status = 204), (status = 404, body = ErrorBody)))]
pub async fn put_playback(
    State(s): State<AppState>,
    u: CurrentUser,
    Path(id): Path<i64>,
    Json(p): Json<lumen_types::Playback>,
) -> ApiResult<StatusCode> {
    if !p.position_secs.is_finite() || p.duration_secs.is_some_and(|d| !d.is_finite()) {
        return Err(ApiError::bad_request("position must be a finite number"));
    }
    u.owns(&s, "entries", id).await?;
    s.engine.db().save_playback(id, &p).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// The episode transcript (`<podcast:transcript>`), fetched once and cached.
#[utoipa::path(get, path = "/api/entries/{id}/transcript", tag = "entries", params(("id" = i64, Path)),
    responses((status = 200, body = lumen_types::Transcript), (status = 404, body = ErrorBody), (status = 422, body = ErrorBody)))]
pub async fn transcript(
    State(s): State<AppState>,
    u: CurrentUser,
    Path(id): Path<i64>,
) -> ApiResult<Json<lumen_types::Transcript>> {
    u.owns(&s, "entries", id).await?;
    Ok(Json(s.engine.transcript(id).await?))
}

/// Transcribe an episode without a transcript (speech-to-text with the
/// transcription model). The result becomes the entry's transcript.
#[utoipa::path(post, path = "/api/entries/{id}/transcribe", tag = "ai", params(("id" = i64, Path)),
    responses((status = 200, body = lumen_types::Transcript), (status = 422, body = ErrorBody)))]
pub async fn transcribe(
    State(s): State<AppState>,
    u: CurrentUser,
    Path(id): Path<i64>,
) -> ApiResult<Json<lumen_types::Transcript>> {
    Ok(Json(s.engine.transcribe_entry(u.id, id).await?))
}
