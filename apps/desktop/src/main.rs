//! The Lumen desktop shell (blueprint §6): a window with the bundled web
//! client, plus what a browser can't do. Rust owns the server connection:
//! the device token lives in the OS keychain and never reaches JavaScript;
//! the page calls `api_request` for every API call; Rust holds the live
//! event stream so the tray tooltip and unread badge stay right while the
//! window is closed. Also: tray, deep links (`lumen://`, `feed:`) with a
//! single instance, start at login (off by default), window state and
//! signed auto-update.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod config;
mod connection;
mod events;
mod keychain;
mod links;

use std::{
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU32, Ordering},
    },
};

use serde::Serialize;
use tauri::{
    AppHandle, Emitter, Manager, RunEvent, WebviewUrl, WebviewWindow, WebviewWindowBuilder,
    WindowEvent,
    menu::{Menu, MenuItem, PredefinedMenuItem},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
};
use tauri_plugin_autostart::ManagerExt as _;
use tauri_plugin_deep_link::DeepLinkExt as _;
use tauri_plugin_opener::OpenerExt as _;
use tokio::sync::{Notify, RwLock};

use crate::{
    config::Config,
    connection::{AuthChange, Connection, ShellRequest, ShellResponse},
    keychain::{OsKeychain, TokenStore},
    links::DeepLink,
};

const MAIN: &str = "main";
const TRAY: &str = "main";

/// The updater's public key, compiled in by release builds. Without it the
/// app has no updater (it can't verify updates).
const UPDATER_PUBKEY: Option<&str> = option_env!("LUMEN_UPDATER_PUBKEY");

fn updater_pubkey() -> Option<&'static str> {
    UPDATER_PUBKEY.filter(|k| !k.trim().is_empty())
}

/// Tray texts, sent by the page in its language.
#[derive(Debug, Clone, serde::Deserialize)]
struct TrayLabels {
    open: String,
    quit: String,
    /// With `{count}`, e.g. "{count} unread".
    unread: String,
}

impl Default for TrayLabels {
    fn default() -> Self {
        Self {
            open: "Open Lumen".into(),
            quit: "Quit Lumen".into(),
            unread: "{count} unread".into(),
        }
    }
}

struct Shell {
    config_dir: PathBuf,
    config: Mutex<Config>,
    http: reqwest::Client,
    store: Arc<dyn TokenStore>,
    conn: RwLock<Option<Arc<Connection>>>,
    events_stop: Mutex<Option<Arc<Notify>>>,
    unread: AtomicU32,
    labels: Mutex<TrayLabels>,
    /// Deep links that arrived before the page could take them.
    pending_links: Mutex<Vec<DeepLink>>,
    page_ready: AtomicBool,
    update: Mutex<Option<tauri_plugin_updater::Update>>,
}

fn shell(app: &AppHandle) -> &Shell {
    app.state::<Shell>().inner()
}

fn main_window(app: &AppHandle) -> Option<WebviewWindow> {
    app.get_webview_window(MAIN)
}

fn show_main(app: &AppHandle) {
    if let Some(w) = main_window(app) {
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
    }
}

fn save_config(app: &AppHandle) {
    let s = shell(app);
    let c = s.config.lock().unwrap().clone();
    if let Err(e) = c.save(&s.config_dir) {
        tracing::warn!(error = %e, "couldn't save the settings");
    }
}

// ── Unread badge and tray ────────────────────────────────────────────────────

fn set_unread(app: &AppHandle, count: u32) {
    tracing::debug!(count, "unread");
    shell(app).unread.store(count, Ordering::Relaxed);
    let labels = shell(app).labels.lock().unwrap().clone();
    if let Some(tray) = app.tray_by_id(TRAY) {
        let tip = if count == 0 {
            "Lumen".to_owned()
        } else {
            format!(
                "Lumen · {}",
                labels.unread.replace("{count}", &count.to_string())
            )
        };
        let _ = tray.set_tooltip(Some(tip));
        // Text next to the menu-bar icon (macOS only; ignored elsewhere).
        #[cfg(target_os = "macos")]
        let _ = tray.set_title((count > 0).then(|| count.to_string()));
    }
    if let Some(w) = main_window(app) {
        let _ = w.set_badge_count((count > 0).then_some(i64::from(count)));
    }
}

fn tray_menu(app: &AppHandle) -> tauri::Result<Menu<tauri::Wry>> {
    let labels = shell(app).labels.lock().unwrap().clone();
    Menu::with_items(
        app,
        &[
            &MenuItem::with_id(app, "open", &labels.open, true, None::<&str>)?,
            &PredefinedMenuItem::separator(app)?,
            &MenuItem::with_id(app, "quit", &labels.quit, true, None::<&str>)?,
        ],
    )
}

fn build_tray(app: &AppHandle) -> tauri::Result<()> {
    let mut tray = TrayIconBuilder::with_id(TRAY)
        .tooltip("Lumen")
        .menu(&tray_menu(app)?)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id().as_ref() {
            "open" => show_main(app),
            "quit" => app.exit(0),
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                show_main(tray.app_handle());
            }
        });
    if let Some(icon) = app.default_window_icon() {
        tray = tray.icon(icon.clone());
    }
    tray.build(app)?;
    Ok(())
}

// ── Live events ──────────────────────────────────────────────────────────────

struct TauriSink(AppHandle);

impl events::Sink for TauriSink {
    fn event(&self, json: &str) {
        if let Ok(value) = serde_json::from_str::<serde_json::Value>(json) {
            let _ = self.0.emit_to(MAIN, "lumen://event", value);
        }
    }

    fn unread(&self, total: u32) {
        set_unread(&self.0, total);
    }

    fn signed_out(&self) {
        signed_out(&self.0);
    }
}

/// The token stopped working or the person signed out: clear the badge and
/// send the page to sign-in.
fn signed_out(app: &AppHandle) {
    set_unread(app, 0);
    let _ = app.emit_to(MAIN, "lumen://signed-out", ());
}

fn stop_events(app: &AppHandle) {
    if let Some(stop) = shell(app).events_stop.lock().unwrap().take() {
        stop.notify_one();
    }
}

fn start_events(app: &AppHandle, conn: Arc<Connection>) {
    stop_events(app);
    let stop = Arc::new(Notify::new());
    *shell(app).events_stop.lock().unwrap() = Some(stop.clone());
    let sink = Arc::new(TauriSink(app.clone()));
    tauri::async_runtime::spawn(events::run(conn, sink, stop));
}

// ── Deep links ───────────────────────────────────────────────────────────────

fn deliver_link(app: &AppHandle, link: DeepLink) {
    show_main(app);
    let s = shell(app);
    if s.page_ready.load(Ordering::Relaxed) {
        let _ = app.emit_to(MAIN, "lumen://deeplink", &link);
    } else {
        s.pending_links.lock().unwrap().push(link);
    }
}

fn install_deep_links(app: &AppHandle) {
    let dl = app.deep_link();
    // Bundles register the schemes at install time; this covers Linux and
    // Windows builds run without an installer.
    #[cfg(any(target_os = "linux", target_os = "windows"))]
    if let Err(e) = dl.register_all() {
        tracing::debug!(error = %e, "couldn't register the link schemes");
    }
    let handle = app.clone();
    dl.on_open_url(move |event| {
        for u in event.urls() {
            if let Some(link) = links::parse(&u) {
                deliver_link(&handle, link);
            }
        }
    });
    if let Ok(Some(urls)) = dl.get_current() {
        for u in urls {
            if let Some(link) = links::parse(&u) {
                deliver_link(app, link);
            }
        }
    }
}

// ── Commands the page calls ──────────────────────────────────────────────────

#[derive(Serialize)]
struct DesktopState {
    version: &'static str,
    os: &'static str,
    server_url: Option<String>,
    signed_in: bool,
    close_to_tray: bool,
    start_at_login: bool,
    can_update: bool,
}

#[tauri::command]
async fn desktop_state(app: AppHandle) -> DesktopState {
    tracing::debug!("desktop_state");
    let s = shell(&app);
    let conn = s.conn.read().await.clone();
    let signed_in = match &conn {
        Some(c) => c.signed_in().await,
        None => false,
    };
    let config = s.config.lock().unwrap().clone();
    DesktopState {
        version: env!("CARGO_PKG_VERSION"),
        os: std::env::consts::OS,
        server_url: config.server_url,
        signed_in,
        close_to_tray: config.close_to_tray,
        start_at_login: app.autolaunch().is_enabled().unwrap_or(false),
        can_update: updater_pubkey().is_some(),
    }
}

/// Points the app at a Lumen server (first run, or "change server").
#[tauri::command]
async fn connect_server(app: AppHandle, url: String) -> Result<serde_json::Value, String> {
    let base = config::normalize_server_url(&url)?;
    let s = shell(&app);
    let meta = connection::check_server(&s.http, &base).await?;
    stop_events(&app);
    set_unread(&app, 0);
    let conn = Arc::new(Connection::new(
        base.clone(),
        s.http.clone(),
        s.store.clone(),
    ));
    let signed_in = conn.signed_in().await;
    *s.conn.write().await = Some(conn.clone());
    s.config.lock().unwrap().server_url = Some(base.to_string());
    save_config(&app);
    if signed_in {
        start_events(&app, conn);
    }
    Ok(meta)
}

/// Signs out (best effort) and forgets the server.
#[tauri::command]
async fn disconnect_server(app: AppHandle) -> Result<(), String> {
    let s = shell(&app);
    stop_events(&app);
    if let Some(conn) = s.conn.write().await.take() {
        if conn.signed_in().await {
            let logout = ShellRequest {
                method: "POST".into(),
                path: "/api/v1/auth/logout".into(),
                headers: Default::default(),
                body: None,
            };
            let _ = conn.request(logout, "").await;
        }
        conn.forget_token().await;
    }
    s.config.lock().unwrap().server_url = None;
    save_config(&app);
    set_unread(&app, 0);
    Ok(())
}

/// Every API call from the page.
#[tauri::command]
async fn api_request(app: AppHandle, request: ShellRequest) -> Result<ShellResponse, String> {
    let conn = shell(&app)
        .conn
        .read()
        .await
        .clone()
        .ok_or("connect to a Lumen server first")?;
    let (method, path) = (request.method.clone(), request.path.clone());
    let (resp, change) = conn.request(request, &connection::device_name()).await?;
    tracing::debug!(%method, %path, status = resp.status, ?change, "api_request");
    match change {
        AuthChange::SignedIn => start_events(&app, conn),
        AuthChange::SignedOut => {
            stop_events(&app);
            signed_out(&app);
        }
        AuthChange::None => {}
    }
    Ok(resp)
}

#[tauri::command]
fn set_close_to_tray(app: AppHandle, value: bool) {
    shell(&app).config.lock().unwrap().close_to_tray = value;
    save_config(&app);
}

#[tauri::command]
fn set_start_at_login(app: AppHandle, value: bool) -> Result<(), String> {
    let launcher = app.autolaunch();
    if value {
        launcher.enable()
    } else {
        launcher.disable()
    }
    .map_err(|e| e.to_string())
}

#[tauri::command]
fn set_tray_labels(app: AppHandle, labels: TrayLabels) {
    *shell(&app).labels.lock().unwrap() = labels;
    if let (Some(tray), Ok(menu)) = (app.tray_by_id(TRAY), tray_menu(&app)) {
        let _ = tray.set_menu(Some(menu));
    }
    let count = shell(&app).unread.load(Ordering::Relaxed);
    set_unread(&app, count);
}

/// The page is listening: hand over deep links that arrived before it was.
#[tauri::command]
fn take_deep_links(app: AppHandle) -> Vec<DeepLink> {
    let s = shell(&app);
    s.page_ready.store(true, Ordering::Relaxed);
    std::mem::take(&mut *s.pending_links.lock().unwrap())
}

/// `GET /api/v1/opml`'s options, as the page sends them.
#[derive(Debug, Default, serde::Deserialize)]
#[serde(default)]
struct OpmlQuery {
    folder: Option<String>,
    layout: Option<String>,
    rsshub: Option<String>,
}

impl OpmlQuery {
    /// The query string: only known values, so the page can't add anything
    /// else to the request.
    fn to_query(&self) -> Result<String, String> {
        let mut parts = vec![];
        if let Some(f) = &self.folder {
            let id: i64 = f.parse().map_err(|_| "not a folder id".to_string())?;
            parts.push(format!("folder={id}"));
        }
        match self.layout.as_deref() {
            None => {}
            Some(l @ ("folders" | "views" | "flat")) => parts.push(format!("layout={l}")),
            Some(_) => return Err("unknown OPML layout".into()),
        }
        match self.rsshub.as_deref() {
            None => {}
            Some(r @ ("url" | "route")) => parts.push(format!("rsshub={r}")),
            Some(_) => return Err("unknown RSSHub option".into()),
        }
        Ok(if parts.is_empty() {
            String::new()
        } else {
            format!("?{}", parts.join("&"))
        })
    }
}

/// Saves the OPML export to the Downloads folder and returns its path.
#[tauri::command]
async fn export_opml(app: AppHandle, query: Option<OpmlQuery>) -> Result<String, String> {
    let query = query.unwrap_or_default().to_query()?;
    let conn = shell(&app)
        .conn
        .read()
        .await
        .clone()
        .ok_or("connect to a Lumen server first")?;
    let resp = conn.get(&format!("/api/v1/opml{query}")).await?;
    if !resp.status().is_success() {
        return Err(format!("the server answered {}", resp.status()));
    }
    let body = resp.bytes().await.map_err(|e| e.to_string())?;
    let dir = app
        .path()
        .download_dir()
        .map_err(|_| "no Downloads folder".to_string())?;
    let path = write_new_file(&dir, "lumen", "opml", &body).map_err(|e| e.to_string())?;
    Ok(path.display().to_string())
}

/// Writes `stem.ext`, or `stem-1.ext`, `stem-2.ext`… if taken. Never opens an
/// existing file, so a planted symlink can't redirect the write.
fn write_new_file(dir: &Path, stem: &str, ext: &str, body: &[u8]) -> std::io::Result<PathBuf> {
    use std::io::Write as _;
    for n in 0..1000 {
        let path = if n == 0 {
            dir.join(format!("{stem}.{ext}"))
        } else {
            dir.join(format!("{stem}-{n}.{ext}"))
        };
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
        {
            Ok(mut f) => {
                f.write_all(body)?;
                return Ok(path);
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e),
        }
    }
    Err(std::io::Error::new(
        std::io::ErrorKind::AlreadyExists,
        format!("too many {stem}.{ext} files already"),
    ))
}

#[derive(Serialize)]
struct UpdateInfo {
    version: String,
    notes: Option<String>,
}

#[tauri::command]
async fn check_update(app: AppHandle) -> Result<Option<UpdateInfo>, String> {
    use tauri_plugin_updater::UpdaterExt as _;
    if updater_pubkey().is_none() {
        return Err("this build can't update itself".into());
    }
    let update = app
        .updater()
        .map_err(|e| e.to_string())?
        .check()
        .await
        .map_err(|e| format!("couldn't check for updates: {e}"))?;
    let info = update.as_ref().map(|u| UpdateInfo {
        version: u.version.clone(),
        notes: u.body.clone(),
    });
    *shell(&app).update.lock().unwrap() = update;
    Ok(info)
}

#[tauri::command]
async fn install_update(app: AppHandle) -> Result<(), String> {
    let update = shell(&app)
        .update
        .lock()
        .unwrap()
        .take()
        .ok_or("check for updates first")?;
    update
        .download_and_install(|_, _| {}, || {})
        .await
        .map_err(|e| format!("the update failed: {e}"))?;
    app.restart();
}

// ── Window ───────────────────────────────────────────────────────────────────

/// The window only ever shows the bundled UI; anything else opens in the
/// system browser.
fn is_app_url(u: &url::Url) -> bool {
    match u.scheme() {
        "tauri" => u.host_str() == Some("localhost"),
        "http" | "https" => {
            u.host_str() == Some("tauri.localhost")
                || (cfg!(debug_assertions)
                    && u.host_str() == Some("localhost")
                    && u.port() == Some(5173))
        }
        "about" => u.as_str() == "about:blank",
        _ => false,
    }
}

/// Hosts the page may frame: the CSP's `frame-src` (a test keeps the two in
/// step) and the server's embed allow-list.
const EMBED_HOSTS: &[&str] = &[
    "www.youtube-nocookie.com",
    "www.youtube.com",
    "youtube.com",
    "player.vimeo.com",
    "player.bilibili.com",
    "w.soundcloud.com",
    "open.spotify.com",
    "embed.podcasts.apple.com",
    "www.dailymotion.com",
    "player.twitch.tv",
    "codepen.io",
    "gist.github.com",
];

/// An embed the page frames. On macOS and Linux the navigation handler also
/// sees iframe loads, so these must pass without opening the browser.
fn is_embed_url(u: &url::Url) -> bool {
    u.scheme() == "https"
        && u.port().is_none()
        && u.host_str().is_some_and(|h| EMBED_HOSTS.contains(&h))
}

fn open_external(app: &AppHandle, u: &url::Url) {
    if matches!(u.scheme(), "http" | "https" | "mailto")
        && let Err(e) = app.opener().open_url(u.as_str(), None::<&str>)
    {
        tracing::warn!(error = %e, "couldn't open the link");
    }
}

fn build_window(app: &AppHandle) -> tauri::Result<WebviewWindow> {
    let nav = app.clone();
    let popup = app.clone();
    WebviewWindowBuilder::new(app, MAIN, WebviewUrl::App("index.html".into()))
        .title("Lumen")
        .inner_size(1280.0, 820.0)
        .min_inner_size(720.0, 480.0)
        .on_navigation(move |u| {
            if is_app_url(u) || is_embed_url(u) {
                return true;
            }
            open_external(&nav, u);
            false
        })
        .on_new_window(move |u, _| {
            open_external(&popup, &u);
            tauri::webview::NewWindowResponse::Deny
        })
        .build()
}

fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()),
        )
        .init();

    let mut builder = tauri::Builder::default()
        // First, so a second launch hands over to this one before anything
        // else starts (its deep links arrive through the deep-link plugin).
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            show_main(app);
        }))
        .plugin(tauri_plugin_deep_link::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_window_state::Builder::default().build())
        // Off until the person turns it on in Settings.
        .plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            None,
        ));
    if let Some(key) = updater_pubkey() {
        builder = builder.plugin(tauri_plugin_updater::Builder::new().pubkey(key).build());
    }

    let app = builder
        .setup(|app| {
            let handle = app.handle().clone();
            let config_dir = app.path().app_config_dir()?;
            let config = Config::load(&config_dir);
            let http = connection::http_client();
            let store: Arc<dyn TokenStore> = Arc::new(OsKeychain);
            let conn = config
                .server_url
                .as_deref()
                .and_then(|u| config::normalize_server_url(u).ok())
                .map(|base| Arc::new(Connection::new(base, http.clone(), store.clone())));
            app.manage(Shell {
                config_dir,
                config: Mutex::new(config),
                http,
                store,
                conn: RwLock::new(conn.clone()),
                events_stop: Mutex::new(None),
                unread: AtomicU32::new(0),
                labels: Mutex::new(TrayLabels::default()),
                pending_links: Mutex::new(Vec::new()),
                page_ready: AtomicBool::new(false),
                update: Mutex::new(None),
            });
            build_window(&handle)?;
            build_tray(&handle)?;
            install_deep_links(&handle);
            if let Some(conn) = conn {
                let h = handle.clone();
                tauri::async_runtime::spawn(async move {
                    if conn.signed_in().await {
                        start_events(&h, conn);
                    }
                });
            }
            Ok(())
        })
        .on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event
                && window.label() == MAIN
                && shell(window.app_handle())
                    .config
                    .lock()
                    .unwrap()
                    .close_to_tray
            {
                api.prevent_close();
                let _ = window.hide();
            }
        })
        .invoke_handler(tauri::generate_handler![
            desktop_state,
            connect_server,
            disconnect_server,
            api_request,
            set_close_to_tray,
            set_start_at_login,
            set_tray_labels,
            take_deep_links,
            export_opml,
            check_update,
            install_update,
        ])
        .build(tauri::generate_context!())
        .expect("the Lumen desktop app starts");

    app.run(|app, event| {
        // macOS: clicking the Dock icon brings the hidden window back.
        #[cfg(target_os = "macos")]
        if let RunEvent::Reopen { .. } = event {
            show_main(app);
        }
        #[cfg(not(target_os = "macos"))]
        let _ = (app, event);
    });
}

#[cfg(test)]
mod tests {
    use serde_json::Value;

    use super::*;

    fn config() -> Value {
        serde_json::from_str(include_str!("../tauri.conf.json")).unwrap()
    }

    #[test]
    fn opml_export_options_are_checked() {
        let q = |folder: Option<&str>, layout: Option<&str>, rsshub: Option<&str>| OpmlQuery {
            folder: folder.map(Into::into),
            layout: layout.map(Into::into),
            rsshub: rsshub.map(Into::into),
        };
        assert_eq!(OpmlQuery::default().to_query().unwrap(), "");
        assert_eq!(
            q(Some("12"), Some("flat"), Some("route"))
                .to_query()
                .unwrap(),
            "?folder=12&layout=flat&rsshub=route"
        );
        assert!(q(Some("1&x=y"), None, None).to_query().is_err());
        assert!(q(None, Some("flat&x"), None).to_query().is_err());
        assert!(q(None, None, Some("key")).to_query().is_err());
    }

    /// The UI is bundled: the shell never loads a remote page.
    #[test]
    fn ui_is_bundled_not_remote() {
        let c = config();
        assert_eq!(c["build"]["frontendDist"], "../web/dist");
        assert_eq!(c["app"]["windows"], serde_json::json!([]));
        assert_eq!(c["app"]["withGlobalTauri"], false);
    }

    #[test]
    fn csp_is_strict() {
        let c = config();
        let csp = c["app"]["security"]["csp"].as_str().unwrap();
        assert!(csp.contains("default-src 'self'"));
        assert!(csp.contains("script-src 'self'"));
        assert!(!csp.contains("unsafe-eval"));
        // The page reaches the network only through the IPC bridge.
        let connect: Vec<&str> = csp
            .split(';')
            .find(|d| d.trim().starts_with("connect-src"))
            .unwrap()
            .split_whitespace()
            .skip(1)
            .collect();
        assert!(
            connect
                .iter()
                .all(|s| *s == "ipc:" || *s == "http://ipc.localhost"),
            "{connect:?}"
        );
    }

    #[test]
    fn only_the_bundled_ui_loads_in_the_window() {
        let ok = |s: &str| is_app_url(&url::Url::parse(s).unwrap());
        assert!(ok("tauri://localhost/index.html"));
        assert!(ok("http://tauri.localhost/feed/3"));
        assert!(!ok("https://example.com/"));
        assert!(!ok("tauri://evil/"));
        assert!(!ok("file:///etc/passwd"));
        assert!(!ok("javascript:alert(1)"));
    }

    #[test]
    fn embed_hosts_match_the_csp() {
        let c = config();
        let csp = c["app"]["security"]["csp"].as_str().unwrap();
        let mut framed: Vec<&str> = csp
            .split(';')
            .find(|d| d.trim().starts_with("frame-src"))
            .unwrap()
            .split_whitespace()
            .skip(1)
            .map(|s| s.strip_prefix("https://").expect("https only"))
            .collect();
        let mut hosts = EMBED_HOSTS.to_vec();
        framed.sort_unstable();
        hosts.sort_unstable();
        assert_eq!(framed, hosts);
    }

    #[test]
    fn embeds_load_in_frames() {
        let ok = |s: &str| is_embed_url(&url::Url::parse(s).unwrap());
        assert!(ok("https://www.youtube-nocookie.com/embed/abc"));
        assert!(ok("https://player.vimeo.com/video/1"));
        assert!(!ok("http://www.youtube.com/embed/abc"));
        assert!(!ok("https://www.youtube.com:8443/embed/abc"));
        assert!(!ok("https://youtube.com.evil.example/embed/abc"));
        assert!(!ok("https://evil.example/"));
    }

    #[test]
    fn exports_never_follow_existing_files() {
        let dir = tempfile::tempdir().unwrap();
        let first = write_new_file(dir.path(), "lumen", "opml", b"a").unwrap();
        assert_eq!(first, dir.path().join("lumen.opml"));
        let second = write_new_file(dir.path(), "lumen", "opml", b"b").unwrap();
        assert_eq!(second, dir.path().join("lumen-1.opml"));
        assert_eq!(std::fs::read(&first).unwrap(), b"a");
        assert_eq!(std::fs::read(&second).unwrap(), b"b");
    }

    #[cfg(unix)]
    #[test]
    fn exports_skip_planted_symlinks() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("victim");
        std::fs::write(&target, b"keep").unwrap();
        std::os::unix::fs::symlink(&target, dir.path().join("lumen.opml")).unwrap();
        // A dangling link counts as taken too.
        std::os::unix::fs::symlink(dir.path().join("nowhere"), dir.path().join("lumen-1.opml"))
            .unwrap();
        let path = write_new_file(dir.path(), "lumen", "opml", b"new").unwrap();
        assert_eq!(path, dir.path().join("lumen-2.opml"));
        assert_eq!(std::fs::read(&target).unwrap(), b"keep");
        assert!(!dir.path().join("nowhere").exists());
    }

    #[test]
    fn capabilities_are_minimal() {
        let cap: Value =
            serde_json::from_str(include_str!("../capabilities/default.json")).unwrap();
        let perms: Vec<&str> = cap["permissions"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| p.as_str().unwrap())
            .collect();
        // The page invokes the shell's commands and listens to its events;
        // nothing else (no `core:default`, which brings tray, menu, emit…).
        assert_eq!(
            perms,
            [
                "core:event:allow-listen",
                "core:event:allow-unlisten",
                "allow-desktop-state",
                "allow-connect-server",
                "allow-disconnect-server",
                "allow-api-request",
                "allow-set-close-to-tray",
                "allow-set-start-at-login",
                "allow-set-tray-labels",
                "allow-take-deep-links",
                "allow-export-opml",
                "allow-check-update",
                "allow-install-update",
            ]
        );
    }
}
