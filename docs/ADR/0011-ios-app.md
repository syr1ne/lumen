# ADR 0011: iPhone app (Tauri 2 iOS)

- Status: accepted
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
