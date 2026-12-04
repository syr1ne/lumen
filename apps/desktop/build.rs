fn main() {
    // Declaring the app's commands makes Tauri require a permission for each;
    // capabilities/default.json grants them to the main window only.
    tauri_build::try_build(tauri_build::Attributes::new().app_manifest(
        tauri_build::AppManifest::new().commands(&[
            "desktop_state",
            "connect_server",
            "disconnect_server",
            "api_request",
            "set_close_to_tray",
            "set_start_at_login",
            "set_tray_labels",
            "take_deep_links",
            "export_opml",
            "check_update",
            "install_update",
            "set_dock_badge",
            "set_notifications",
            "set_menu_labels",
            "save_export",
            "save_image",
            "export_data",
        ]),
    ))
    .expect("tauri build configuration");
}
