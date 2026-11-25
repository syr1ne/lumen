//! Local mode: the Lumen server running inside the app (ADR 0010).

use std::path::PathBuf;

use tauri::{AppHandle, Manager};
use tokio::sync::oneshot;

/// Ports tried for the built-in server before any free one.
const PORTS: std::ops::RangeInclusive<u16> = 47420..=47439;

pub struct LocalServer {
    pub port: u16,
    shutdown: Option<oneshot::Sender<()>>,
    _background: lumen_server::Background,
}

impl LocalServer {
    pub async fn start(app: &AppHandle, preferred: Option<u16>) -> anyhow::Result<Self> {
        let data = app.path().app_data_dir()?.join("data");
        let web = web_dir(app);
        let engine = lumen_server::open(&data).await?;
        let background = lumen_server::Background::start(&engine).await;
        let listener = bind(preferred).await?;
        let port = listener.local_addr()?.port();
        let router = lumen_server::app(engine, &web);
        let (tx, rx) = oneshot::channel::<()>();
        tokio::spawn(async move {
            let stop = async {
                let _ = rx.await;
            };
            if let Err(e) = lumen_server::serve(listener, router, stop).await {
                tracing::error!(error = %e, "the built-in server stopped");
            }
        });
        tracing::info!(port, data = %data.display(), "built-in Lumen server running");
        Ok(Self {
            port,
            shutdown: Some(tx),
            _background: background,
        })
    }

    pub fn stop(mut self) {
        if let Some(tx) = self.shutdown.take() {
            let _ = tx.send(());
        }
    }
}

/// The web UI: bundled as a resource, or the workspace build in development.
fn web_dir(app: &AppHandle) -> PathBuf {
    let bundled = app.path().resource_dir().ok().map(|d| d.join("web"));
    if let Some(d) = bundled.filter(|d| d.join("index.html").exists()) {
        return d;
    }
    if let Some(d) = std::env::var_os("LUMEN_WEB_DIR") {
        return d.into();
    }
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../web/dist")
}

async fn bind(preferred: Option<u16>) -> std::io::Result<tokio::net::TcpListener> {
    for port in preferred.into_iter().chain(PORTS).chain([0]) {
        match tokio::net::TcpListener::bind(("127.0.0.1", port)).await {
            Ok(l) => return Ok(l),
            Err(e) if port == 0 => return Err(e),
            Err(_) => continue,
        }
    }
    unreachable!("port 0 always ends the loop")
}
