//! Startup: connect and migrate the database, build the SSRF guard and the
//! fetcher, start the background worker and serve HTTP until shutdown.

use std::{future::Future, net::SocketAddr, sync::Arc};

use axum::{
    Router,
    extract::Request,
    handler::HandlerWithoutStateExt,
    http::{HeaderMap, HeaderName, HeaderValue, StatusCode, header},
    middleware::{self, Next},
    response::{IntoResponse, Response},
};
use lumen_api::{ApiConfig, AppState, events::Events};
use lumen_core::{Fetcher, Guard};
use lumen_store::{Store, StoreOptions};
use tokio::sync::{Notify, watch};
use tower_http::{
    services::{ServeDir, ServeFile},
    set_header::SetResponseHeaderLayer,
};

use crate::{
    config::Config,
    refresh::{HostLimits, Refresher},
    worker::Worker,
};

/// The web client's Content Security Policy. The UI is bundled and served
/// from this origin; images come from feeds (any https source), audio and
/// video from any web source (many podcast enclosures are still `http:`);
/// frames only from the video and audio players the feed sanitiser keeps
/// (`lumen_core::sanitize::EMBED_HOSTS`; a test keeps the two in step).
pub const WEB_CSP: &str = "default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; \
     img-src 'self' https: data: blob:; media-src 'self' https: http: blob:; connect-src 'self'; \
     font-src 'self'; object-src 'none'; base-uri 'self'; form-action 'self'; \
     frame-ancestors 'none'; frame-src https://www.youtube.com https://youtube.com https://www.youtube-nocookie.com https://player.vimeo.com https://player.bilibili.com https://w.soundcloud.com https://open.spotify.com https://embed.podcasts.apple.com https://www.dailymotion.com https://player.twitch.tv https://codepen.io https://gist.github.com";

type BoxError = Box<dyn std::error::Error + Send + Sync>;

async fn connect(config: &Config) -> Result<Store, BoxError> {
    let store = Store::connect(
        &config.database_url,
        &StoreOptions {
            max_connections: config.database_max_connections,
            ..Default::default()
        },
    )
    .await
    .map_err(|e| format!("connecting to the database: {e}"))?;
    store
        .migrate()
        .await
        .map_err(|e| format!("migrating the database: {e}"))?;
    Ok(store)
}

/// `lumen-server migrate`.
pub async fn migrate(config: &Config) -> Result<(), BoxError> {
    connect(config).await?;
    tracing::info!("database is up to date");
    Ok(())
}

/// Builds the SSRF guard from the configuration. The RSSHub instances'
/// hosts are allowed by `AppState::load_settings` (which knows the admin's
/// saved instances too).
pub fn guard(config: &Config) -> Guard {
    let guard = Guard::new(config.private_networks, &config.allowed_private_hosts);
    if let Some(hub) = config.rsshub() {
        guard.set_rsshub_instances(hub.instance_urls());
    }
    guard
}

/// The whole HTTP app: `/api/v1` and, when configured, the web client.
pub fn app(state: AppState, web_dir: Option<&std::path::Path>) -> Router {
    // API responses are `no-store` unless the handler set its own
    // `Cache-Control` (the image proxy).
    let api = lumen_api::router(state).layer(SetResponseHeaderLayer::if_not_present(
        header::CACHE_CONTROL,
        HeaderValue::from_static("no-store"),
    ));
    let app = match web_dir {
        Some(dir) => api
            .fallback_service(web(dir))
            .layer(SetResponseHeaderLayer::if_not_present(
                header::CONTENT_SECURITY_POLICY,
                HeaderValue::from_static(WEB_CSP),
            )),
        None => api,
    };
    app.layer(SetResponseHeaderLayer::overriding(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    ))
    .layer(SetResponseHeaderLayer::overriding(
        header::REFERRER_POLICY,
        HeaderValue::from_static("no-referrer"),
    ))
    .layer(SetResponseHeaderLayer::overriding(
        HeaderName::from_static("x-frame-options"),
        HeaderValue::from_static("DENY"),
    ))
    // Merged after the layers: the YouTube page for the desktop app must be
    // framed and pass a referrer on, so it sets its own headers
    // (`lumen_api::embed`).
    .merge(lumen_api::embed::router())
}

/// The web client: the build's files, and index.html for the client's
/// routes.
fn web(dir: &std::path::Path) -> Router {
    let index = ServeFile::new(dir.join("index.html"));
    // A missing file is a 404, never index.html: in place of an older
    // build's lazy chunk (after an upgrade) it would be refused as a script.
    let shell = move |req: Request| async move {
        if is_missing_file(req.uri().path(), req.headers()) {
            return StatusCode::NOT_FOUND.into_response();
        }
        let mut index = index;
        match index.try_call(req).await {
            Ok(page) => page.into_response(),
            Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
        }
    };
    Router::new()
        .fallback_service(ServeDir::new(dir).fallback(shell.into_service()))
        .layer(middleware::from_fn(web_cache_control))
}

/// Whether a request ServeDir found no file for is a missing file (a 404)
/// rather than one of the client's routes (index.html): always under
/// `/assets/`; elsewhere a path with an extension, unless the browser is
/// navigating to it (routes may hold dots: `/search/node.js`, legacy
/// bookmarks, feed titles).
fn is_missing_file(path: &str, headers: &HeaderMap) -> bool {
    if path.starts_with("/assets/") {
        return true;
    }
    let has_extension = path
        .rsplit('/')
        .next()
        .is_some_and(|name| std::path::Path::new(name).extension().is_some());
    has_extension && !is_navigation(headers)
}

/// A page load: `Sec-Fetch-Mode: navigate`, or, from a browser that doesn't
/// send it, an `Accept` that asks for HTML.
fn is_navigation(headers: &HeaderMap) -> bool {
    match headers.get("sec-fetch-mode") {
        Some(mode) => mode == "navigate",
        None => headers
            .get(header::ACCEPT)
            .and_then(|accept| accept.to_str().ok())
            .is_some_and(|accept| accept.contains("text/html")),
    }
}

/// Build files (`/assets/`) have content-hashed names: kept for a year.
/// Everything else (index.html and the client's routes, `sw.js`, the
/// favicon, 404s) is revalidated, so an upgrade's shell is used at once.
async fn web_cache_control(req: Request, next: Next) -> Response {
    let build_file = req.uri().path().starts_with("/assets/");
    let mut res = next.run(req).await;
    let kept =
        build_file && (res.status().is_success() || res.status() == StatusCode::NOT_MODIFIED);
    res.headers_mut().insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static(if kept {
            "public, max-age=31536000, immutable"
        } else {
            "no-cache"
        }),
    );
    res
}

/// The image cache's directory, created now; `None` (no cache, with a
/// warning) when it can't be.
fn image_cache_dir(config: &Config) -> Option<std::path::PathBuf> {
    let dir = config.image_cache_dir();
    if config.image_cache_mb == 0 {
        // Off unless an admin sizes it later: created then.
        return Some(dir);
    }
    match std::fs::create_dir_all(&dir) {
        Ok(()) => Some(dir),
        Err(e) => {
            tracing::warn!(dir = %dir.display(), error = %e,
                "the image cache's directory can't be created; images aren't cached \
                 (set LUMEN_DATA_DIR or IMAGE_CACHE_DIR to a writable directory)");
            None
        }
    }
}

/// Runs the server until `shutdown` resolves.
pub async fn serve(
    config: Arc<Config>,
    shutdown: impl Future<Output = ()> + Send + 'static,
) -> Result<(), BoxError> {
    if config.trust_proxy && config.trusted_proxies.is_empty() {
        // Any client that reaches the port from a private network (the LAN,
        // or Docker's own proxy for a published port) could set its own
        // forwarded headers.
        tracing::warn!(
            "LUMEN_TRUST_PROXY is on without LUMEN_TRUSTED_PROXIES: forwarded headers \
             are believed from any loopback or private address; set \
             LUMEN_TRUSTED_PROXIES to your reverse proxy's address"
        );
    }
    let store = connect(&config).await?;
    let guard = guard(&config);
    guard.set_multi_user(store.user_count().await? > 1);
    let fetcher = Fetcher::new(&config.fetch_settings(), guard.clone())
        .map_err(|e| format!("building the HTTP client: {e}"))?;
    let events = Events::default();
    let wakeup = Arc::new(Notify::new());

    let state = AppState::new(
        store.clone(),
        ApiConfig {
            public_url: config.public_url.clone(),
            trust_proxy: config.trust_proxy,
            trusted_proxies: config.trusted_proxies()?,
            rsshub: config.rsshub(),
            defaults: config.server_defaults(),
            image_cache_dir: image_cache_dir(&config),
        },
        fetcher.clone(),
        guard,
        events.clone(),
        wakeup.clone(),
    );
    // The admin's saved settings win over the environment's.
    state
        .load_settings()
        .await
        .map_err(|e| format!("applying the saved server settings: {e:?}"))?;
    state
        .start_push(&config.push())
        .await
        .map_err(|e| format!("setting up Web Push: {e}"))?;

    let worker = Arc::new(Worker {
        store: store.clone(),
        refresher: Arc::new(Refresher {
            store: store.clone(),
            fetcher,
            settings: state.live.clone(),
            events,
            hosts: HostLimits::new(config.fetch_per_host),
            rules: state.rules.clone(),
            push: state.push.clone(),
            images: Some(state.images.clone()),
        }),
        wakeup,
        concurrency: config.fetch_workers,
        shutdown_grace: crate::worker::SHUTDOWN_GRACE,
        id: format!(
            "{}:{}",
            std::env::var("HOSTNAME").unwrap_or_else(|_| "lumen".into()),
            std::process::id()
        ),
    });
    let (stop_tx, stop_rx) = watch::channel(false);
    let upkeep = tokio::spawn(crate::upkeep::run(state.clone(), stop_rx.clone()));
    let background = tokio::spawn(worker.run(stop_rx));

    // At shutdown, the worker stops claiming jobs while HTTP drains (and
    // finishes or hands back the running ones); the SSE streams end first:
    // open streams would otherwise keep graceful shutdown waiting forever.
    let shutdown = {
        let events = state.events.clone();
        let stop_tx = stop_tx.clone();
        async move {
            shutdown.await;
            let _ = stop_tx.send(true);
            events.close();
        }
    };
    let listener = tokio::net::TcpListener::bind(config.listen)
        .await
        .map_err(|e| format!("listening on {}: {e}", config.listen))?;
    tracing::info!(
        address = %config.listen,
        web = config.web_dir.is_some(),
        rsshub = state.rsshub_enabled(),
        "lumen-server {} is listening",
        env!("CARGO_PKG_VERSION")
    );
    axum::serve(
        listener,
        app(state, config.web_dir.as_deref()).into_make_service_with_connect_info::<SocketAddr>(),
    )
    .with_graceful_shutdown(shutdown)
    .await?;

    let _ = stop_tx.send(true);
    let _ = background.await;
    let _ = upkeep.await;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::WEB_CSP;

    #[test]
    fn csp_frames_match_the_sanitiser() {
        let frames: Vec<&str> = WEB_CSP
            .split(';')
            .find_map(|d| d.trim().strip_prefix("frame-src "))
            .expect("frame-src")
            .split_whitespace()
            .collect();
        let expected: Vec<String> = lumen_core::sanitize::EMBED_HOSTS
            .iter()
            .map(|h| format!("https://{h}"))
            .collect();
        assert_eq!(frames, expected);
    }
}
