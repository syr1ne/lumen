//! Lumen HTTP API: REST + Server-Sent Events, documented with OpenAPI.
//!
//! The router is UI-agnostic: the Leptos web app, the Tauri desktop shell and
//! third-party tools all talk to it the same way.

mod ai;
pub mod auth;
mod collections;
pub mod error;
mod integrations;
mod routes;
mod rules;

use std::{convert::Infallible, time::Duration};

use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, State},
    response::sse::{Event as SseEvent, KeepAlive, Sse},
    routing::{get, post},
};
use futures::Stream;
use lumen_core::Engine;
use tokio_stream::{StreamExt, wrappers::BroadcastStream};
use utoipa::OpenApi;

pub use routes::ApiDoc;

#[derive(Clone)]
pub struct AppState {
    pub engine: Engine,
}

/// Build the `/api` router.
pub fn router(engine: Engine) -> Router {
    let state = AppState { engine };
    Router::new()
        .route("/api/health", get(routes::health))
        .route("/api/auth/status", get(auth::status))
        .route("/api/auth/setup", post(auth::setup))
        .route("/api/auth/signup", post(auth::signup))
        .route("/api/auth/login", post(auth::login))
        .route("/api/auth/token", post(auth::token_login))
        .route("/api/auth/logout", post(auth::logout))
        .route(
            "/api/account",
            get(auth::account)
                .patch(auth::update_account)
                .delete(auth::delete_account),
        )
        .route("/api/account/password", post(auth::change_password))
        .route("/api/account/sessions", get(auth::sessions))
        .route(
            "/api/account/sessions/{id}",
            axum::routing::delete(auth::delete_session),
        )
        .route("/api/account/tokens", post(auth::create_token))
        .route(
            "/api/admin/users",
            get(auth::list_users).post(auth::create_user),
        )
        .route(
            "/api/admin/users/{id}",
            axum::routing::patch(auth::update_user).delete(auth::delete_user),
        )
        .route(
            "/api/settings/server",
            get(auth::get_server_settings).put(auth::put_server_settings),
        )
        .route("/api/tree", get(routes::tree))
        .route("/api/folders", post(routes::create_folder))
        .route(
            "/api/folders/{id}",
            get(routes::get_folder)
                .patch(routes::update_folder)
                .delete(routes::delete_folder),
        )
        .route("/api/folders/{id}/opml", get(routes::export_folder_opml))
        .route(
            "/api/feeds",
            get(routes::list_feeds).post(routes::subscribe),
        )
        .route("/api/feeds/health", get(routes::feed_health))
        .route("/api/feeds/stats", get(routes::feed_stats))
        .route("/api/rsshub/routes", get(routes::rsshub_routes))
        .route("/api/opml/fetch", post(routes::fetch_opml))
        .route("/api/scrape/preview", post(routes::scrape_preview))
        .route("/api/feeds/preview", post(routes::preview_feed))
        .route("/api/feeds/bulk", post(routes::bulk_feeds))
        .route(
            "/api/feeds/{id}",
            get(routes::get_feed)
                .patch(routes::update_feed)
                .delete(routes::delete_feed),
        )
        .route("/api/discover", post(routes::discover))
        .route("/api/refresh", post(routes::refresh))
        .route("/api/entries", get(routes::list_entries))
        .route("/api/entries/state", post(routes::set_entry_state))
        .route("/api/entries/mark-read", post(routes::mark_read))
        .route(
            "/api/entries/{id}",
            get(routes::get_entry).delete(collections::delete_entry),
        )
        .route("/api/search", get(routes::search))
        .route(
            "/api/settings/fetch",
            get(routes::get_fetch_settings).put(routes::put_fetch_settings),
        )
        .route("/api/proxy/image", get(routes::proxy_image))
        .route(
            "/api/settings/media",
            get(routes::get_media_settings).put(routes::put_media_settings),
        )
        .route(
            "/api/opml",
            get(routes::export_opml).post(routes::import_opml),
        )
        .route("/api/opml/preview", post(routes::preview_opml))
        .route("/api/opml/import", post(routes::import_opml_selected))
        .route("/api/entries/{id}/full-text", post(routes::full_text))
        .route(
            "/api/entries/{id}/playback",
            get(routes::get_playback).put(routes::put_playback),
        )
        .route("/api/entries/{id}/transcript", get(routes::transcript))
        .route("/api/entries/{id}/transcribe", post(routes::transcribe))
        .route("/api/feeds/{id}/refetch", post(routes::refetch_feed))
        .route(
            "/api/settings/ui",
            get(routes::get_ui_settings).put(routes::put_ui_settings),
        )
        .route("/api/settings/{group}/reset", post(routes::reset_settings))
        .route(
            "/api/settings/ai",
            get(ai::get_settings).put(ai::put_settings),
        )
        .route(
            "/api/ai/providers",
            get(ai::list_providers).post(ai::create_provider),
        )
        .route(
            "/api/ai/providers/{id}",
            axum::routing::put(ai::update_provider).delete(ai::delete_provider),
        )
        .route("/api/ai/providers/{id}/test", post(ai::test_provider))
        .route("/api/ai/usage", get(ai::usage))
        .route("/api/entries/{id}/summary", post(ai::summarize))
        .route("/api/ai/translate", post(ai::translate))
        .route("/api/ai/rank", post(ai::rank))
        .route("/api/ai/chats", get(ai::list_chats).post(ai::create_chat))
        .route(
            "/api/ai/chats/{id}",
            get(ai::get_chat)
                .patch(ai::update_chat)
                .delete(ai::delete_chat),
        )
        .route("/api/ai/chats/{id}/messages", post(ai::send_message))
        .route("/api/ai/chats/{id}/retry", post(ai::retry_chat))
        .route("/api/ai/chats/{id}/stop", post(ai::stop_chat))
        .route("/api/ai/chats/{id}/export", get(ai::export_chat))
        .route(
            "/api/ai/files",
            post(ai::upload_file).layer(DefaultBodyLimit::max(
                lumen_core::ai::chat::MAX_UPLOAD + 1024,
            )),
        )
        .route("/api/ai/mcp", get(ai::list_mcp).post(ai::create_mcp))
        .route(
            "/api/ai/mcp/{id}",
            axum::routing::put(ai::update_mcp).delete(ai::delete_mcp),
        )
        .route("/api/ai/mcp/{id}/refresh", post(ai::refresh_mcp))
        .route(
            "/api/ai/mcp/{id}/oauth",
            post(ai::start_oauth).delete(ai::sign_out_oauth),
        )
        .route("/api/ai/mcp/oauth/callback", get(ai::oauth_callback))
        .route("/api/ai/tasks", get(ai::list_tasks).post(ai::create_task))
        .route(
            "/api/ai/tasks/{id}",
            axum::routing::put(ai::update_task).delete(ai::delete_task),
        )
        .route("/api/ai/tasks/{id}/run", post(ai::run_task))
        .route("/api/ai/semantic/status", get(ai::semantic_status))
        .route("/api/ai/semantic/search", get(ai::semantic_search))
        .route("/api/ai/semantic/reindex", post(ai::semantic_reindex))
        .route("/api/entries/{id}/related", get(ai::related))
        .route("/api/entries/{id}/speech", get(ai::speech))
        .route(
            "/api/entries/{id}/highlights",
            get(ai::highlights).post(ai::create_highlight),
        )
        .route(
            "/api/highlights/{id}",
            axum::routing::patch(ai::update_highlight).delete(ai::delete_highlight),
        )
        .route("/api/ai/piper/voices", get(ai::piper_voices))
        .route(
            "/api/ai/piper/voices/{key}",
            post(ai::install_voice).delete(ai::remove_voice),
        )
        .route("/api/maintenance/vacuum", post(routes::vacuum))
        .route("/api/maintenance/reindex", post(routes::reindex))
        .route("/api/maintenance/clear-cache", post(routes::clear_cache))
        .route("/api/admin/backup", get(routes::backup))
        .route("/api/integrations", get(integrations::list))
        .route("/api/integrations/export", get(integrations::export))
        .route("/api/integrations/import", post(integrations::import))
        .route(
            "/api/integrations/custom",
            get(integrations::list_custom).post(integrations::create_custom),
        )
        .route(
            "/api/integrations/custom/preview",
            post(integrations::preview_custom),
        )
        .route(
            "/api/integrations/custom/{id}",
            axum::routing::put(integrations::update_custom).delete(integrations::delete_custom),
        )
        .route(
            "/api/integrations/notion/databases",
            post(integrations::notion_databases),
        )
        .route(
            "/api/integrations/notion/databases/{id}/properties",
            get(integrations::notion_properties),
        )
        .route(
            "/api/integrations/{kind}",
            axum::routing::put(integrations::save),
        )
        .route(
            "/api/entries/{id}/save/{kind}",
            post(integrations::save_entry),
        )
        .route(
            "/api/entries/{id}/custom/{cid}",
            post(integrations::run_custom),
        )
        .route(
            "/api/inboxes",
            get(collections::list_inboxes).post(collections::create_inbox),
        )
        .route(
            "/api/inboxes/{id}",
            axum::routing::patch(collections::update_inbox).delete(collections::delete_inbox),
        )
        .route(
            "/api/inboxes/{id}/secret",
            post(collections::rotate_inbox_secret),
        )
        .route(
            "/api/inboxes/{id}/webhook",
            post(collections::inbox_webhook),
        )
        .route(
            "/api/inboxes/{id}/imap",
            axum::routing::put(collections::set_inbox_imap),
        )
        .route(
            "/api/inboxes/{id}/imap/check",
            post(collections::check_inbox_mail),
        )
        .route(
            "/api/lists",
            get(collections::list_lists).post(collections::create_list),
        )
        .route(
            "/api/lists/{id}",
            get(collections::get_list)
                .put(collections::update_list)
                .delete(collections::delete_list),
        )
        .route("/api/lists/{id}/feeds", post(collections::patch_list_feeds))
        .route(
            "/api/smart-folders",
            get(collections::list_smart).post(collections::create_smart),
        )
        .route(
            "/api/smart-folders/{id}",
            axum::routing::put(collections::update_smart).delete(collections::delete_smart),
        )
        .route("/public/lists/{file}", get(collections::public_list))
        .route(
            "/api/rules",
            get(rules::list_rules).post(rules::create_rule),
        )
        .route("/api/rules/test", post(rules::test_rule))
        .route("/api/rules/export", get(rules::export_rules))
        .route("/api/rules/import", post(rules::import_rules))
        .route(
            "/api/rules/{id}",
            get(rules::get_rule)
                .put(rules::update_rule)
                .delete(rules::delete_rule),
        )
        .route("/api/rules/{id}/run", post(rules::run_rule))
        .route("/api/notifications", get(rules::notifications))
        .route(
            "/api/notification-channels",
            get(rules::list_channels).post(rules::create_channel),
        )
        .route("/api/notification-channels/vapid", get(rules::vapid_key))
        .route(
            "/api/notification-channels/{id}",
            axum::routing::put(rules::update_channel).delete(rules::delete_channel),
        )
        .route(
            "/api/notification-channels/{id}/test",
            post(rules::test_channel),
        )
        .route("/api/notifications/read", post(rules::read_notifications))
        .route("/api/events", get(events))
        .route("/api/openapi.json", get(openapi))
        .layer(DefaultBodyLimit::max(16 * 1024 * 1024))
        .layer(axum::middleware::from_fn_with_state(
            state.clone(),
            auth::require_auth,
        ))
        .with_state(state)
}

async fn openapi() -> Json<utoipa::openapi::OpenApi> {
    Json(ApiDoc::openapi())
}

/// Server-Sent Events stream of [`lumen_core::Event`]s.
///
/// Each SSE message has `event: <type>` and a JSON `data` payload. Slow clients
/// that fall behind receive a `resync` event and should refetch state.
#[utoipa::path(get, path = "/api/events", tag = "events",
    responses((status = 200, description = "text/event-stream of Event objects", body = lumen_core::Event)))]
pub async fn events(
    State(s): State<AppState>,
    user: auth::CurrentUser,
) -> Sse<impl Stream<Item = Result<SseEvent, Infallible>>> {
    let rx = s.engine.subscribe_events();
    let me = user.id;
    // Only events for everyone or for this user.
    let stream = BroadcastStream::new(rx)
        .filter(move |msg| match msg {
            Ok((to, _)) => to.is_none_or(|u| u == me),
            Err(_) => true,
        })
        .map(|msg| {
            Ok(match msg {
                Ok((_, ev)) => {
                    let data = serde_json::to_string(&ev).unwrap_or_default();
                    let kind = serde_json::to_value(&ev)
                        .ok()
                        .and_then(|v| v.get("type").and_then(|t| t.as_str()).map(String::from))
                        .unwrap_or_else(|| "message".into());
                    SseEvent::default().event(kind).data(data)
                }
                Err(_lagged) => SseEvent::default().event("resync").data("{}"),
            })
        });
    Sse::new(stream).keep_alive(KeepAlive::new().interval(Duration::from_secs(20)))
}
