//! The HTTP API under `/api/v1`: Axum routes, accounts and tokens, SSE and the
//! OpenAPI document that `apps/server/openapi.json` is generated from.
//!
//! The API is the only contract between the server and its clients (web,
//! desktop, and later the native mobile apps). Every route is documented with
//! `#[utoipa::path]` and listed in [`ApiDoc`]; CI fails when the committed
//! `openapi.json` no longer matches.

pub mod account;
pub mod admin;
pub mod auth;
pub mod discovery;
pub mod entries;
pub mod error;
pub mod events;
pub mod export;
pub mod feeds;
pub mod fetch_settings;
pub mod highlights;
pub mod image_cache;
pub mod jobs;
pub mod library;
pub mod limits;
pub mod lists;
pub mod manage;
pub mod media;
pub mod meta;
pub mod playback;
pub mod preferences;
pub mod public;
pub mod push;
pub mod rules;
pub mod settings;
pub mod smart_folders;

use std::{ops::Deref, sync::Arc};

use axum::{
    Router,
    extract::DefaultBodyLimit,
    middleware,
    routing::{delete, get, patch, post, put},
};
use lumen_core::{Fetcher, Guard, RsshubSettings};
use lumen_store::Store;
use tokio::sync::Notify;
use utoipa::{
    Modify, OpenApi,
    openapi::security::{ApiKey, ApiKeyValue, Http, HttpAuthScheme, SecurityScheme},
};

/// The API version clients see in `GET /api/v1/meta`; also the URL prefix.
pub const API_VERSION: u32 = 1;
/// Clients older than this should ask their user to update.
pub const MIN_CLIENT_VERSION: &str = "0.1.0";
/// Largest request body accepted (JSON); OPML uploads get their own limit.
pub const BODY_LIMIT: usize = 1024 * 1024;

/// Settings the API needs from the server's configuration.
#[derive(Debug, Clone, Default)]
pub struct ApiConfig {
    /// The public URL the server is reached at, when known. An `https` URL
    /// makes cookies `Secure`.
    pub public_url: Option<url::Url>,
    /// Trust `X-Forwarded-For` / `X-Forwarded-Proto` from a reverse proxy.
    pub trust_proxy: bool,
    /// The RSSHub instance `rsshub://` feeds are fetched from; `None`
    /// disables them. The environment's value: an admin's saved setting
    /// wins (see [`fetch_settings`]).
    pub rsshub: Option<RsshubSettings>,
    /// The environment's fetch, retention and image-cache settings.
    pub defaults: fetch_settings::ServerDefaults,
    /// Where the image proxy's disk cache lives; `None` never caches.
    pub image_cache_dir: Option<std::path::PathBuf>,
}

/// Shared state for every handler. Cheap to clone.
#[derive(Clone)]
pub struct AppState(Arc<Inner>);

pub struct Inner {
    pub store: Store,
    pub config: ApiConfig,
    /// Outbound HTTP, always through the SSRF guard.
    pub fetcher: Fetcher,
    /// The SSRF guard's policy (told when the account count changes).
    pub guard: Guard,
    pub events: events::Events,
    pub limits: limits::RateLimits,
    /// Woken when a job is queued, so the worker doesn't wait for its poll.
    pub job_wakeup: Arc<Notify>,
    /// Compiled rules per user; the refresh worker shares it
    /// (`AppState::rules.clone()`).
    pub rules: rules::RuleCache,
    /// The fetch settings in effect; the refresher and background jobs
    /// share it (`AppState::live.clone()`).
    pub live: fetch_settings::LiveSettings,
    pub image_cache: Arc<image_cache::ImageCache>,
    /// The RSSHub route catalogue, downloaded on first use.
    pub rsshub_catalogue: discovery::RouteCatalogue,
    /// Web Push, once [`AppState::start_push`] ran; the refresh worker
    /// shares it (`AppState::push.clone()`).
    pub push: push::PushSlot,
}

impl Deref for AppState {
    type Target = Inner;

    fn deref(&self) -> &Inner {
        &self.0
    }
}

impl AppState {
    pub fn new(
        store: Store,
        config: ApiConfig,
        fetcher: Fetcher,
        guard: Guard,
        events: events::Events,
        job_wakeup: Arc<Notify>,
    ) -> Self {
        let live = fetch_settings::LiveSettings::new(fetch_settings::Effective {
            refresh: config.defaults.refresh,
            outbound: config.defaults.outbound.clone(),
            rsshub: config.rsshub.clone(),
            retention: config.defaults.retention,
            image_cache: config.defaults.image_cache,
        });
        let image_cache = image_cache::ImageCache::new(config.image_cache_dir.clone());
        image_cache.set_max_bytes(u64::from(config.defaults.image_cache.max_mb) * 1024 * 1024);
        Self(Arc::new(Inner {
            store,
            config,
            fetcher,
            guard,
            events,
            limits: limits::RateLimits::default(),
            job_wakeup,
            rules: rules::RuleCache::default(),
            live,
            image_cache,
            rsshub_catalogue: discovery::RouteCatalogue::default(),
            push: push::PushSlot::default(),
        }))
    }

    /// Tells the SSRF guard whether the server has more than one account
    /// (with `BLOCK_PRIVATE_NETWORKS` unset, private addresses are refused
    /// once it has).
    pub async fn refresh_network_policy(&self) -> error::ApiResult<()> {
        self.guard
            .set_multi_user(self.store.user_count().await? > 1);
        Ok(())
    }

    /// RSSHub settings for resolving input; an unusable placeholder when no
    /// instance is configured (`rsshub://` input is refused before use).
    pub fn rsshub(&self) -> RsshubSettings {
        self.live.get().rsshub.clone().unwrap_or_default()
    }

    /// Whether `rsshub://` feeds work now (an instance is configured).
    pub fn rsshub_enabled(&self) -> bool {
        self.live.get().rsshub.is_some()
    }
}

/// The `/api/v1` router, with authentication applied.
pub fn router(state: AppState) -> Router {
    let api = Router::new()
        .route("/meta", get(meta::meta))
        .route("/health", get(meta::health))
        .route("/auth/signup", post(account::signup))
        .route("/auth/login", post(account::login))
        .route("/auth/logout", post(account::logout))
        .route("/auth/session", get(account::session))
        .route("/account", patch(account::update_profile))
        .route("/account/password", post(account::change_password))
        .route("/account/sessions", get(account::sessions))
        .route("/account/sessions/{id}", delete(account::revoke_session))
        .route("/account/email", post(account::change_email))
        .route("/account/delete", post(account::delete_account))
        .route("/account/tokens", post(account::create_token))
        .route("/account/export", get(export::export))
        .route(
            "/account/preferences",
            get(preferences::get_preferences).put(preferences::put_preferences),
        )
        .route("/admin/users", get(admin::list_users))
        .route(
            "/admin/settings/fetch",
            get(fetch_settings::get_fetch_settings).put(fetch_settings::put_fetch_settings),
        )
        .route("/admin/image-cache/clear", post(admin::clear_image_cache))
        .route(
            "/admin/users/{id}",
            patch(admin::update_user).delete(admin::delete_user),
        )
        .route(
            "/admin/users/{id}/reset-password",
            post(admin::reset_password),
        )
        .route(
            "/admin/invites",
            get(admin::list_invites).post(admin::create_invite),
        )
        .route("/admin/invites/{id}", delete(admin::delete_invite))
        .route(
            "/admin/settings",
            get(settings::get_settings).put(settings::put_settings),
        )
        .route("/library", get(library::library))
        .route("/discover", post(feeds::discover))
        .route("/discover/preview", post(discovery::preview))
        .route("/rsshub/routes", get(discovery::rsshub_routes))
        .route("/scrape/preview", post(discovery::scrape_preview))
        .route("/scrape/subscribe", post(discovery::scrape_subscribe))
        .route(
            "/opml",
            get(feeds::export_opml)
                .post(feeds::import_opml)
                .layer(DefaultBodyLimit::max(feeds::OPML_LIMIT)),
        )
        // JSON carrying a whole OPML file: room for escaping.
        .route(
            "/opml/preview",
            post(feeds::preview_opml).layer(DefaultBodyLimit::max(feeds::OPML_JSON_LIMIT)),
        )
        .route(
            "/opml/import",
            post(feeds::import_opml_selected).layer(DefaultBodyLimit::max(feeds::OPML_JSON_LIMIT)),
        )
        .route("/folders", post(library::create_folder))
        .route("/folders/restore", post(manage::restore_folders))
        .route(
            "/folders/{id}",
            patch(library::update_folder).delete(library::delete_folder),
        )
        .route("/subscriptions", post(library::subscribe))
        .route("/subscriptions/bulk", post(manage::bulk))
        .route(
            "/subscriptions/restore",
            post(manage::restore_subscriptions),
        )
        .route("/subscriptions/stats", get(manage::stats))
        .route("/refresh", post(manage::refresh))
        .route(
            "/subscriptions/{id}",
            patch(library::update_subscription).delete(library::unsubscribe),
        )
        .route(
            "/subscriptions/{id}/refresh",
            post(library::refresh_subscription),
        )
        .route("/lists", get(lists::list_lists).post(lists::create_list))
        .route(
            "/lists/{id}",
            get(lists::get_list)
                .patch(lists::update_list)
                .delete(lists::delete_list),
        )
        .route("/lists/{id}/slug", post(lists::regenerate_slug))
        .route("/lists/{id}/address", put(lists::set_address))
        .route("/lists/{id}/feeds", post(lists::add_feeds))
        .route("/lists/{id}/feeds/order", put(lists::reorder_feeds))
        .route("/lists/{id}/feeds/{feed_id}", delete(lists::remove_feed))
        // Public: GET needs no account (auth::is_public); POST does.
        .route("/public/lists/{slug}", get(public::public_list))
        .route(
            "/public/lists/{slug}/feed.xml",
            get(public::public_list_rss),
        )
        .route(
            "/public/lists/{slug}/feed.json",
            get(public::public_list_json),
        )
        .route("/public/lists/{slug}/opml", get(public::public_list_opml))
        .route(
            "/public/lists/{slug}/subscribe",
            post(public::subscribe_all),
        )
        .route("/entries", get(entries::list_entries))
        .route("/entries/state", post(entries::set_state))
        .route("/entries/mark-read", post(entries::mark_read))
        .route("/entries/{id}", get(entries::get_entry))
        .route("/entries/{id}/fulltext", post(media::full_text))
        .route("/entries/{id}/transcript", get(media::transcript))
        .route(
            "/entries/{id}/playback",
            get(playback::get_playback).put(playback::put_playback),
        )
        .route(
            "/entries/{id}/highlights",
            get(highlights::entry_highlights).post(highlights::create_highlight),
        )
        .route("/highlights", get(highlights::list_highlights))
        .route(
            "/highlights/{id}",
            patch(highlights::update_highlight).delete(highlights::delete_highlight),
        )
        .route("/playback", get(playback::recent_playback))
        .route("/playback/import", post(playback::import_playback))
        .route("/proxy/image", get(media::image))
        .route("/rules", get(rules::list_rules).post(rules::create_rule))
        .route("/rules/test", post(rules::test_rule))
        .route("/rules/preview", post(rules::preview_rule))
        .route("/rules/import", post(rules::import_rules))
        .route("/rules/export", get(rules::export_rules))
        .route(
            "/rules/{id}",
            get(rules::get_rule)
                .put(rules::update_rule)
                .delete(rules::delete_rule),
        )
        .route("/rules/{id}/run", post(rules::run_rule))
        .route(
            "/smart-folders",
            get(smart_folders::list_smart_folders).post(smart_folders::create_smart_folder),
        )
        .route(
            "/smart-folders/counts",
            get(smart_folders::smart_folder_counts),
        )
        .route(
            "/smart-folders/{id}",
            get(smart_folders::get_smart_folder)
                .put(smart_folders::update_smart_folder)
                .delete(smart_folders::delete_smart_folder),
        )
        .route("/push", get(push::push_info))
        .route("/push/subscriptions", post(push::push_subscribe))
        .route(
            "/push/subscriptions/{id}",
            delete(push::delete_push_subscription),
        )
        .route("/push/unsubscribe", post(push::push_unsubscribe))
        .route("/push/test", post(push::push_test))
        .route("/events", get(events::events))
        .fallback(|| async { error::ApiError::not_found() });
    Router::new()
        .nest("/api/v1", api)
        // Short addresses of a public list's feeds, next to its web page.
        .route("/l/{slug}/{file}", get(public::short_link))
        .layer(middleware::from_fn_with_state(
            state.clone(),
            auth::require_auth,
        ))
        .layer(DefaultBodyLimit::max(BODY_LIMIT))
        .with_state(state)
}

/// The OpenAPI document for `/api/v1`.
#[derive(OpenApi)]
#[openapi(
    info(
        title = "Lumen API",
        description = "The Lumen server API. Browsers authenticate with the session cookie; \
                       apps send a device token as `Authorization: Bearer`.",
        license(name = "MIT OR Apache-2.0"),
    ),
    modifiers(&Security),
    security(("session" = []), ("bearer" = [])),
    paths(
        meta::meta, meta::health,
        account::signup, account::login, account::logout, account::session,
        account::update_profile, account::change_password, account::sessions,
        account::revoke_session, account::change_email, account::delete_account,
        account::create_token, export::export,
        preferences::get_preferences, preferences::put_preferences,
        admin::list_users, admin::update_user, admin::delete_user, admin::reset_password,
        admin::list_invites, admin::create_invite, admin::delete_invite,
        admin::clear_image_cache,
        settings::get_settings, settings::put_settings,
        fetch_settings::get_fetch_settings, fetch_settings::put_fetch_settings,
        library::library, feeds::discover, feeds::export_opml, feeds::import_opml,
        feeds::preview_opml, feeds::import_opml_selected,
        discovery::preview, discovery::rsshub_routes, discovery::scrape_preview,
        discovery::scrape_subscribe,
        library::create_folder, library::update_folder,
        library::delete_folder, library::subscribe, library::update_subscription,
        library::unsubscribe, library::refresh_subscription,
        manage::bulk, manage::stats, manage::refresh, manage::restore_subscriptions,
        manage::restore_folders,
        lists::list_lists, lists::create_list, lists::get_list, lists::update_list,
        lists::delete_list, lists::regenerate_slug, lists::set_address, lists::add_feeds,
        lists::remove_feed, lists::reorder_feeds,
        public::public_list, public::public_list_rss, public::public_list_json,
        public::public_list_opml,
        public::subscribe_all,
        entries::list_entries, entries::get_entry, entries::set_state, entries::mark_read,
        media::full_text, media::transcript, media::image,
        playback::get_playback, playback::put_playback, playback::recent_playback,
        playback::import_playback,
        highlights::entry_highlights, highlights::create_highlight, highlights::update_highlight,
        highlights::delete_highlight, highlights::list_highlights,
        rules::list_rules, rules::get_rule, rules::create_rule, rules::update_rule,
        rules::delete_rule, rules::test_rule, rules::preview_rule, rules::run_rule,
        rules::import_rules, rules::export_rules,
        smart_folders::list_smart_folders, smart_folders::get_smart_folder,
        smart_folders::create_smart_folder, smart_folders::update_smart_folder,
        smart_folders::delete_smart_folder, smart_folders::smart_folder_counts,
        push::push_info, push::push_subscribe, push::push_unsubscribe,
        push::delete_push_subscription, push::push_test,
        events::events,
    ),
    tags(
        (name = "meta", description = "Server information"),
        (name = "auth", description = "Sign-up, sign-in and sign-out"),
        (name = "account", description = "The signed-in account, its sessions and devices"),
        (name = "admin", description = "Accounts, invites and server settings (admin only)"),
        (name = "library", description = "Folders, subscriptions, discovery and OPML"),
        (name = "lists", description = "Your lists of feeds and their public links"),
        (name = "public", description = "Public list pages (no sign-in) and subscribing to a list"),
        (name = "entries", description = "Timeline, reader and entry state"),
        (name = "highlights", description = "Highlighted passages and their notes"),
        (name = "rules", description = "Automatic actions on new entries, and rewrites"),
        (name = "smart_folders", description = "Saved queries with their own timeline"),
        (name = "push", description = "Web Push: your browsers that receive notifications"),
        (name = "events", description = "Live updates (Server-Sent Events)"),
    )
)]
pub struct ApiDoc;

struct Security;

impl Modify for Security {
    fn modify(&self, openapi: &mut utoipa::openapi::OpenApi) {
        let components = openapi.components.get_or_insert_with(Default::default);
        components.add_security_scheme(
            "session",
            SecurityScheme::ApiKey(ApiKey::Cookie(ApiKeyValue::new(auth::COOKIE))),
        );
        components.add_security_scheme(
            "bearer",
            SecurityScheme::Http(Http::new(HttpAuthScheme::Bearer)),
        );
    }
}

/// The OpenAPI document as pretty JSON with a trailing newline, exactly as
/// committed in `apps/server/openapi.json`.
pub fn openapi_json() -> String {
    let mut json = ApiDoc::openapi()
        .to_pretty_json()
        .expect("the OpenAPI document serialises");
    json.push('\n');
    json
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn api_version_starts_at_one() {
        assert_eq!(API_VERSION, 1);
    }

    #[test]
    fn every_route_is_documented() {
        let doc = ApiDoc::openapi();
        let paths: Vec<&String> = doc.paths.paths.keys().collect();
        for expected in [
            "/api/v1/meta",
            "/api/v1/auth/signup",
            "/api/v1/entries",
            "/api/v1/events",
            "/api/v1/subscriptions/{id}/refresh",
            "/api/v1/lists/{id}/feeds/order",
            "/api/v1/public/lists/{slug}/feed.xml",
            "/api/v1/public/lists/{slug}/feed.json",
            "/api/v1/lists/{id}/address",
            "/api/v1/rules/preview",
            "/api/v1/rules/import",
            "/api/v1/rules/export",
            "/api/v1/rules/{id}/run",
            "/api/v1/smart-folders/counts",
            "/api/v1/account/preferences",
            "/api/v1/account/export",
            "/api/v1/admin/settings/fetch",
            "/api/v1/subscriptions/bulk",
            "/api/v1/folders/restore",
            "/api/v1/refresh",
            "/api/v1/entries/{id}/playback",
            "/api/v1/playback",
            "/api/v1/playback/import",
            "/api/v1/entries/{id}/highlights",
            "/api/v1/highlights",
            "/api/v1/highlights/{id}",
            "/api/v1/discover/preview",
            "/api/v1/rsshub/routes",
            "/api/v1/scrape/subscribe",
            "/api/v1/opml/preview",
            "/api/v1/opml/import",
            "/api/v1/push",
            "/api/v1/push/subscriptions",
            "/api/v1/push/subscriptions/{id}",
            "/api/v1/push/unsubscribe",
            "/api/v1/push/test",
        ] {
            assert!(paths.iter().any(|p| *p == expected), "{expected} missing");
        }
    }
}
