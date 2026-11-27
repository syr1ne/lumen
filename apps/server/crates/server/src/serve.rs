//! Startup: connect and migrate the database, build the SSRF guard and the
//! fetcher, start the background worker and serve HTTP until shutdown.

use std::{future::Future, net::SocketAddr, sync::Arc};

use axum::{
    Router,
    http::{HeaderName, HeaderValue, header},
    response::Response,
};
use lumen_api::{ApiConfig, AppState, events::Events, public::Cacheable};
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

/// The `Cache-Control` for an API response that didn't set one: `no-store`,
/// except responses marked [`Cacheable`] (the public list pages). Handlers
/// that set their own (the image proxy, public pages) keep it.
fn api_cache_control(resp: &Response) -> Option<HeaderValue> {
    if resp.extensions().get::<Cacheable>().is_some() {
        None
    } else {
        Some(HeaderValue::from_static("no-store"))
    }
}

/// The whole HTTP app: `/api/v1` and, when configured, the web client.
pub fn app(state: AppState, web_dir: Option<&std::path::Path>) -> Router {
    let api = lumen_api::router(state).layer(SetResponseHeaderLayer::if_not_present(
        header::CACHE_CONTROL,
        api_cache_control,
    ));
    let app = match web_dir {
        Some(dir) => {
            // Unknown paths serve index.html so client-side routes load.
            let web = ServeDir::new(dir).fallback(ServeFile::new(dir.join("index.html")));
            api.fallback_service(web)
                .layer(SetResponseHeaderLayer::if_not_present(
                    header::CONTENT_SECURITY_POLICY,
                    HeaderValue::from_static(WEB_CSP),
                ))
        }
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
}

/// Runs the server until `shutdown` resolves.
pub async fn serve(
    config: Arc<Config>,
    shutdown: impl Future<Output = ()> + Send + 'static,
) -> Result<(), BoxError> {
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
            rsshub: config.rsshub(),
            defaults: config.server_defaults(),
            image_cache_dir: Some(config.image_cache_dir()),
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
        }),
        wakeup,
        concurrency: config.fetch_workers,
        id: format!(
            "{}:{}",
            std::env::var("HOSTNAME").unwrap_or_else(|_| "lumen".into()),
            std::process::id()
        ),
    });
    let (stop_tx, stop_rx) = watch::channel(false);
    let upkeep = tokio::spawn(crate::upkeep::run(state.clone(), stop_rx.clone()));
    let background = tokio::spawn(worker.run(stop_rx));

    // At shutdown, end the SSE streams first: open streams would otherwise
    // keep graceful shutdown waiting forever.
    let shutdown = {
        let events = state.events.clone();
        async move {
            shutdown.await;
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
