//! Lumen desktop (ADR 0010): the web UI in a native window, either served by
//! a built-in Lumen server (local mode) or by a Lumen server elsewhere
//! (remote mode), plus what a browser can't do: tray, badge, menu,
//! notifications, deep links, launch at login and updates.
//!
//! The same library is the iPhone app (ADR 0011): remote mode only, with
//! the badge, notifications, `lumen://` / `feed:` links and Safari for
//! outside links. The built-in server, tray, menu, launch at login, window
//! state and the updater are desktop-only.

mod config;
mod links;
#[cfg(desktop)]
mod local;
#[cfg(desktop)]
mod menu;

use std::sync::Mutex;

use serde::Serialize;
#[cfg(desktop)]
use tauri::RunEvent;
#[cfg(desktop)]
use tauri::WindowEvent;
#[cfg(desktop)]
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{
    AppHandle, Manager, WebviewUrl, WebviewWindow, WebviewWindowBuilder, ipc::CapabilityBuilder,
};
#[cfg(desktop)]
use tauri_plugin_autostart::ManagerExt as _;
use tauri_plugin_notification::NotificationExt as _;
use tauri_plugin_opener::OpenerExt as _;

#[cfg(desktop)]
use crate::local::LocalServer;
use crate::{
    config::{DesktopConfig, Mode},
    links::DeepLink,
};

/// Which shell this is, for the pages (`desktop`, `ios` or `android`).
const PLATFORM: &str = if cfg!(target_os = "ios") {
    "ios"
} else if cfg!(target_os = "android") {
    "android"
} else {
    "desktop"
};

/// The updater's public key, compiled in by release builds. Without it
/// there is no updater (ADR 0010: wired now, keys later).
const UPDATER_PUBKEY: Option<&str> = option_env!("LUMEN_UPDATER_PUBKEY");

fn updater_enabled() -> bool {
    cfg!(desktop) && UPDATER_PUBKEY.is_some_and(|k| !k.is_empty())
}

pub const MAIN: &str = "main";

/// Shell state shared by commands and event handlers.
pub struct Shell {
    config: Mutex<DesktopConfig>,
    #[cfg(desktop)]
    local: tokio::sync::Mutex<Option<LocalServer>>,
    /// Origins the main window may show; anything else opens in the browser.
    allowed: Mutex<Vec<String>>,
    /// A deep link that arrived before the page was ready.
    pending_link: Mutex<Option<DeepLink>>,
    /// An update found by `check_update`, kept for `install_update`.
    #[cfg(desktop)]
    update: Mutex<Option<tauri_plugin_updater::Update>>,
    unread: Mutex<u32>,
}

fn shell(app: &AppHandle) -> &Shell {
    app.state::<Shell>().inner()
}

fn main_window(app: &AppHandle) -> Option<WebviewWindow> {
    app.get_webview_window(MAIN)
}

/// Bring the main window to the front.
pub fn show_main(app: &AppHandle) {
    #[cfg(desktop)]
    if let Some(w) = main_window(app) {
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
    }
    #[cfg(mobile)]
    let _ = app;
}

/// The bundled connection page.
fn connect_url() -> url::Url {
    let base = if cfg!(windows) {
        "http://tauri.localhost/"
    } else {
        "tauri://localhost/"
    };
    url::Url::parse(base).expect("static URL")
}

fn origin_of(u: &url::Url) -> String {
    u.origin().ascii_serialization()
}

/// Run a page command (an id from the web app's command registry).
pub fn page_command(app: &AppHandle, id: &str) {
    if let Some(w) = main_window(app) {
        let js = format!(
            "window.dispatchEvent(new CustomEvent('lumen-command', {{ detail: {} }}))",
            serde_json::to_string(id).unwrap_or_default()
        );
        let _ = w.eval(js);
    }
}

/// Hand a deep link to the page (or keep it until the page asks).
pub fn deliver_link(app: &AppHandle, link: DeepLink) {
    show_main(app);
    let on_lumen_page = main_window(app)
        .and_then(|w| w.url().ok())
        .is_some_and(|u| {
            u.scheme().starts_with("http") && origin_of(&u) != origin_of(&connect_url())
        });
    match main_window(app).filter(|_| on_lumen_page) {
        Some(w) => {
            let js = format!(
                "window.dispatchEvent(new CustomEvent('lumen-deeplink', {{ detail: {} }}))",
                serde_json::to_string(&link).unwrap_or_default()
            );
            let _ = w.eval(js);
        }
        None => *shell(app).pending_link.lock().unwrap() = Some(link),
    }
}

/// Where the window should go for the current mode, starting the local
/// server when needed. Also records the origin as allowed and, in remote
/// mode, lets that origin use the bridge.
async fn target_url(app: &AppHandle) -> Result<url::Url, String> {
    let cfg = shell(app).config.lock().unwrap().clone();
    let url = match cfg.mode {
        None => return Ok(connect_url()),
        #[cfg(mobile)]
        Some(Mode::Local) => return Ok(connect_url()),
        #[cfg(desktop)]
        Some(Mode::Local) => {
            let mut local = shell(app).local.lock().await;
            if local.is_none() {
                let server = LocalServer::start(app, cfg.port)
                    .await
                    .map_err(|e| format!("couldn't start Lumen: {e:#}"))?;
                if cfg.port != Some(server.port) {
                    let mut c = shell(app).config.lock().unwrap();
                    c.port = Some(server.port);
                    c.save(app);
                }
                *local = Some(server);
            }
            let port = local.as_ref().expect("started above").port;
            url::Url::parse(&format!("http://127.0.0.1:{port}/")).expect("valid URL")
        }
        Some(Mode::Remote) => {
            let raw = cfg.server_url.clone().unwrap_or_default();
            let u = config::normalize_server_url(&raw)?;
            let pattern = format!("{}/*", origin_of(&u));
            let cap = CapabilityBuilder::new("remote-server")
                .remote(pattern)
                .window(MAIN)
                .local(false)
                .permission("allow-desktop-info")
                .permission("allow-set-unread")
                .permission("allow-notify")
                .permission("allow-open-external")
                .permission("allow-set-desktop-pref")
                .permission("allow-switch-server")
                .permission("allow-check-update")
                .permission("allow-install-update")
                .permission("allow-open-auth-window");
            if let Err(e) = app.add_capability(cap) {
                tracing::warn!(error = %e, "couldn't grant the server page access to the app");
            }
            u
        }
    };
    let mut allowed = shell(app).allowed.lock().unwrap();
    let o = origin_of(&url);
    if !allowed.contains(&o) {
        allowed.push(o);
    }
    Ok(url)
}

// ── Commands the pages call ─────────────────────────────────────────────────

#[derive(Serialize)]
struct DesktopInfo {
    version: &'static str,
    platform: &'static str,
    mode: Option<Mode>,
    server_url: Option<String>,
    close_to_tray: bool,
    launch_at_login: bool,
    updater: bool,
    pending_link: Option<DeepLink>,
}

#[tauri::command]
fn desktop_info(app: AppHandle) -> DesktopInfo {
    let s = shell(&app);
    let cfg = s.config.lock().unwrap().clone();
    DesktopInfo {
        version: env!("CARGO_PKG_VERSION"),
        platform: PLATFORM,
        mode: cfg.mode,
        server_url: cfg.server_url,
        close_to_tray: cfg.close_to_tray,
        #[cfg(desktop)]
        launch_at_login: app.autolaunch().is_enabled().unwrap_or(false),
        #[cfg(mobile)]
        launch_at_login: false,
        updater: updater_enabled(),
        pending_link: s.pending_link.lock().unwrap().take(),
    }
}

#[tauri::command]
async fn choose_mode(app: AppHandle, mode: Mode, url: Option<String>) -> Result<(), String> {
    if cfg!(mobile) && mode == Mode::Local {
        return Err("On a phone, Lumen connects to your Lumen server.".into());
    }
    if mode == Mode::Remote {
        let u = config::normalize_server_url(url.as_deref().unwrap_or(""))?;
        config::check_server(&u).await?;
        shell(&app).config.lock().unwrap().server_url = Some(u.to_string());
    }
    {
        let mut c = shell(&app).config.lock().unwrap();
        c.mode = Some(mode);
        c.save(&app);
    }
    let target = target_url(&app).await?;
    if let Some(w) = main_window(&app) {
        w.navigate(target).map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[tauri::command]
fn set_unread(app: AppHandle, count: u32) {
    *shell(&app).unread.lock().unwrap() = count;
    #[cfg(desktop)]
    if let Some(tray) = app.tray_by_id("main") {
        let tip = match count {
            0 => "Lumen".to_string(),
            n => format!("Lumen · {n} unread"),
        };
        let _ = tray.set_tooltip(Some(tip));
    }
    #[cfg(desktop)]
    if let Some(w) = main_window(&app) {
        // Not supported on Windows; ignore.
        let _ = w.set_badge_count((count > 0).then_some(count as i64));
    }
    #[cfg(target_os = "ios")]
    ios_badge(count);
}

/// The app-icon badge on iPhone. iOS shows it only once the user has allowed
/// badges, so the first non-zero count asks (with alerts, which notifications
/// need too); after that the system remembers the answer.
#[cfg(target_os = "ios")]
fn ios_badge(count: u32) {
    use objc2_user_notifications::{UNAuthorizationOptions, UNUserNotificationCenter};
    static ASKED: std::sync::Once = std::sync::Once::new();
    let center = UNUserNotificationCenter::currentNotificationCenter();
    if count > 0 {
        ASKED.call_once(|| {
            let done = block2::RcBlock::new(|_ok, _err| {});
            center.requestAuthorizationWithOptions_completionHandler(
                UNAuthorizationOptions::Badge | UNAuthorizationOptions::Alert,
                &done,
            );
        });
    }
    center.setBadgeCount_withCompletionHandler(count.min(i32::MAX as u32) as isize, None);
}

#[tauri::command]
fn notify(app: AppHandle, title: String, body: Option<String>) -> Result<(), String> {
    let mut n = app
        .notification()
        .builder()
        .title(title.chars().take(200).collect::<String>());
    if let Some(b) = body {
        n = n.body(b.chars().take(500).collect::<String>());
    }
    n.show().map_err(|e| e.to_string())
}

/// Open a web or mail link in the default app. Nothing else (no files or
/// custom schemes) is accepted from a page.
pub fn open_external_url(app: &AppHandle, raw: &str) -> Result<(), String> {
    let u = url::Url::parse(raw).map_err(|_| "not a valid link".to_string())?;
    if !matches!(u.scheme(), "http" | "https" | "mailto") {
        return Err("only web and mail links can be opened".into());
    }
    app.opener()
        .open_url(u.as_str(), None::<&str>)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn open_external(app: AppHandle, url: String) -> Result<(), String> {
    open_external_url(&app, &url)
}

/// A sign-in page (MCP OAuth) in a Lumen window, so the callback arrives
/// with this app's session. The window has no access to the bridge (the
/// capabilities only name the main window) and closes from the menu or
/// its close button.
#[tauri::command]
fn open_auth_window(app: AppHandle, url: String) -> Result<(), String> {
    let u = url::Url::parse(&url).map_err(|_| "not a valid link".to_string())?;
    if !matches!(u.scheme(), "http" | "https") {
        return Err("only web pages can be opened".into());
    }
    // iOS has one window: sign in in Safari instead.
    if cfg!(mobile) {
        return open_external_url(&app, u.as_str());
    }
    if let Some(w) = app.get_webview_window("auth") {
        let _ = w.close();
    }
    WebviewWindowBuilder::new(&app, "auth", WebviewUrl::External(u))
        .title("Sign in")
        .inner_size(520.0, 720.0)
        .build()
        .map(|_| ())
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn set_desktop_pref(app: AppHandle, key: String, value: bool) -> Result<(), String> {
    #[cfg(mobile)]
    {
        let _ = (app, value);
        Err(format!("{key} is a desktop setting"))
    }
    #[cfg(desktop)]
    match key.as_str() {
        "close_to_tray" => {
            let mut c = shell(&app).config.lock().unwrap();
            c.close_to_tray = value;
            c.save(&app);
            Ok(())
        }
        "launch_at_login" => {
            let a = app.autolaunch();
            if value { a.enable() } else { a.disable() }.map_err(|e| e.to_string())
        }
        _ => Err(format!("unknown setting {key}")),
    }
}

#[tauri::command]
fn switch_server(app: AppHandle) -> Result<(), String> {
    if let Some(w) = main_window(&app) {
        w.navigate(connect_url()).map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[derive(Serialize)]
struct UpdateInfo {
    version: String,
    notes: Option<String>,
}

#[tauri::command]
async fn check_update(app: AppHandle) -> Result<Option<UpdateInfo>, String> {
    if !updater_enabled() {
        return Err("this build of Lumen can't update itself".into());
    }
    check_update_desktop(app).await
}

#[cfg(mobile)]
async fn check_update_desktop(_app: AppHandle) -> Result<Option<UpdateInfo>, String> {
    Err("updates come through the App Store or TestFlight".into())
}

#[cfg(desktop)]
async fn check_update_desktop(app: AppHandle) -> Result<Option<UpdateInfo>, String> {
    use tauri_plugin_updater::UpdaterExt as _;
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

#[cfg(mobile)]
#[tauri::command]
async fn install_update(_app: AppHandle) -> Result<(), String> {
    Err("updates come through the App Store or TestFlight".into())
}

#[cfg(desktop)]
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

/// Check for an update in the background and tell the page about it.
#[cfg(desktop)]
fn check_update_in_background(app: &AppHandle) {
    if !updater_enabled() {
        return;
    }
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_secs(20)).await;
        if let Ok(Some(u)) = check_update(app.clone()).await {
            tracing::info!(version = %u.version, "an update is available");
            page_command(&app, "desktop.update_ready");
        }
    });
}

// ── App ─────────────────────────────────────────────────────────────────────

fn build_window(app: &AppHandle, url: url::Url) -> tauri::Result<WebviewWindow> {
    let nav_app = app.clone();
    let popup_app = app.clone();
    let builder = WebviewWindowBuilder::new(app, MAIN, WebviewUrl::External(url));
    // A phone's window is the screen: a size here would make the web view
    // wider than the display.
    #[cfg(desktop)]
    let builder = builder
        .title("Lumen")
        .inner_size(1280.0, 820.0)
        .min_inner_size(720.0, 480.0);
    builder
        .on_navigation(move |u| {
            let o = origin_of(u);
            let ok = u.scheme() == "about"
                || o == origin_of(&connect_url())
                || shell(&nav_app).allowed.lock().unwrap().contains(&o);
            if !ok {
                let _ = open_external_url(&nav_app, u.as_str());
            }
            ok
        })
        // Downloads (backups, images, attachments) go to the Downloads
        // folder under a safe, unique name.
        .on_download(|webview, event| {
            if let tauri::webview::DownloadEvent::Requested { url, destination } = event {
                let dir = webview.app_handle().path().download_dir().ok();
                let name = destination
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .filter(|n| !n.is_empty())
                    .or_else(|| {
                        url.path_segments()
                            .and_then(|mut s| s.next_back().map(String::from))
                    })
                    .unwrap_or_else(|| "download".into());
                let safe: String = name
                    .chars()
                    .map(|c| {
                        if c.is_alphanumeric() || "._- ".contains(c) {
                            c
                        } else {
                            '_'
                        }
                    })
                    .collect();
                let safe = safe.trim_start_matches('.').to_string();
                if let Some(dir) = dir {
                    let mut path = dir.join(if safe.is_empty() {
                        "download".into()
                    } else {
                        safe.clone()
                    });
                    let mut n = 1;
                    while path.exists() {
                        path = dir.join(format!("{n}-{safe}"));
                        n += 1;
                    }
                    *destination = path;
                }
            }
            true
        })
        // Links with target=_blank: the default browser.
        .on_new_window(move |u, _| {
            let _ = open_external_url(&popup_app, u.as_str());
            tauri::webview::NewWindowResponse::Deny
        })
        .build()
}

#[cfg(desktop)]
fn build_tray(app: &AppHandle) -> tauri::Result<()> {
    use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
    let menu = Menu::with_items(
        app,
        &[
            &MenuItem::with_id(app, "tray:open", "Open Lumen", true, None::<&str>)?,
            &MenuItem::with_id(
                app,
                "cmd:app.refresh_all",
                "Refresh all feeds",
                true,
                None::<&str>,
            )?,
            &PredefinedMenuItem::separator(app)?,
            &MenuItem::with_id(app, "tray:quit", "Quit Lumen", true, None::<&str>)?,
        ],
    )?;
    let mut tray = TrayIconBuilder::with_id("main")
        .tooltip("Lumen")
        .menu(&menu)
        .show_menu_on_left_click(false)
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

/// Start the app: `main` on desktop, the app delegate's entry on iOS.
#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "info,sqlx=warn,tower_http=warn".into()),
        )
        .init();

    let builder = tauri::Builder::default();
    #[cfg(desktop)]
    let builder = {
        let mut b = builder
            // First, so a second launch (or a deep link) goes to this instance.
            .plugin(tauri_plugin_single_instance::init(|app, _argv, _cwd| {
                show_main(app);
            }))
            .plugin(tauri_plugin_window_state::Builder::default().build())
            .plugin(
                tauri_plugin_autostart::Builder::new()
                    .args(["--hidden"])
                    .build(),
            );
        if let Some(key) = UPDATER_PUBKEY.filter(|k| !k.is_empty()) {
            b = b.plugin(tauri_plugin_updater::Builder::new().pubkey(key).build());
        }
        b
    };
    let builder = builder
        .plugin(tauri_plugin_deep_link::init())
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_opener::init());

    let builder = builder
        .invoke_handler(tauri::generate_handler![
            desktop_info,
            choose_mode,
            set_unread,
            notify,
            open_external,
            set_desktop_pref,
            switch_server,
            check_update,
            install_update,
            open_auth_window,
        ])
        .setup(|app| {
            let handle = app.handle().clone();
            app.manage(Shell {
                config: Mutex::new(DesktopConfig::load(&handle)),
                #[cfg(desktop)]
                local: tokio::sync::Mutex::new(None),
                allowed: Mutex::new(vec![]),
                pending_link: Mutex::new(None),
                #[cfg(desktop)]
                update: Mutex::new(None),
                unread: Mutex::new(0),
            });
            #[cfg(desktop)]
            {
                menu::install(&handle)?;
                build_tray(&handle)?;
            }

            let url = match tauri::async_runtime::block_on(target_url(&handle)) {
                Ok(u) => u,
                Err(e) => {
                    tracing::error!(error = %e, "falling back to the connection page");
                    connect_url()
                }
            };
            let _window = build_window(&handle, url)?;
            // Launched at login: stay in the tray.
            #[cfg(desktop)]
            if std::env::args().any(|a| a == "--hidden") {
                let _ = _window.hide();
            }

            links::install(&handle);
            #[cfg(desktop)]
            check_update_in_background(&handle);
            Ok(())
        });
    #[cfg(desktop)]
    let builder = builder
        .on_menu_event(|app, event| menu::handle(app, event.id().as_ref()))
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
        });
    let app = builder
        .build(tauri::generate_context!())
        .expect("error while building the Lumen desktop app");

    #[cfg(mobile)]
    app.run(|_, _| {});
    #[cfg(desktop)]
    app.run(|app, event| match event {
        #[cfg(target_os = "macos")]
        RunEvent::Reopen { .. } => show_main(app),
        RunEvent::Exit => {
            // Stop the built-in server cleanly (finishes in-flight writes).
            if let Some(state) = app.try_state::<Shell>()
                && let Some(local) = tauri::async_runtime::block_on(state.local.lock()).take()
            {
                local.stop();
            }
        }
        _ => {}
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pages_learn_which_shell_this_is() {
        // The connection page and Settings hide local mode, the login item,
        // the tray and the updater unless this says "desktop".
        assert_eq!(PLATFORM, "desktop");
        let info = serde_json::to_value(DesktopInfo {
            version: "1",
            platform: PLATFORM,
            mode: None,
            server_url: None,
            close_to_tray: false,
            launch_at_login: false,
            updater: false,
            pending_link: None,
        })
        .unwrap();
        assert_eq!(info["platform"], "desktop");
    }
}
