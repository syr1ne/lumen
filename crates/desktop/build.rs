fn main() {
    // Commands the pages may call; each gets an `allow-…` permission that the
    // capabilities grant (see capabilities/ and the runtime remote capability).
    tauri_build::try_build(tauri_build::Attributes::new().app_manifest(
        tauri_build::AppManifest::new().commands(&[
            "desktop_info",
            "choose_mode",
            "set_unread",
            "notify",
            "open_external",
            "set_desktop_pref",
            "switch_server",
            "check_update",
            "install_update",
            "open_auth_window",
        ]),
    ))
    .expect("failed to run tauri-build");
}
