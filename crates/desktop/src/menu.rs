//! The native menu. Lumen items run the web app's commands (by id).

use tauri::{
    AppHandle, Manager,
    menu::{AboutMetadata, CheckMenuItem, Menu, MenuItem, PredefinedMenuItem, Submenu},
};

const REPO: &str = "https://github.com/S1ngularitarians/lumen";

pub fn install(app: &AppHandle) -> tauri::Result<()> {
    let item =
        |id: &str, label: &str, accel: Option<&str>| MenuItem::with_id(app, id, label, true, accel);
    let sep = || PredefinedMenuItem::separator(app);
    let about = AboutMetadata {
        name: Some("Lumen".into()),
        version: Some(env!("CARGO_PKG_VERSION").into()),
        website: Some(REPO.into()),
        ..Default::default()
    };

    let lumen = Submenu::with_items(
        app,
        "Lumen",
        true,
        &[
            &PredefinedMenuItem::about(app, Some("About Lumen"), Some(about))?,
            &sep()?,
            &item("cmd:app.settings", "Settings…", Some("CmdOrCtrl+,"))?,
            &item("cmd:app.account", "Account…", None)?,
            &item("switch_server", "Switch Server…", None)?,
            &item("cmd:desktop.check_updates", "Check for Updates…", None)?,
            &sep()?,
            #[cfg(target_os = "macos")]
            &PredefinedMenuItem::services(app, None)?,
            #[cfg(target_os = "macos")]
            &sep()?,
            &PredefinedMenuItem::hide(app, None)?,
            &PredefinedMenuItem::hide_others(app, None)?,
            &PredefinedMenuItem::show_all(app, None)?,
            &sep()?,
            &item("quit", "Quit Lumen", Some("CmdOrCtrl+Q"))?,
        ],
    )?;
    let file = Submenu::with_items(
        app,
        "File",
        true,
        &[
            &item("cmd:app.add", "Add Feed…", Some("CmdOrCtrl+N"))?,
            &item("cmd:app.discover", "Discover…", None)?,
            &item(
                "cmd:app.refresh_all",
                "Refresh All Feeds",
                Some("CmdOrCtrl+Shift+R"),
            )?,
            &sep()?,
            &item("cmd:app.data", "Import or Export OPML…", None)?,
            &sep()?,
            &PredefinedMenuItem::close_window(app, None)?,
        ],
    )?;
    let edit = Submenu::with_items(
        app,
        "Edit",
        true,
        &[
            &PredefinedMenuItem::undo(app, None)?,
            &PredefinedMenuItem::redo(app, None)?,
            &sep()?,
            &PredefinedMenuItem::cut(app, None)?,
            &PredefinedMenuItem::copy(app, None)?,
            &PredefinedMenuItem::paste(app, None)?,
            &PredefinedMenuItem::select_all(app, None)?,
            &sep()?,
            &item("cmd:app.palette", "Command Palette…", None)?,
        ],
    )?;
    let view = Submenu::with_items(
        app,
        "View",
        true,
        &[
            &item("reload", "Reload", Some("CmdOrCtrl+Alt+R"))?,
            &sep()?,
            &PredefinedMenuItem::fullscreen(app, None)?,
        ],
    )?;
    let window = Submenu::with_items(
        app,
        "Window",
        true,
        &[
            &PredefinedMenuItem::minimize(app, None)?,
            &PredefinedMenuItem::maximize(app, None)?,
            &sep()?,
            &CheckMenuItem::with_id(
                app,
                "always_on_top",
                "Always on Top",
                true,
                false,
                None::<&str>,
            )?,
        ],
    )?;
    let help = Submenu::with_items(
        app,
        "Help",
        true,
        &[
            &item("cmd:app.help", "Keyboard Shortcuts", None)?,
            &item("github", "Lumen on GitHub", None)?,
        ],
    )?;
    let menu = Menu::with_items(app, &[&lumen, &file, &edit, &view, &window, &help])?;
    app.set_menu(menu)?;
    Ok(())
}

pub fn handle(app: &AppHandle, id: &str) {
    match id {
        "tray:open" => crate::show_main(app),
        "tray:quit" | "quit" => app.exit(0),
        "switch_server" => {
            crate::show_main(app);
            if let Some(w) = app.get_webview_window(crate::MAIN) {
                let _ = w.navigate(crate::connect_url());
            }
        }
        "reload" => {
            if let Some(w) = app.get_webview_window(crate::MAIN) {
                let _ = w.eval("location.reload()");
            }
        }
        "always_on_top" => {
            let on = app
                .menu()
                .and_then(|m| m.get("always_on_top"))
                .and_then(|i| i.as_check_menuitem().and_then(|c| c.is_checked().ok()))
                .unwrap_or(false);
            if let Some(w) = app.get_webview_window(crate::MAIN) {
                let _ = w.set_always_on_top(on);
            }
        }
        "github" => {
            let _ = crate::open_external_url(app, REPO);
        }
        _ => {
            if let Some(cmd) = id.strip_prefix("cmd:") {
                crate::show_main(app);
                crate::page_command(app, cmd);
            }
        }
    }
}
