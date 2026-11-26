# ADR 0010: Desktop app (Tauri 2): local and remote modes

- Status: superseded by [ADR 0014](0014-rebuild-architecture.md) (rebuild architecture)
- Date: 2026-11-25

## Context

Milestone 6 adds the desktop app. The owner asked for a remote mode (use a Lumen server elsewhere, with sign-in; see ADR 0009) next to running everything on the computer, and for the updater to be wired with signing keys added later.

## Decision

`crates/desktop` is a Tauri 2 app (`lumen-desktop`). It shows the same web UI as the server; the shell adds what a browser can't do.

### Modes

On first launch a small bundled page asks how to use Lumen. The choice is kept in `desktop.json` in the app's config folder and can be changed from the menu (**Lumen › Switch server…**).

- **On this computer (local mode).** The shell runs the Lumen server in-process (`lumen-server` is now a library: the same router, CSP and background work) on `127.0.0.1`, with its data in the app's data folder and the web UI bundled as a resource. The port is kept stable between launches (first free of 47420… or any free port, remembered) so the page's origin, and with it per-device preferences in `localStorage`, stays the same. Sign-in works as on any server: the first launch creates the account.
- **A Lumen server (remote mode).** The window opens the server's own web UI at the address given (checked with `/api/health` first). Sign-in is the server's normal sign-in; the session cookie lives in the app's web view storage (30 days, extended while used). This replaces the earlier idea of storing an API token in the shell: the page and the cookie already do the job, and the shell never handles a password.

### What the shell adds

- **Tray** (Open, Refresh all, Quit) with the unread count in its tooltip; **dock/taskbar badge** with the unread count (macOS, Linux).
- **Close to tray** and **launch at login** (autostart plugin), set in Settings › General › Desktop.
- **Native menu** with the standard Edit/Window items and Lumen commands (Add feed, Refresh, Search, Settings…), sent to the page as command ids.
- **Native notifications** for rule notifications (WKWebView and WebView2 don't reliably support the Web Notifications API).
- **External links** open in the default browser.
- **Deep links:** `lumen://subscribe?url=…`, `lumen://entry/{id}` and `feed:` URLs, forwarded to an already running instance (single-instance plugin).
- **Window state** (size, position) is restored.
- **Updates** (updater plugin, GitHub Releases `latest.json`). The public key is compiled in from `LUMEN_UPDATER_PUBKEY`; builds without it have no updater and say so. The release workflow signs update bundles when the `TAURI_SIGNING_PRIVATE_KEY` secret exists.

### The bridge

The page calls a handful of shell commands (`desktop_info`, `set_unread`, `notify`, `open_external`, `set_desktop_pref`, `switch_server`, `check_update`, `install_update`) through Tauri's IPC; the shell sends commands and deep links to the page as DOM events (`lumen-command`, `lumen-deeplink`). In a normal browser none of this exists and the web app behaves as before.

IPC is granted to the bundled connection page, to the local server's origin, and, in remote mode, to the configured server's origin only (a capability added at runtime). The commands are deliberately harmless: no file system, shell or arbitrary process access; `open_external` only opens `http(s)` URLs.

## Consequences

- The server crate gained a library target; `lumen-server` behaves as before.
- Desktop builds need the web UI built first (`trunk build --release`); it is bundled from `crates/web/dist`.
- The desktop crate is a workspace member but not a default member, so `cargo build`/`cargo test` at the root don't need the platform web view libraries.
