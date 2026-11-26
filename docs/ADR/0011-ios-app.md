# ADR 0011: iPhone app (Tauri 2 iOS)

- Status: superseded by [ADR 0014](0014-rebuild-architecture.md) (rebuild architecture)
- Date: 2026-11-25
- Changes: PARITY's "no native mobile app in scope" (Native mobile apps row)

## Decision

The owner asked for an iPhone app and chose Tauri 2's iOS support over a PWA-only approach. It is now in scope, after M6.

- **Same code as the desktop app.** `crates/desktop` becomes a library with a desktop `main` and a mobile entry point (`#[tauri::mobile_entry_point]`); the iOS project lives in `crates/desktop/gen/apple`.
- **Remote mode only.** The phone connects to a Lumen server (address, then the server's own sign-in, as in ADR 0010). Running the server on the phone is out of scope.
- **What the shell adds on iOS:** native notifications, `lumen://` and `feed:` links, opening external links in Safari, and the unread badge on the app icon. Tray, menu, close to tray, launch at login and the updater are desktop-only (iOS updates come through TestFlight or the App Store).
- **Web UI:** the existing responsive UI, with fixes for small screens and safe areas where needed.

## Consequences

- Building needs a Mac with Xcode and the Rust iOS targets (`aarch64-apple-ios`, `aarch64-apple-ios-sim`); distribution needs an Apple Developer account.
- CI gets a simulator build job; signed TestFlight builds come later, once signing credentials exist.

## Implementation (2026-11-26)

M7 left the iPhone for later; the owner then asked for it, and it was built as decided above.

- **One crate, two entry points.** `crates/desktop/src/lib.rs` holds the app (`lumen_desktop_lib::run`, the iOS entry point via `#[tauri::mobile_entry_point]`); `src/main.rs` is the desktop binary. The built-in server (`lumen-server`), window state, launch at login, single instance and the updater are desktop-only dependencies, so none of them is compiled for iOS. The tray, menu and window sizing are `#[cfg(desktop)]`. On iOS, a window size isn't ignored: it made the web view 1280 points wide, so the page sat off screen.
- **Same commands, same permissions.** Every command exists on both platforms, so the server page's capability doesn't change. On iOS `choose_mode` refuses local mode, `set_desktop_pref` and the updater commands explain that they're desktop-only, `open_auth_window` opens Safari (one window), and `desktop_info` reports `platform: "ios"`. The connection page then shows only the server address, and Settings › General shows an "iPhone app" section without the login item, tray and updater.
- **Badge.** Tauri offers the icon badge only on desktop, so iOS uses `UNUserNotificationCenter.setBadgeCount` through `objc2-user-notifications` (already in the dependency tree). The first non-zero count asks for badge and alert permission; hence the iOS 16 minimum.
- **Links.** `lumen://` and `feed:` come from `plugins.deep-link.mobile` in `tauri.ios.conf.json`. iOS has no second window for `target=_blank`, and Tauri's new-window handler doesn't fire there, so inside the app shell the web UI sends clicks on outside links (and "Open in browser") to the shell's `open_external`, which opens Safari. Desktop already sent them to the default browser, so its behaviour doesn't change.
- **Networking.** `Info.ios.plist` sets `NSAllowsLocalNetworking`: servers on the local network may use plain http; internet servers need https (App Transport Security). The SSRF guard is a server-side matter and is unchanged.
- **Touch fixes in the web UI**, which also help mobile browsers: safe-area padding (notch, home indicator); 16 px text fields on touch screens, since iOS zooms into smaller ones; hover-revealed buttons only where there is real hover, because on iOS such a `:hover` costs the first tap; and a sideways-scrolling reader toolbar on phones.
- **Project files.** `cargo tauri ios init` generated `crates/desktop/gen/apple` (XcodeGen + CocoaPods; no pods are used). It is committed without `build/` and `Externals/`. App icons come from `icons/icon.png`, flattened onto the paper colour because iOS icons must be opaque.
- **CI.** An `ios` job lints the crate for `aarch64-apple-ios-sim` and makes an unsigned simulator build.

### Not done yet

- Signed device builds, TestFlight and the App Store need an Apple Developer team (`bundle > iOS > developmentTeam` or `APPLE_DEVELOPMENT_TEAM`).
- No push notifications while the app is closed (APNs needs a developer account and a relay); ntfy, Gotify and Telegram cover that.
- In a debug build on the simulator, the first page takes a few seconds to appear after launch (white screen). Release builds on a phone haven't been measured.
- With the layout on the right (the default), the reader toolbar is mirrored on phones too, so the back button sits at the right edge.

