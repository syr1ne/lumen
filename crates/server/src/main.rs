//! `lumen-server`: the Lumen API plus the web UI as one binary.
//!
//! Configuration is via environment variables (see README):
//! `APP_BIND` (default 127.0.0.1), `APP_PORT` (default 8420), `DATA_DIR`
//! (default ./data), `WEB_DIR` (default ./web/dist), `RSSHUB_URL`, `RUST_LOG`.

use std::{
    net::{IpAddr, SocketAddr},
    path::PathBuf,
    time::Duration,
};

use anyhow::Context;
use axum::{
    Router,
    http::{HeaderValue, header},
};
use lumen_core::Engine;
use lumen_db::{Db, settings::FetchSettings};
use tower_http::{
    compression::CompressionLayer,
    services::{ServeDir, ServeFile},
    set_header::SetResponseHeaderLayer,
    timeout::TimeoutLayer,
    trace::TraceLayer,
};
use tracing_subscriber::EnvFilter;

#[cfg(target_env = "musl")]
#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;

/// Strict CSP: no third-party scripts; media and images may come from feeds.
/// `wasm-unsafe-eval` is required to instantiate the Leptos WASM bundle.
const CSP: &str = "default-src 'self'; script-src 'self' 'wasm-unsafe-eval'; \
    style-src 'self' 'unsafe-inline'; img-src * data: blob:; media-src * blob:; \
    frame-src https://www.youtube.com https://www.youtube-nocookie.com https://player.vimeo.com \
    https://player.bilibili.com https://w.soundcloud.com https://open.spotify.com; \
    connect-src 'self'; object-src 'none'; base-uri 'none'; frame-ancestors 'self'; form-action 'self'";

struct Config {
    bind: IpAddr,
    port: u16,
    data_dir: PathBuf,
    web_dir: PathBuf,
    rsshub_url: Option<String>,
}

impl Config {
    fn from_env() -> anyhow::Result<Self> {
        let var = |k: &str| std::env::var(k).ok().filter(|v| !v.trim().is_empty());
        Ok(Self {
            bind: var("APP_BIND")
                .as_deref()
                .unwrap_or("127.0.0.1")
                .parse()
                .context("APP_BIND must be an IP address")?,
            port: var("APP_PORT")
                .as_deref()
                .unwrap_or("8420")
                .parse()
                .context("APP_PORT must be a port number")?,
            data_dir: var("DATA_DIR")
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from("data")),
            web_dir: var("WEB_DIR")
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from("web/dist")),
            rsshub_url: var("RSSHUB_URL"),
        })
    }
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        // No colour codes when logs go to a file or `docker logs`.
        .with_ansi(std::io::IsTerminal::is_terminal(&std::io::stdout()))
        .with_env_filter(
            EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "info,sqlx=warn,tower_http=info".into()),
        )
        .init();
    if std::env::args().any(|a| a == "--healthcheck") {
        return healthcheck().await;
    }
    let cfg = Config::from_env()?;

    std::fs::create_dir_all(&cfg.data_dir)
        .with_context(|| format!("creating {}", cfg.data_dir.display()))?;
    let db_path = cfg.data_dir.join("lumen.db");
    let db = Db::open(&db_path)
        .await
        .with_context(|| format!("opening {}", db_path.display()))?;
    tracing::info!(path = %db_path.display(), "database ready");

    // RSSHUB_URL seeds the setting on first run; afterwards the UI owns it.
    if let Some(url) = &cfg.rsshub_url {
        let mut s: FetchSettings = db.settings().await?;
        if s.rsshub_url == FetchSettings::default().rsshub_url {
            s.rsshub_url = url.clone();
            db.save_settings(&s).await?;
        }
    }

    let engine = Engine::with_cache_dir(db, Some(cfg.data_dir.join("cache"))).await?;
    let scheduler = tokio::spawn(engine.clone().run_scheduler());
    let jobs = tokio::spawn(engine.clone().run_jobs());

    let app = app(engine, &cfg.web_dir);
    let addr = SocketAddr::new(cfg.bind, cfg.port);
    let listener = tokio::net::TcpListener::bind(addr)
        .await
        .with_context(|| format!("binding {addr}"))?;
    if !cfg.bind.is_loopback() {
        tracing::warn!(
            %addr,
            "Lumen has no built-in authentication and is listening on a non-loopback address. \
             Only expose it on a trusted network or behind a reverse proxy with auth. \
             (Inside Docker this is expected: the host port mapping decides who can reach it; \
             the bundled compose file publishes on 127.0.0.1 only.)"
        );
    }
    tracing::info!("Lumen listening on http://{addr}");
    axum::serve(listener, app)
        .with_graceful_shutdown(shutdown_signal())
        .await?;
    scheduler.abort();
    jobs.abort();
    Ok(())
}

fn app(engine: Engine, web_dir: &std::path::Path) -> Router {
    let index = web_dir.join("index.html");
    let router = if index.exists() {
        let static_files = ServeDir::new(web_dir)
            .precompressed_br()
            .precompressed_gzip()
            .fallback(ServeFile::new(index));
        lumen_api::router(engine).fallback_service(static_files)
    } else {
        tracing::info!(dir = %web_dir.display(), "no web build found; serving the built-in status page");
        lumen_api::router(engine)
            .fallback(|| async { axum::response::Html(include_str!("placeholder.html")) })
    };
    router
        // `if_not_present`: routes like the image proxy set a stricter CSP of their own.
        .layer(SetResponseHeaderLayer::if_not_present(
            header::CONTENT_SECURITY_POLICY,
            HeaderValue::from_static(CSP),
        ))
        .layer(SetResponseHeaderLayer::overriding(
            header::X_CONTENT_TYPE_OPTIONS,
            HeaderValue::from_static("nosniff"),
        ))
        .layer(SetResponseHeaderLayer::overriding(
            header::REFERRER_POLICY,
            HeaderValue::from_static("no-referrer"),
        ))
        .layer(CompressionLayer::new())
        // SSE streams are long-lived; the timeout only bounds request handling time.
        .layer(TimeoutLayer::with_status_code(
            axum::http::StatusCode::REQUEST_TIMEOUT,
            Duration::from_secs(120),
        ))
        .layer(TraceLayer::new_for_http())
}

/// `lumen-server --healthcheck`: used by the Docker HEALTHCHECK (no curl in distroless).
async fn healthcheck() -> anyhow::Result<()> {
    let port = std::env::var("APP_PORT").unwrap_or_else(|_| "8420".into());
    let mut stream = tokio::net::TcpStream::connect(("127.0.0.1", port.parse::<u16>()?)).await?;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    stream
        .write_all(b"GET /api/health HTTP/1.0\r\nHost: localhost\r\n\r\n")
        .await?;
    let mut buf = vec![0; 64];
    let n = tokio::time::timeout(Duration::from_secs(3), stream.read(&mut buf)).await??;
    anyhow::ensure!(
        buf[..n].starts_with(b"HTTP/1.1 200") || buf[..n].starts_with(b"HTTP/1.0 200"),
        "unhealthy"
    );
    Ok(())
}

async fn shutdown_signal() {
    let ctrl_c = async { tokio::signal::ctrl_c().await.ok() };
    #[cfg(unix)]
    let term = async {
        tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
            .ok()?
            .recv()
            .await
    };
    #[cfg(not(unix))]
    let term = std::future::pending::<Option<()>>();
    tokio::select! { _ = ctrl_c => {}, _ = term => {} }
    tracing::info!("shutting down");
}
