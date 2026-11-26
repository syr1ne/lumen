//! The Lumen server as a library: the HTTP app (API, web UI, security
//! headers) and the background work, shared by `lumen-server` and the
//! desktop app's local mode.

use std::{path::Path, path::PathBuf, time::Duration};

use anyhow::Context;
use axum::{
    Router,
    http::{HeaderValue, header},
};
use lumen_core::Engine;
use lumen_db::Db;
use tower_http::{
    compression::CompressionLayer,
    services::{ServeDir, ServeFile},
    set_header::SetResponseHeaderLayer,
    timeout::TimeoutLayer,
    trace::TraceLayer,
};

/// Open (creating if needed) the database and caches in `data_dir`.
pub async fn open(data_dir: &Path) -> anyhow::Result<Engine> {
    std::fs::create_dir_all(data_dir)
        .with_context(|| format!("creating {}", data_dir.display()))?;
    let db_path = data_dir.join("lumen.db");
    let db = Db::open(&db_path)
        .await
        .with_context(|| format!("opening {}", db_path.display()))?;
    tracing::info!(path = %db_path.display(), "database ready");
    Engine::with_cache_dir(db, Some(data_dir.join("cache"))).await
}

/// The background work (refresh, jobs, mail, AI tasks, semantic index).
/// Stops when dropped.
pub struct Background(Vec<tokio::task::JoinHandle<()>>);

impl Background {
    pub async fn start(engine: &Engine) -> Self {
        let mut tasks = vec![
            tokio::spawn(engine.clone().run_scheduler()),
            tokio::spawn(engine.clone().run_jobs()),
            tokio::spawn(engine.clone().run_imap()),
        ];
        match engine.db().interrupt_streaming_messages().await {
            Ok(n) if n > 0 => tracing::info!(
                messages = n,
                "marked chat answers cut off by the last shutdown"
            ),
            Err(e) => tracing::warn!(error = %e, "could not check unfinished chat answers"),
            _ => {}
        }
        tasks.push(tokio::spawn(engine.clone().run_ai_tasks()));
        tasks.push(tokio::spawn(engine.clone().run_semantic_index()));
        Self(tasks)
    }
}

impl Drop for Background {
    fn drop(&mut self) {
        for t in &self.0 {
            t.abort();
        }
    }
}

/// Serve `app` on `listener` until `shutdown` resolves.
pub async fn serve(
    listener: tokio::net::TcpListener,
    app: Router,
    shutdown: impl std::future::Future<Output = ()> + Send + 'static,
) -> std::io::Result<()> {
    axum::serve(
        listener,
        app.into_make_service_with_connect_info::<std::net::SocketAddr>(),
    )
    .with_graceful_shutdown(shutdown)
    .await
}

/// Strict CSP: no third-party scripts; media and images may come from feeds.
/// Frames may load any https page: the reader's "View website" mode embeds the
/// original article (sandboxed, cross-origin, so it can't touch Lumen).
/// `wasm-unsafe-eval` is required to instantiate the Leptos WASM bundle.
/// `ipc:` and `http://ipc.localhost` are the desktop app's bridge (they only
/// exist inside its window).
/// `{SCRIPTS}` is replaced with the hashes of index.html's inline scripts (the
/// WASM loader trunk generates), so no `'unsafe-inline'` is ever needed.
const CSP: &str = "default-src 'self'; script-src 'self' 'wasm-unsafe-eval'{SCRIPTS}; \
    style-src 'self' 'unsafe-inline'; img-src * data: blob:; media-src * blob:; \
    frame-src https:; \
    connect-src 'self' ipc: http://ipc.localhost; object-src 'none'; base-uri 'none'; frame-ancestors 'self'; form-action 'self'";

/// Whether a file name carries trunk's content hash (`name-0123456789abcdef.ext`).
fn is_hashed(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or("");
    let stem = name.split('.').next().unwrap_or("");
    let stem = stem.strip_suffix("_bg").unwrap_or(stem);
    stem.rsplit_once('-')
        .is_some_and(|(_, h)| h.len() == 16 && h.chars().all(|c| c.is_ascii_hexdigit()))
}

/// Static files: hashed build files are cached for a year; everything else
/// (index.html, sw.js, translations) is revalidated on each load so an
/// upgrade takes effect at once. API responses set their own headers.
async fn cache_control(
    req: axum::extract::Request,
    next: axum::middleware::Next,
) -> axum::response::Response {
    let path = req.uri().path().to_string();
    let https = req
        .headers()
        .get("x-forwarded-proto")
        .and_then(|v| v.to_str().ok())
        .is_some_and(|p| p.eq_ignore_ascii_case("https"));
    let mut resp = next.run(req).await;
    // Behind a TLS proxy: browsers should only come back over HTTPS.
    if https {
        resp.headers_mut().insert(
            header::STRICT_TRANSPORT_SECURITY,
            HeaderValue::from_static("max-age=31536000"),
        );
    }
    if path.starts_with("/api/") {
        // API answers are for Lumen's own pages only.
        resp.headers_mut().insert(
            header::HeaderName::from_static("cross-origin-resource-policy"),
            HeaderValue::from_static("same-origin"),
        );
        return resp;
    }
    if resp.headers().contains_key(header::CACHE_CONTROL) {
        return resp;
    }
    let value = if is_hashed(&path) && resp.status().is_success() {
        "public, max-age=31536000, immutable"
    } else {
        "no-cache"
    };
    resp.headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static(value));
    resp
}

/// The whole HTTP app: API, web UI from `web_dir`, and security headers.
pub fn app(engine: Engine, web_dir: &std::path::Path) -> Router {
    let index = web_dir.join("index.html");
    let csp = CspCache::new(index.clone());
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
        .layer(axum::middleware::from_fn(cache_control))
        // Routes like the image proxy set a stricter CSP of their own; keep it.
        .layer(axum::middleware::map_response(
            move |mut resp: axum::response::Response| {
                let csp = csp.clone();
                async move {
                    if !resp.headers().contains_key(header::CONTENT_SECURITY_POLICY)
                        && let Ok(v) = HeaderValue::from_str(&csp.get())
                    {
                        resp.headers_mut()
                            .insert(header::CONTENT_SECURITY_POLICY, v);
                    }
                    resp
                }
            },
        ))
        .layer(SetResponseHeaderLayer::overriding(
            header::X_CONTENT_TYPE_OPTIONS,
            HeaderValue::from_static("nosniff"),
        ))
        .layer(SetResponseHeaderLayer::overriding(
            header::REFERRER_POLICY,
            HeaderValue::from_static("same-origin"),
        ))
        // Another site's window can't keep a handle on Lumen's.
        .layer(SetResponseHeaderLayer::if_not_present(
            header::HeaderName::from_static("cross-origin-opener-policy"),
            HeaderValue::from_static("same-origin"),
        ))
        // Powerful browser features Lumen never uses.
        .layer(SetResponseHeaderLayer::if_not_present(
            header::HeaderName::from_static("permissions-policy"),
            HeaderValue::from_static(
                "camera=(), microphone=(), geolocation=(), payment=(), usb=(), serial=(), \
                 hid=(), bluetooth=(), midi=(), display-capture=(), browsing-topics=()",
            ),
        ))
        // Older browsers that ignore CSP frame-ancestors.
        .layer(SetResponseHeaderLayer::if_not_present(
            header::X_FRAME_OPTIONS,
            HeaderValue::from_static("SAMEORIGIN"),
        ))
        .layer(CompressionLayer::new())
        // SSE streams are long-lived; the timeout only bounds request handling time.
        .layer(TimeoutLayer::with_status_code(
            axum::http::StatusCode::REQUEST_TIMEOUT,
            Duration::from_secs(120),
        ))
        .layer(TraceLayer::new_for_http())
}

/// CSP derived from `index.html`, recomputed when the file changes on disk
/// (a new UI build changes the inline loader and therefore its hash).
#[derive(Clone)]
struct CspCache {
    index: std::sync::Arc<PathBuf>,
    cached: std::sync::Arc<std::sync::Mutex<(Option<std::time::SystemTime>, String)>>,
}

impl CspCache {
    fn new(index: PathBuf) -> Self {
        Self {
            index: index.into(),
            cached: std::sync::Arc::new(std::sync::Mutex::new((None, csp_for("")))),
        }
    }

    fn get(&self) -> String {
        let mtime = std::fs::metadata(&*self.index)
            .and_then(|m| m.modified())
            .ok();
        let mut c = self.cached.lock().unwrap();
        if c.0 != mtime || mtime.is_none() && c.0.is_some() {
            let html = std::fs::read_to_string(&*self.index).unwrap_or_default();
            *c = (mtime, csp_for(&html));
        }
        c.1.clone()
    }
}

/// The CSP with `'sha256-…'` sources for every inline `<script>` in `html`.
fn csp_for(html: &str) -> String {
    use base64::Engine as _;
    use sha2::{Digest, Sha256};
    let mut hashes = String::new();
    let mut rest = html;
    while let Some(start) = rest.find("<script") {
        let after = &rest[start..];
        let Some(tag_end) = after.find('>') else {
            break;
        };
        let tag = &after[..tag_end];
        let body_start = tag_end + 1;
        let Some(close) = after[body_start..].find("</script>") else {
            break;
        };
        let body = &after[body_start..body_start + close];
        if !tag.contains("src=") && !body.trim().is_empty() {
            let digest = Sha256::digest(body.as_bytes());
            hashes.push_str(&format!(
                " 'sha256-{}'",
                base64::engine::general_purpose::STANDARD.encode(digest)
            ));
        }
        rest = &after[body_start + close..];
    }
    CSP.replace("{SCRIPTS}", &hashes)
}

#[cfg(test)]
mod tests {
    #[test]
    fn hashed_file_names() {
        assert!(super::is_hashed("/lumen-web-7eaa8740a3bd6ea2_bg.wasm"));
        assert!(super::is_hashed("/app-1d2e40c63e8dbcf3.css"));
        assert!(!super::is_hashed("/sw.js"));
        assert!(!super::is_hashed("/locales/zh-CN.json"));
        assert!(!super::is_hashed("/"));
    }

    #[test]
    fn csp_hashes_inline_scripts_only() {
        let html = r#"<script src="/a.js"></script><script type="module">init()</script>"#;
        let csp = super::csp_for(html);
        // sha256("init()") in base64
        assert!(csp.contains("'sha256-"), "{csp}");
        assert_eq!(csp.matches("'sha256-").count(), 1);
        assert!(!csp.contains("{SCRIPTS}"));
        assert!(super::csp_for("").contains("script-src 'self' 'wasm-unsafe-eval';"));
    }
}
