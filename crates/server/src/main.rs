//! `lumen-server`: the Lumen API plus the web UI as one binary.
//!
//! Configuration is via environment variables (see README):
//! `APP_BIND` (default 127.0.0.1), `APP_PORT` (default 8420), `DATA_DIR`
//! (default ./data), `WEB_DIR` (default ./crates/web/dist), `RSSHUB_URL`, `RUST_LOG`.

use std::{
    net::{IpAddr, SocketAddr},
    path::PathBuf,
    time::Duration,
};

use anyhow::Context;
use lumen_db::settings::FetchSettings;
use tracing_subscriber::EnvFilter;

#[cfg(target_env = "musl")]
#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;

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
                .unwrap_or_else(|| PathBuf::from("crates/web/dist")),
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

    let engine = lumen_server::open(&cfg.data_dir).await?;

    // RSSHUB_URL seeds the setting on first run; afterwards the UI owns it.
    if let Some(url) = &cfg.rsshub_url {
        let db = engine.db();
        let mut s: FetchSettings = db.settings().await?;
        if s.rsshub_url == FetchSettings::default().rsshub_url {
            s.rsshub_url = url.clone();
            db.save_settings(&s).await?;
        }
    }

    // `lumen-server reset-password <email>`: recovery when nobody can sign in.
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) == Some("reset-password") {
        let email = args
            .get(1)
            .context("usage: lumen-server reset-password <email>")?;
        let password = engine.reset_password(email).await?;
        println!("New password for {}: {password}", email.trim());
        println!("All of that account's sessions and tokens were ended.");
        return Ok(());
    }

    let background = lumen_server::Background::start(&engine).await;

    let app = lumen_server::app(engine, &cfg.web_dir);
    let addr = SocketAddr::new(cfg.bind, cfg.port);
    let listener = tokio::net::TcpListener::bind(addr)
        .await
        .with_context(|| format!("binding {addr}"))?;
    if !cfg.bind.is_loopback() {
        tracing::warn!(
            %addr,
            "Lumen is listening on a non-loopback address. Everything needs a sign-in, \
             but put it behind a reverse proxy with TLS so passwords and sessions aren't \
             sent in the clear. (Inside Docker this is expected: the host port mapping \
             decides who can reach it; the bundled compose file publishes on 127.0.0.1 only.)"
        );
    }
    tracing::info!("Lumen listening on http://{addr}");
    lumen_server::serve(listener, app, shutdown_signal()).await?;
    drop(background);
    Ok(())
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
