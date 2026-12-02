//! The Lumen desktop shell (blueprint §6): a window with the bundled web
//! client, plus what a browser can't do. Rust owns the server connection:
//! the device token lives in the OS keychain and never reaches JavaScript;
//! the page calls `api_request` for every API call; Rust holds the live
//! event stream so the tray tooltip and unread badge stay right while the
//! window is closed, and shows rules' "notify me" as system notifications.
//! Pictures load through the server's image proxy with the token too, over
//! the shell's `lumen-image:` scheme (`images.rs`).
//! Also: the native menu (its items run the page's commands), tray, deep
//! links (`lumen://`, `feed:`) with a single instance, start at login (off
//! by default; starts hidden in the tray), window state, saving exports to
//! Downloads and signed auto-update (checked daily, installed on request).

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod config;
mod connection;
mod events;
mod files;
mod images;
mod keychain;
mod links;
mod menu;
mod notify;
mod updates;
#[cfg(target_os = "macos")]
mod webkit;

use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering},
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
use tauri_plugin_notification::NotificationExt as _;
use tauri_plugin_opener::OpenerExt as _;
use tokio::sync::{Notify, RwLock, Semaphore};

use crate::{
    config::Config,
    connection::{AuthChange, Connection, ShellRequest, ShellResponse},
    keychain::{OsKeychain, TokenStore},
    links::DeepLink,
    updates::UpdateNotice,
};

const MAIN: &str = "main";
const TRAY: &str = "main";

/// Start at login launches the app with this, and it stays in the tray.
const HIDDEN_ARG: &str = "--hidden";

/// Was the app started by "start at login" (so it stays in the tray)?
fn starts_hidden<S: AsRef<str>>(args: impl IntoIterator<Item = S>) -> bool {
    args.into_iter().skip(1).any(|a| a.as_ref() == HIDDEN_ARG)
}

/// The updater's public key, compiled in by release builds. Without it the
/// app has no updater (it can't verify updates).
const UPDATER_PUBKEY: Option<&str> = option_env!("LUMEN_UPDATER_PUBKEY");

fn updater_pubkey() -> Option<&'static str> {
    UPDATER_PUBKEY.filter(|k| !k.trim().is_empty())
}

/// Tray texts, sent by the page in its language.
#[derive(Debug, Clone, serde::Deserialize)]
#[serde(default)]
struct TrayLabels {
    open: String,
    quit: String,
    /// With `{count}`, e.g. "{count} unread".
    unread: String,
    refresh: String,
}

impl TrayLabels {
    /// The page's texts without control characters and at most 80
    /// characters long; an empty one keeps the English default.
    fn cleaned(self) -> Self {
        let d = Self::default();
        let clean = |v: String, fallback: String| {
            let v: String = v.chars().filter(|c| !c.is_control()).take(80).collect();
            let v = v.trim();
            if v.is_empty() { fallback } else { v.to_owned() }
        };
        Self {
            open: clean(self.open, d.open),
            quit: clean(self.quit, d.quit),
            unread: clean(self.unread, d.unread),
            refresh: clean(self.refresh, d.refresh),
        }
    }
}

impl Default for TrayLabels {
    fn default() -> Self {
        Self {
            open: "Open Lumen".into(),
            quit: "Quit Lumen".into(),
            unread: "{count} unread".into(),
            refresh: "Refresh all feeds".into(),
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
    /// Which event stream is current: a stopped one may still be finishing
    /// a request, and what it reports then is ignored.
    events_gen: AtomicU64,
    unread: AtomicU32,
    labels: Mutex<TrayLabels>,
    menu_labels: Mutex<menu::Labels>,
    /// The tray menu's unread line (its text changes with the count).
    tray_unread: Mutex<Option<MenuItem<tauri::Wry>>>,
    always_on_top: AtomicBool,
    /// Deep links on their way to the page (kept while it loads).
    links: Mutex<links::Inbox>,
    update: Mutex<Option<tauri_plugin_updater::Update>>,
    announced: Mutex<updates::Announced>,
    notify_throttle: Mutex<notify::Throttle>,
    /// Pictures loading through `lumen-image:` (see `images.rs`).
    image_slots: Semaphore,
    /// The key `lumen-image:` addresses must carry: made at launch, handed
    /// to the bundled page only (`desktop_state`).
    image_key: String,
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

/// The Dock or taskbar badge: the count, unless it's zero or turned off.
fn badge_count(count: u32, enabled: bool) -> Option<i64> {
    (enabled && count > 0).then_some(i64::from(count))
}

fn unread_text(labels: &TrayLabels, count: u32) -> String {
    labels.unread.replace("{count}", &count.to_string())
}

fn set_unread(app: &AppHandle, count: u32) {
    tracing::debug!(count, "unread");
    let s = shell(app);
    s.unread.store(count, Ordering::Relaxed);
    let labels = s.labels.lock().unwrap().clone();
    if let Some(tray) = app.tray_by_id(TRAY) {
        let tip = if count == 0 {
            "Lumen".to_owned()
        } else {
            format!("Lumen · {}", unread_text(&labels, count))
        };
        let _ = tray.set_tooltip(Some(tip));
        // Text next to the menu-bar icon (macOS only; ignored elsewhere).
        #[cfg(target_os = "macos")]
        let _ = tray.set_title((count > 0).then(|| count.to_string()));
    }
    if let Some(item) = s.tray_unread.lock().unwrap().as_ref() {
        let _ = item.set_text(unread_text(&labels, count));
    }
    let badge = s.config.lock().unwrap().dock_badge;
    if let Some(w) = main_window(app) {
        let _ = w.set_badge_count(badge_count(count, badge));
    }
}

fn tray_menu(app: &AppHandle) -> tauri::Result<Menu<tauri::Wry>> {
    let s = shell(app);
    let labels = s.labels.lock().unwrap().clone();
    let count = s.unread.load(Ordering::Relaxed);
    let unread = MenuItem::with_id(
        app,
        "tray:unread",
        unread_text(&labels, count),
        false,
        None::<&str>,
    )?;
    *s.tray_unread.lock().unwrap() = Some(unread.clone());
    Menu::with_items(
        app,
        &[
            &unread,
            &PredefinedMenuItem::separator(app)?,
            &MenuItem::with_id(app, "tray:open", &labels.open, true, None::<&str>)?,
            &MenuItem::with_id(app, "tray:refresh", &labels.refresh, true, None::<&str>)?,
            &PredefinedMenuItem::separator(app)?,
            &MenuItem::with_id(app, "tray:quit", &labels.quit, true, None::<&str>)?,
        ],
    )
}

/// Fetches every feed now, through the shell's own connection (the window
/// may be closed). New entries arrive as live events.
fn refresh_all(app: &AppHandle) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let Some(conn) = shell(&app).conn.read().await.clone() else {
            return;
        };
        match conn.refresh_all().await {
            Ok(queued) => tracing::info!(queued, "refreshing all feeds"),
            Err(e) => tracing::warn!(error = %e, "couldn't refresh the feeds"),
        }
        if !conn.signed_in().await {
            stop_events(&app);
            signed_out(&app);
        }
    });
}

fn build_tray(app: &AppHandle) -> tauri::Result<()> {
    let mut tray = TrayIconBuilder::with_id(TRAY)
        .tooltip("Lumen")
        .menu(&tray_menu(app)?)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id().as_ref() {
            "tray:open" => show_main(app),
            "tray:refresh" => refresh_all(app),
            "tray:quit" => app.exit(0),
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

// ── App menu ─────────────────────────────────────────────────────────────────

fn menu_state(app: &AppHandle) -> menu::MenuState {
    menu::MenuState {
        mac: cfg!(target_os = "macos"),
        updater: updater_pubkey().is_some(),
        always_on_top: shell(app).always_on_top.load(Ordering::Relaxed),
    }
}

fn install_menu(app: &AppHandle) -> tauri::Result<()> {
    let labels = shell(app).menu_labels.lock().unwrap().clone();
    let menu = menu::build(app, &menu::spec(menu_state(app)), &labels)?;
    app.set_menu(menu)?;
    Ok(())
}

fn on_menu(app: &AppHandle, id: &str) {
    use menu::{Action, ShellAction};
    let Some(action) = menu::action_for(id) else {
        return;
    };
    match action {
        Action::Page(cmd) => {
            show_main(app);
            let _ = app.emit_to(MAIN, "lumen://command", menu::CommandPayload { id: cmd });
        }
        Action::Shell(ShellAction::Reload) => {
            if let Some(w) = main_window(app) {
                let _ = w.reload();
            }
        }
        Action::Shell(ShellAction::AlwaysOnTop) => {
            let s = shell(app);
            let on = !s.always_on_top.load(Ordering::Relaxed);
            s.always_on_top.store(on, Ordering::Relaxed);
            if let Some(w) = main_window(app) {
                let _ = w.set_always_on_top(on);
            }
            // Keep the check mark right whatever the platform did on click.
            if let Some(item) = app
                .menu()
                .and_then(|m| find_check(&m, menu::always_on_top_id()))
            {
                let _ = item.set_checked(on);
            }
        }
        Action::Shell(ShellAction::CheckUpdates) => {
            show_main(app);
            let app = app.clone();
            tauri::async_runtime::spawn(async move {
                let notice = match find_update(&app).await {
                    Ok(Some(info)) => UpdateNotice::Available {
                        version: info.version,
                        notes: info.notes,
                    },
                    Ok(None) => UpdateNotice::None,
                    Err(message) => UpdateNotice::Error { message },
                };
                let _ = app.emit_to(MAIN, "lumen://update", notice);
            });
        }
        Action::Shell(ShellAction::Website) => {
            if let Ok(u) = url::Url::parse(menu::WEBSITE) {
                open_external(app, &u);
            }
        }
        Action::Shell(ShellAction::Quit) => app.exit(0),
    }
}

/// A check item anywhere in the menu (it sits in a submenu).
fn find_check(menu: &Menu<tauri::Wry>, id: &str) -> Option<tauri::menu::CheckMenuItem<tauri::Wry>> {
    menu.items().ok()?.into_iter().find_map(|item| {
        item.as_submenu()
            .and_then(|sub| sub.get(id))
            .and_then(|i| i.as_check_menuitem().cloned())
    })
}

// ── Live events and notifications ────────────────────────────────────────────

struct TauriSink {
    app: AppHandle,
    generation: u64,
}

impl TauriSink {
    /// Still the current stream (not stopped by a sign-out or a server
    /// switch while it was finishing a request)?
    fn current(&self) -> bool {
        shell(&self.app).events_gen.load(Ordering::SeqCst) == self.generation
    }
}

impl events::Sink for TauriSink {
    fn event(&self, json: &str) {
        if !self.current() {
            return;
        }
        if let Ok(value) = serde_json::from_str::<serde_json::Value>(json) {
            if let Some(n) = notify::parse(&value) {
                show_notification(&self.app, &n);
            }
            let _ = self.app.emit_to(MAIN, "lumen://event", value);
        }
    }

    fn unread(&self, total: u32) {
        // Counted after every burst; the tray, menu and badge only change
        // when the number does.
        if self.current() && shell(&self.app).unread.load(Ordering::Relaxed) != total {
            set_unread(&self.app, total);
        }
    }

    fn signed_out(&self) {
        if self.current() {
            signed_out(&self.app);
        }
    }
}

/// A rule's "notify me", as a system notification when the person isn't
/// looking at the app.
fn show_notification(app: &AppHandle, event: &notify::NotifyEvent) {
    let s = shell(app);
    let enabled = s.config.lock().unwrap().notifications;
    let (visible, focused) = main_window(app).map_or((false, false), |w| {
        (
            w.is_visible().unwrap_or(false),
            w.is_focused().unwrap_or(false),
        )
    });
    if !notify::wanted(enabled, visible, focused)
        || !s
            .notify_throttle
            .lock()
            .unwrap()
            .allow(std::time::Instant::now())
    {
        return;
    }
    let untitled = s.menu_labels.lock().unwrap().get("untitled").to_owned();
    let n = notify::notice(event, &untitled);
    if let Err(e) = app
        .notification()
        .builder()
        .title(n.title)
        .body(n.body)
        .extra(notify::ENTRY_KEY, n.entry_id)
        .show()
    {
        tracing::warn!(error = %e, "couldn't show a notification");
    }
}

/// Clicking a notification opens its entry.
fn install_notification_clicks(app: &AppHandle) {
    let handle = app.clone();
    let _ = app.notification().on_action(move |action| {
        if action.action_id() != "tap" {
            return;
        }
        let id = action
            .notification()
            .and_then(|n| n.extra().get(notify::ENTRY_KEY))
            .and_then(serde_json::Value::as_i64)
            .filter(|id| *id > 0);
        match id {
            Some(id) => deliver_link(&handle, DeepLink::Entry { id }),
            None => show_main(&handle),
        }
    });
}

/// The token stopped working or the person signed out: clear the badge and
/// send the page to sign-in.
fn signed_out(app: &AppHandle) {
    set_unread(app, 0);
    let _ = app.emit_to(MAIN, "lumen://signed-out", ());
}

fn stop_events(app: &AppHandle) {
    let s = shell(app);
    let mut current = s.events_stop.lock().unwrap();
    s.events_gen.fetch_add(1, Ordering::SeqCst);
    if let Some(stop) = current.take() {
        stop.notify_one();
    }
}

fn start_events(app: &AppHandle, conn: Arc<Connection>) {
    let s = shell(app);
    let mut current = s.events_stop.lock().unwrap();
    let generation = s.events_gen.fetch_add(1, Ordering::SeqCst) + 1;
    if let Some(old) = current.take() {
        old.notify_one();
    }
    let stop = Arc::new(Notify::new());
    *current = Some(stop.clone());
    drop(current);
    let sink = Arc::new(TauriSink {
        app: app.clone(),
        generation,
    });
    tauri::async_runtime::spawn(events::run(conn, sink, stop));
}

// ── Deep links ───────────────────────────────────────────────────────────────

fn deliver_link(app: &AppHandle, link: DeepLink) {
    show_main(app);
    let now = shell(app).links.lock().unwrap().arrive(link);
    if let Some(link) = now {
        let _ = app.emit_to(MAIN, "lumen://deeplink", &link);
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
    /// A saved server the app won't use (plain `http://` to another
    /// computer, saved by an older version), with why: the page sends
    /// people to the server-address screen with it.
    refused_server: Option<RefusedServer>,
    signed_in: bool,
    close_to_tray: bool,
    start_at_login: bool,
    dock_badge: bool,
    notifications: bool,
    can_update: bool,
    /// For the page's `lumen-image:` addresses (`images.rs`).
    image_key: String,
}

#[derive(Serialize)]
struct RefusedServer {
    url: String,
    /// `config::NEEDS_HTTPS`, or the shell's reason in English.
    reason: String,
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
    let (server_url, refused_server) = match config.server() {
        Ok(server) => (server.map(String::from), None),
        Err(reason) => (
            None,
            config.server_url.map(|url| RefusedServer { url, reason }),
        ),
    };
    DesktopState {
        version: env!("CARGO_PKG_VERSION"),
        os: std::env::consts::OS,
        server_url,
        refused_server,
        signed_in,
        close_to_tray: config.close_to_tray,
        start_at_login: app.autolaunch().is_enabled().unwrap_or(false),
        dock_badge: config.dock_badge,
        notifications: config.notifications,
        can_update: updater_pubkey().is_some(),
        image_key: s.image_key.clone(),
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
    // Taken out first, so the logout below doesn't hold up other requests.
    let conn = s.conn.write().await.take();
    if let Some(conn) = conn {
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
    // The query is left out of the log (search terms and the like).
    let method = request.method.clone();
    let path = request
        .path
        .split('?')
        .next()
        .unwrap_or_default()
        .to_owned();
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

/// The unread count on the Dock or taskbar icon, on or off.
#[tauri::command]
fn set_dock_badge(app: AppHandle, value: bool) {
    shell(&app).config.lock().unwrap().dock_badge = value;
    save_config(&app);
    let count = shell(&app).unread.load(Ordering::Relaxed);
    set_unread(&app, count);
}

/// System notifications for rules' "notify me", on or off.
#[tauri::command]
fn set_notifications(app: AppHandle, value: bool) {
    shell(&app).config.lock().unwrap().notifications = value;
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
    *shell(&app).labels.lock().unwrap() = labels.cleaned();
    if let (Some(tray), Ok(menu)) = (app.tray_by_id(TRAY), tray_menu(&app)) {
        let _ = tray.set_menu(Some(menu));
    }
    let count = shell(&app).unread.load(Ordering::Relaxed);
    set_unread(&app, count);
}

/// The app menu's texts (and the notifications' "untitled"), in the page's
/// language: `menu.rs` keys to texts.
#[tauri::command]
fn set_menu_labels(app: AppHandle, labels: HashMap<String, String>) {
    *shell(&app).menu_labels.lock().unwrap() = menu::Labels::from_page(labels);
    if let Err(e) = install_menu(&app) {
        tracing::warn!(error = %e, "couldn't update the menu");
    }
}

/// The page is listening: hand over deep links that arrived before it was.
#[tauri::command]
fn take_deep_links(app: AppHandle) -> Vec<DeepLink> {
    shell(&app).links.lock().unwrap().take()
}

/// `GET /api/v1/opml`'s options, as the page sends them.
#[derive(Debug, Default, serde::Deserialize)]
#[serde(default)]
struct OpmlQuery {
    folder: Option<String>,
    layout: Option<String>,
    rsshub: Option<String>,
    /// Hidden feeds too (the server allows it only while they are unlocked).
    include_hidden: Option<String>,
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
        match self.include_hidden.as_deref() {
            None | Some("false") => {}
            Some("true") => parts.push("include_hidden=true".into()),
            Some(_) => return Err("unknown hidden-feeds option".into()),
        }
        Ok(if parts.is_empty() {
            String::new()
        } else {
            format!("?{}", parts.join("&"))
        })
    }
}

fn downloads(app: &AppHandle) -> Result<PathBuf, String> {
    app.path()
        .download_dir()
        .map_err(|_| "no Downloads folder".to_string())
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
    let path = files::write_new_file(&downloads(&app)?, "lumen", "opml", &body)
        .map_err(|e| e.to_string())?;
    Ok(path.display().to_string())
}

/// The header that carries an export's suggested file name.
const FILE_NAME_HEADER: &str = "x-lumen-file-name";

/// Saves a file the page made (the account's data, rules, a quote card) to
/// the Downloads folder and returns its path. The body is the file's raw
/// bytes; the name (cleaned up, allowed types only) is a header.
/// Async, so writing a large file doesn't hold up the window.
#[tauri::command]
async fn save_export(app: AppHandle, request: tauri::ipc::Request<'_>) -> Result<String, String> {
    let tauri::ipc::InvokeBody::Raw(body) = request.body() else {
        return Err("send the file's bytes".into());
    };
    let name = request
        .headers()
        .get(FILE_NAME_HEADER)
        .and_then(|v| v.to_str().ok())
        .ok_or("the file needs a name")?;
    let path = files::save_export(&downloads(&app)?, name, body)?;
    Ok(path.display().to_string())
}

/// "Download your data": the shell fetches the account's export itself and
/// streams it to a new file in the Downloads folder (`files.rs`); it can be
/// larger than any answer `api_request` passes to the page. Returns the
/// file's path; a refusal from the server comes back with its error code.
#[tauri::command]
async fn export_data(
    app: AppHandle,
    include_hidden: Option<bool>,
) -> Result<String, files::ExportError> {
    let conn = shell(&app)
        .conn
        .read()
        .await
        .clone()
        .ok_or("connect to a Lumen server first")?;
    let saved =
        files::save_account_export(&conn, &downloads(&app)?, include_hidden.unwrap_or(false)).await;
    if saved.is_err() && !conn.signed_in().await {
        stop_events(&app);
        signed_out(&app);
    }
    Ok(saved?.display().to_string())
}

/// Saves a picture's original (the lightbox's Download button) to the
/// Downloads folder and returns its path. The page hands over only the
/// picture's address; the shell fetches it through the server's image proxy
/// with the device token (`images.rs`), checks from its bytes that it is a
/// raster picture, and writes it under the address's cleaned-up name, never
/// over an existing file (`files.rs`).
#[tauri::command]
async fn save_image(app: AppHandle, url: String) -> Result<String, String> {
    let url = images::picture_url(&url)?;
    let conn = shell(&app)
        .conn
        .read()
        .await
        .clone()
        .ok_or("connect to a Lumen server first")?;
    let body = images::fetch_original(&conn, &url).await?;
    let path = files::save_image(&downloads(&app)?, &url, &body)?;
    Ok(path.display().to_string())
}

#[derive(Serialize)]
struct UpdateInfo {
    version: String,
    notes: Option<String>,
}

/// Looks for an update; keeps it for `install_update`.
async fn find_update(app: &AppHandle) -> Result<Option<UpdateInfo>, String> {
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
    *shell(app).update.lock().unwrap() = update;
    Ok(info)
}

#[tauri::command]
async fn check_update(app: AppHandle) -> Result<Option<UpdateInfo>, String> {
    find_update(&app).await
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

/// Checks for updates in the background (see `updates.rs`). A new version
/// is only announced to the page, which offers to install it.
async fn background_updates(app: AppHandle) {
    let last = shell(&app).config.lock().unwrap().last_update_check;
    let mut delay = updates::first_delay(last, updates::now_secs());
    loop {
        tokio::time::sleep(delay).await;
        let result = find_update(&app).await;
        match &result {
            Ok(found) => {
                shell(&app).config.lock().unwrap().last_update_check = Some(updates::now_secs());
                save_config(&app);
                if let Some(info) = found
                    && shell(&app)
                        .announced
                        .lock()
                        .unwrap()
                        .first_time(&info.version)
                {
                    tracing::info!(version = %info.version, "an update is available");
                    let _ = app.emit_to(
                        MAIN,
                        "lumen://update",
                        UpdateNotice::Available {
                            version: info.version.clone(),
                            notes: info.notes.clone(),
                        },
                    );
                }
            }
            Err(e) => tracing::info!(error = %e, "background update check failed"),
        }
        delay = updates::next_delay(result.is_ok());
    }
}

// ── Pictures ─────────────────────────────────────────────────────────────────

/// A `lumen-image:` request: a picture through the server's image proxy,
/// with the shell's connection and token (`images.rs`). Only the main
/// window may use it, and within it only the bundled page, which alone has
/// the key (frames load in the same web view).
async fn serve_image(
    app: &AppHandle,
    from_main: bool,
    request: tauri::http::Request<Vec<u8>>,
) -> tauri::http::Response<Vec<u8>> {
    let mut forbidden = tauri::http::Response::new(Vec::new());
    *forbidden.status_mut() = tauri::http::StatusCode::FORBIDDEN;
    let Some(s) = app.try_state::<Shell>().filter(|_| from_main) else {
        return forbidden;
    };
    let conn = s.conn.read().await.clone();
    images::serve(&request, &s.image_key, conn.as_deref(), &s.image_slots).await
}

// ── Window ───────────────────────────────────────────────────────────────────

/// The window only ever shows the bundled UI; anything else opens in the
/// system browser.
fn is_app_url(u: &url::Url) -> bool {
    is_bundled_url(u, cfg!(target_os = "windows"))
        || (cfg!(debug_assertions)
            && u.scheme() == "http"
            && u.host_str() == Some("localhost")
            && u.port() == Some(5173))
        || u.as_str() == "about:blank"
}

/// The bundled page's address exactly as Tauri serves it (`build_window`
/// leaves `use_https_scheme` off): `http://tauri.localhost` on Windows,
/// `tauri://localhost` on macOS and Linux; no port, no user.
fn is_bundled_url(u: &url::Url, windows: bool) -> bool {
    let (scheme, host) = if windows {
        ("http", "tauri.localhost")
    } else {
        ("tauri", "localhost")
    };
    u.scheme() == scheme
        && u.host_str() == Some(host)
        && u.port().is_none()
        && u.username().is_empty()
        && u.password().is_none()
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

/// The configured server's origin (`scheme://host[:port]`) as a CSP source,
/// or `None`. The address was normalised when it was saved; this also keeps
/// out anything a CSP source can't hold (an IPv6 literal, for one).
fn server_origin(server_url: Option<&str>) -> Option<String> {
    let u = url::Url::parse(server_url?).ok()?;
    if !matches!(u.scheme(), "http" | "https") {
        return None;
    }
    let origin = u.origin().ascii_serialization();
    let host_and_port = origin.split_once("://")?.1;
    host_and_port
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b':'))
        .then_some(origin)
}

/// The server's origin now; it changes with Switch Server…
fn current_server_origin(app: &AppHandle) -> Option<String> {
    let s = app.try_state::<Shell>()?;
    let url = s.config.lock().unwrap().server().ok().flatten()?;
    server_origin(Some(url.as_str()))
}

/// The bundled page's CSP with the server's origin added to `frame-src`, so
/// the page can frame the server's YouTube page (`/embed/youtube/<id>`;
/// YouTube's player needs a referrer, which `tauri://` pages don't send).
/// Nothing else changes; without a server the CSP stays as it is.
fn csp_with_server_frames(csp: &str, origin: Option<&str>) -> String {
    let Some(origin) = origin else {
        return csp.to_owned();
    };
    csp.split(';')
        .map(|d| {
            let name = d.split_whitespace().next();
            if name == Some("frame-src") && !d.split_whitespace().any(|s| s == origin) {
                format!("{} {origin}", d.trim_end())
            } else {
                d.to_owned()
            }
        })
        .collect::<Vec<_>>()
        .join(";")
}

/// The server's YouTube page, which the page frames on this server only.
fn is_server_embed(u: &url::Url, origin: Option<&str>) -> bool {
    matches!(u.scheme(), "http" | "https")
        && origin.is_some_and(|o| u.origin().ascii_serialization() == o)
        && u.path().starts_with("/embed/youtube/")
}

/// Does the navigation handler see the page's frames' loads as well as its
/// own (lu-i7h, lu-0jt)? Tauri 2.12's `on_navigation` gets only the
/// address, and wry 0.57 hands over no more on any platform:
///
/// - **Windows:** wry listens to WebView2's `NavigationStarting`, which is
///   the top-level page's only (frames raise `FrameNavigationStarting`,
///   which wry doesn't hook). Frames load what the CSP's `frame-src` allows
///   without asking the handler, so it lets the window load the bundled
///   page only, and an embed host can never replace it.
/// - **macOS:** wry's `decidePolicyForNavigationAction:` runs for every
///   frame; `WKNavigationAction.targetFrame.isMainFrame` would tell them
///   apart, but wry drops it, and the delegate is wry's own object (taking
///   it over would drop wry's page-load and download handling).
/// - **Linux:** wry's `decide-policy` handler runs for every frame and stops
///   the signal, so a handler of ours would never run; WebKitGTK's
///   navigation actions don't say which frame they load in anyway.
///
/// So on macOS and Linux the handler must let the embed hosts (and the
/// server's YouTube page) through for the frames' sake, and can't refuse
/// them to the top-level page. What keeps them out of it there: frames are
/// sandboxed without `allow-top-navigation` (the web client's
/// `IFRAME_SANDBOX`), the CSP has `form-action 'none'`, and the page opens
/// feeds' links as new windows, which go to the system browser.
const FRAMES_REACH_NAVIGATION: bool = !cfg!(target_os = "windows");

/// May the window load `u`? The bundled page, and, where the navigation
/// handler also sees frames' loads (`frames_reach`), the embeds the page
/// frames and the server's YouTube page.
fn may_navigate(u: &url::Url, server_origin: Option<&str>, frames_reach: bool) -> bool {
    is_app_url(u) || (frames_reach && (is_embed_url(u) || is_server_embed(u, server_origin)))
}

fn open_external(app: &AppHandle, u: &url::Url) {
    if !matches!(u.scheme(), "http" | "https" | "mailto") {
        return;
    }
    let u = if u.scheme() == "mailto" {
        plain_mailto(u)
    } else {
        u.clone()
    };
    if let Err(e) = app.opener().open_url(u.as_str(), None::<&str>) {
        tracing::warn!(error = %e, "couldn't open the link");
    }
}

/// A `mailto:` link from a feed keeps its addressees, subject and body only:
/// some mail programs read `attach=` (a local file) or extra headers from it.
fn plain_mailto(u: &url::Url) -> url::Url {
    let kept: Vec<(String, String)> = u
        .query_pairs()
        .filter(|(k, _)| {
            matches!(
                k.to_ascii_lowercase().as_str(),
                "subject" | "body" | "cc" | "to"
            )
        })
        .map(|(k, v)| (k.into_owned(), v.into_owned()))
        .collect();
    let mut out = u.clone();
    out.set_query(None);
    if !kept.is_empty() {
        out.query_pairs_mut().extend_pairs(kept);
    }
    out
}

fn build_window(app: &AppHandle, visible: bool) -> tauri::Result<WebviewWindow> {
    let nav = app.clone();
    let popup = app.clone();
    let pages = app.clone();
    WebviewWindowBuilder::new(app, MAIN, WebviewUrl::App("index.html".into()))
        .title("Lumen")
        .inner_size(1280.0, 820.0)
        .min_inner_size(720.0, 480.0)
        .visible(visible)
        // Tauri's file-drop handler takes every drag over the webview (on
        // macOS too), so the page never sees the sidebar's own drags. Nothing
        // here uses file drops: OPML import picks its file.
        .disable_drag_drop_handler()
        // Read when each page loads: switching servers reloads the page
        // (ConnectPage), so the CSP names the server in use.
        .on_web_resource_request(move |_, response| {
            let Some(csp) = response
                .headers()
                .get(tauri::http::header::CONTENT_SECURITY_POLICY)
                .and_then(|v| v.to_str().ok())
            else {
                return;
            };
            let origin = current_server_origin(&pages);
            let updated = csp_with_server_frames(csp, origin.as_deref());
            if let Ok(value) = tauri::http::HeaderValue::from_str(&updated) {
                response
                    .headers_mut()
                    .insert(tauri::http::header::CONTENT_SECURITY_POLICY, value);
            }
        })
        .on_navigation(move |u| {
            if may_navigate(
                u,
                current_server_origin(&nav).as_deref(),
                FRAMES_REACH_NAVIGATION,
            ) {
                return true;
            }
            open_external(&nav, u);
            false
        })
        // A new page (Reload, switching servers) listens for deep links
        // only once it asks for the ones kept for it.
        .on_page_load(|webview, payload| {
            if payload.event() == tauri::webview::PageLoadEvent::Started
                && let Some(s) = webview.try_state::<Shell>()
            {
                s.links.lock().unwrap().page_loading();
            }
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
    let hidden = starts_hidden(std::env::args());

    let mut builder = tauri::Builder::default()
        // First, so a second launch hands over to this one before anything
        // else starts (its deep links arrive through the deep-link plugin).
        .plugin(tauri_plugin_single_instance::init(|app, args, _cwd| {
            if !starts_hidden(&args) {
                show_main(app);
            }
        }))
        .plugin(tauri_plugin_deep_link::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_notification::init())
        // Size, position and the like; whether the window shows is the
        // app's call (start at login keeps it in the tray).
        .plugin(
            tauri_plugin_window_state::Builder::default()
                .with_state_flags(
                    tauri_plugin_window_state::StateFlags::all()
                        - tauri_plugin_window_state::StateFlags::VISIBLE,
                )
                .build(),
        )
        // Off until the person turns it on in Settings; a login launch
        // stays in the tray.
        .plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            Some(vec![HIDDEN_ARG]),
        ));
    if let Some(key) = updater_pubkey() {
        builder = builder.plugin(tauri_plugin_updater::Builder::new().pubkey(key).build());
    }

    let app = builder
        .setup(move |app| {
            let handle = app.handle().clone();
            let config_dir = app.path().app_config_dir()?;
            let config = Config::load(&config_dir);
            let http = connection::http_client();
            let store: Arc<dyn TokenStore> = Arc::new(OsKeychain);
            // A saved address the app no longer accepts (plain `http://`
            // to another computer) gets no connection: the page asks for a
            // new one, and the token for it stays unused in the keychain.
            let conn = match config.server() {
                Ok(server) => server,
                Err(reason) => {
                    tracing::warn!(%reason, "not using the saved server");
                    None
                }
            }
            .map(|base| Arc::new(Connection::new(base, http.clone(), store.clone())));
            app.manage(Shell {
                config_dir,
                config: Mutex::new(config),
                http,
                store,
                conn: RwLock::new(conn.clone()),
                events_stop: Mutex::new(None),
                events_gen: AtomicU64::new(0),
                unread: AtomicU32::new(0),
                labels: Mutex::new(TrayLabels::default()),
                menu_labels: Mutex::new(menu::Labels::default()),
                tray_unread: Mutex::new(None),
                always_on_top: AtomicBool::new(false),
                links: Mutex::new(links::Inbox::default()),
                update: Mutex::new(None),
                announced: Mutex::new(updates::Announced::default()),
                notify_throttle: Mutex::new(notify::Throttle::default()),
                image_slots: Semaphore::new(images::MAX_IN_FLIGHT),
                image_key: images::new_key(),
            });
            let window = build_window(&handle, !hidden)?;
            #[cfg(target_os = "macos")]
            if let Err(e) = window.with_webview(|w| webkit::inherit_media_gestures(w.inner())) {
                tracing::info!(error = %e, "couldn't reach the web view");
            }
            #[cfg(not(target_os = "macos"))]
            let _ = window;
            install_menu(&handle)?;
            build_tray(&handle)?;
            install_notification_clicks(&handle);
            install_deep_links(&handle);
            if let Some(conn) = conn {
                let h = handle.clone();
                tauri::async_runtime::spawn(async move {
                    if conn.signed_in().await {
                        start_events(&h, conn);
                    }
                });
            }
            if updater_pubkey().is_some() {
                tauri::async_runtime::spawn(background_updates(handle.clone()));
            }
            Ok(())
        })
        .register_asynchronous_uri_scheme_protocol(images::SCHEME, |ctx, request, responder| {
            let app = ctx.app_handle().clone();
            let from_main = ctx.webview_label() == MAIN;
            tauri::async_runtime::spawn(async move {
                responder.respond(serve_image(&app, from_main, request).await);
            });
        })
        .on_menu_event(|app, event| on_menu(app, event.id().as_ref()))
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
            set_dock_badge,
            set_notifications,
            set_menu_labels,
            save_export,
            save_image,
            export_data,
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
    #[test]
    fn mailto_links_lose_attachments_and_headers() {
        let u =
            url::Url::parse("mailto:a@example.com?subject=Hi&attach=/etc/passwd&X-Hdr=1&body=Yo")
                .unwrap();
        let out = super::plain_mailto(&u);
        assert_eq!(out.as_str(), "mailto:a@example.com?subject=Hi&body=Yo");
        let bare = url::Url::parse("mailto:a@example.com?attach=~/.ssh/id_rsa").unwrap();
        assert_eq!(super::plain_mailto(&bare).as_str(), "mailto:a@example.com");
    }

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
            include_hidden: None,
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
        let hidden = |v: &str| OpmlQuery {
            include_hidden: Some(v.into()),
            ..OpmlQuery::default()
        };
        assert_eq!(hidden("true").to_query().unwrap(), "?include_hidden=true");
        assert_eq!(hidden("false").to_query().unwrap(), "");
        assert!(hidden("1&x=y").to_query().is_err());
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
        let (here, elsewhere) = if cfg!(target_os = "windows") {
            (
                "http://tauri.localhost/feed/3",
                "tauri://localhost/index.html",
            )
        } else {
            (
                "tauri://localhost/index.html",
                "http://tauri.localhost/feed/3",
            )
        };
        assert!(ok(here));
        assert!(!ok(elsewhere));
        assert!(ok("about:blank"));
        assert!(!ok("https://example.com/"));
        assert!(!ok("tauri://evil/"));
        assert!(!ok("file:///etc/passwd"));
        assert!(!ok("javascript:alert(1)"));
    }

    /// Only the platform's own form, without a port (lu-8iv).
    #[test]
    fn the_bundled_page_has_one_exact_address_per_platform() {
        let bundled =
            |s: &str, windows: bool| is_bundled_url(&url::Url::parse(s).unwrap(), windows);
        assert!(bundled("http://tauri.localhost/", true));
        assert!(bundled("http://tauri.localhost/settings?x=1#y", true));
        assert!(bundled("http://tauri.localhost:80/", true));
        assert!(bundled("tauri://localhost/", false));
        assert!(bundled("tauri://localhost/index.html", false));
        for (bad, windows) in [
            ("http://tauri.localhost:8080/", true),
            ("http://tauri.localhost:1/", true),
            ("https://tauri.localhost/", true),
            ("https://tauri.localhost:8443/", true),
            ("tauri://localhost/", true),
            ("http://user@tauri.localhost/", true),
            ("http://evil.tauri.localhost/", true),
            ("http://tauri.localhost/", false),
            ("https://tauri.localhost/", false),
            ("tauri://localhost:8080/", false),
            ("tauri://user:pw@localhost/", false),
            ("tauri://evil/", false),
            ("http://localhost/", false),
        ] {
            assert!(!bundled(bad, windows), "{bad} (windows: {windows})");
        }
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

    /// Where the navigation handler sees only the top-level page (Windows),
    /// an embed host or the server's page can't replace the app there; where
    /// it sees frames too, they must pass for the frames (lu-i7h, lu-0jt).
    #[test]
    fn embeds_replace_the_page_nowhere_the_shell_can_tell() {
        let origin = Some("https://reader.example.com");
        let may = |s: &str, frames_reach: bool| {
            may_navigate(&url::Url::parse(s).unwrap(), origin, frames_reach)
        };
        for embed in [
            "https://www.youtube-nocookie.com/embed/abc",
            "https://codepen.io/x/embed/y",
            "https://reader.example.com/embed/youtube/aqz-KE-bpKQ",
        ] {
            assert!(!may(embed, false), "{embed}");
            assert!(may(embed, true), "{embed}");
        }
        let app = if cfg!(target_os = "windows") {
            "http://tauri.localhost/"
        } else {
            "tauri://localhost/"
        };
        for frames_reach in [false, true] {
            assert!(may(app, frames_reach));
            assert!(!may("https://evil.example/", frames_reach));
            assert!(!may("https://reader.example.com/", frames_reach));
        }
        assert_eq!(FRAMES_REACH_NAVIGATION, !cfg!(target_os = "windows"));
    }

    /// The server's origin joins `frame-src` exactly, for its YouTube page
    /// (lu-nv7); every other directive and frame host stays as it was.
    #[test]
    fn csp_frames_the_server_and_nothing_else() {
        let c = config();
        let csp = c["app"]["security"]["csp"].as_str().unwrap();
        let directives =
            |csp: &str| -> Vec<String> { csp.split(';').map(|d| d.trim().to_owned()).collect() };
        let frames = |csp: &str| -> Vec<String> {
            directives(csp)
                .into_iter()
                .find(|d| d.starts_with("frame-src "))
                .unwrap()
                .split_whitespace()
                .skip(1)
                .map(str::to_owned)
                .collect()
        };

        assert_eq!(csp_with_server_frames(csp, None), csp);

        let origin = "https://reader.example.com:8443";
        let with = csp_with_server_frames(csp, Some(origin));
        let mut expected = frames(csp);
        expected.push(origin.to_owned());
        assert_eq!(frames(&with), expected);
        let others = |csp: &str| -> Vec<String> {
            directives(csp)
                .into_iter()
                .filter(|d| !d.starts_with("frame-src "))
                .collect()
        };
        assert_eq!(others(&with), others(csp));
        // Applying it again (a second page load) doesn't repeat it.
        assert_eq!(csp_with_server_frames(&with, Some(origin)), with);
        // A CSP without `frame-src` doesn't get one.
        assert_eq!(
            csp_with_server_frames("default-src 'self'", Some(origin)),
            "default-src 'self'"
        );
    }

    #[test]
    fn the_server_origin_is_exact() {
        let o = |s: &str| server_origin(Some(s));
        assert_eq!(
            o("https://reader.example.com/").as_deref(),
            Some("https://reader.example.com")
        );
        assert_eq!(
            o("https://reader.example.com:443/").as_deref(),
            Some("https://reader.example.com")
        );
        assert_eq!(
            o("http://192.168.1.20:8080/").as_deref(),
            Some("http://192.168.1.20:8080")
        );
        assert_eq!(
            o("https://bücher.example/").as_deref(),
            Some("https://xn--bcher-kva.example")
        );
        assert_eq!(server_origin(None), None);
        assert_eq!(o("not a url"), None);
        assert_eq!(o("ftp://reader.example.com/"), None);
        // A CSP source can't hold an IPv6 literal.
        assert_eq!(o("http://[::1]:8080/"), None);
        // `normalize_server_url` output always qualifies.
        let saved = config::normalize_server_url("reader.example.com").unwrap();
        assert_eq!(
            o(saved.as_str()).as_deref(),
            Some("https://reader.example.com")
        );
    }

    #[test]
    fn only_the_servers_youtube_page_loads_in_frames() {
        let origin = Some("https://reader.example.com");
        let ok =
            |s: &str, origin: Option<&str>| is_server_embed(&url::Url::parse(s).unwrap(), origin);
        assert!(ok(
            "https://reader.example.com/embed/youtube/aqz-KE-bpKQ?autoplay=1",
            origin
        ));
        assert!(!ok(
            "https://reader.example.com/embed/youtube/aqz-KE-bpKQ",
            None
        ));
        assert!(!ok("https://reader.example.com/", origin));
        assert!(!ok("https://reader.example.com/api/v1/entries", origin));
        assert!(!ok(
            "http://reader.example.com/embed/youtube/aqz-KE-bpKQ",
            origin
        ));
        assert!(!ok(
            "https://reader.example.com:8443/embed/youtube/aqz-KE-bpKQ",
            origin
        ));
        assert!(!ok(
            "https://evil.example/embed/youtube/aqz-KE-bpKQ",
            origin
        ));
        assert!(!ok(
            "https://reader.example.com.evil.example/embed/youtube/x",
            origin
        ));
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
                "allow-set-dock-badge",
                "allow-set-notifications",
                "allow-set-menu-labels",
                "allow-save-export",
                "allow-save-image",
                "allow-export-data",
            ]
        );
    }

    /// Start at login passes `--hidden`; the app then stays in the tray.
    #[test]
    fn login_launches_start_hidden() {
        assert!(starts_hidden(["/Applications/Lumen.app/x", "--hidden"]));
        assert!(!starts_hidden(["/Applications/Lumen.app/x"]));
        // The program's own path doesn't count, nor look-alikes.
        assert!(!starts_hidden(["--hidden"]));
        assert!(!starts_hidden(["lumen", "--hidden=no", "-hidden"]));
        assert!(starts_hidden(["lumen", "lumen://entry/1", "--hidden"]));
    }

    #[test]
    fn the_badge_can_be_turned_off() {
        assert_eq!(badge_count(7, true), Some(7));
        assert_eq!(badge_count(0, true), None);
        assert_eq!(badge_count(7, false), None);
    }

    #[test]
    fn tray_labels_fill_in_the_count() {
        let l = TrayLabels::default();
        assert_eq!(unread_text(&l, 3), "3 unread");
        // An older page that doesn't send the refresh label still works.
        let l: TrayLabels =
            serde_json::from_str(r#"{"open":"打开","quit":"退出","unread":"{count} 未读"}"#)
                .unwrap();
        assert_eq!(unread_text(&l, 2), "2 未读");
        assert_eq!(l.refresh, "Refresh all feeds");
        let l = TrayLabels {
            open: "Open\u{0}\nLumen".into(),
            quit: " ".into(),
            unread: "x".repeat(500),
            refresh: "Refresh".into(),
        }
        .cleaned();
        assert_eq!(l.open, "OpenLumen");
        assert_eq!(l.quit, "Quit Lumen");
        assert_eq!(l.unread.chars().count(), 80);
    }

    /// Podcasts and videos over plain `http:` play, as on the web (the
    /// server's CSP allows `media-src http:` too). Pictures stay `https:`
    /// (lu-463).
    #[test]
    fn csp_media_matches_the_web() {
        let c = config();
        let csp = c["app"]["security"]["csp"].as_str().unwrap();
        let directive = |name: &str| -> Vec<&str> {
            csp.split(';')
                .find(|d| d.trim().starts_with(name))
                .unwrap()
                .split_whitespace()
                .skip(1)
                .collect()
        };
        assert!(directive("media-src").contains(&"http:"));
        assert!(directive("media-src").contains(&"https:"));
        assert!(!directive("img-src").contains(&"http:"));
        assert!(!directive("frame-src").contains(&"http:"));
    }

    /// Pictures may load through the shell's `lumen-image:` scheme, in its
    /// macOS/Linux and Windows forms, and only pictures (lu-xsw).
    #[test]
    fn csp_lets_pictures_through_the_image_scheme() {
        let c = config();
        let csp = c["app"]["security"]["csp"].as_str().unwrap();
        let directive = |name: &str| -> Vec<&str> {
            csp.split(';')
                .find(|d| d.trim().starts_with(name))
                .unwrap()
                .split_whitespace()
                .skip(1)
                .collect()
        };
        let unix = format!("{}:", images::SCHEME);
        let windows = format!("http://{}.localhost", images::SCHEME);
        let img = directive("img-src");
        assert!(img.contains(&unix.as_str()), "{img:?}");
        assert!(img.contains(&windows.as_str()), "{img:?}");
        for other in ["default-src", "media-src", "connect-src", "frame-src"] {
            assert!(
                !directive(other).iter().any(|s| s.contains(images::SCHEME)),
                "{other}"
            );
        }
    }
}
