# Lumen desktop

A thin Tauri 2 shell for Windows, macOS and Linux around the web client
(`apps/web`). It needs a Lumen server; there is no offline-only or embedded
mode.

## How it works

- **The UI is bundled** (`apps/web/dist`). The window never loads a remote
  page: any other address opens in the system browser. Only iframes from
  the embed hosts in the CSP's `frame-src` (video players and the like)
  load inside it. On Windows the navigation handler sees only the window's
  own page, so an embed host can't replace it there; on macOS and Linux it
  also sees the frames' loads without saying which is which (`main.rs`,
  `FRAMES_REACH_NAVIGATION`), so embed hosts pass and the iframe sandbox
  keeps frames from navigating the window.
- **Rust owns the connection.**
  - **Server address:** the person picks it on first run. It's saved in
    `shell.json` in the app's config folder. It must be `https://`; plain
    `http://` only reaches a server on this computer (`localhost`,
    `127.0.0.0/8`, `::1`), since the token and the password travel with
    the requests. A server on the LAN needs TLS too (a reverse proxy). An
    `http://` address to another computer saved by an older version isn't
    used: nothing is sent there, its keychain entries are left alone, and
    the page asks for a new address (`refused_server` in `desktop_state`).
  - **Signing in:** sign-in and sign-up get a `device_name` added. The device
    token in the reply goes to the OS keychain (one entry per server) and is
    blanked before the page sees the reply.
  - **API calls:** the page calls one command, `api_request`. Only `/api/v1/…`
    paths and content headers pass, and Rust adds the token.
  - **Signing out:** signing out, or a 401 `unauthorized` because the token
    was revoked elsewhere, removes the token and sends the page to sign-in.
- **Pictures through the server** (`src/images.rs`): `<img>` loads carry
  no token, so grid thumbnails, "Load images through my server" and the
  retry for pictures a host won't show on other sites use the shell's
  `lumen-image:` scheme (`lumen-image://localhost/?url=…&w=…`,
  `http://lumen-image.localhost/…` on Windows). Only `url` (http or https,
  at most 2048 characters) and `w` (digits) are read; Rust rebuilds the
  query for `GET /api/v1/proxy/image` on the configured server, adds the
  token and passes back `image/*` answers (not SVG) with their status and
  `Cache-Control`, at most eight requests at a time. Signed out: 401; the
  server unreachable: 502. A 401 from the server doesn't sign out (that's
  `api_request`'s call). Each address also carries `k`, a key made at
  launch and given to the bundled page only (`desktop_state`); without it
  the answer is 403, so a page framed inside the app (an embed) can't use
  the proxy. The request itself can't tell them apart: both come from the
  main web view, and `<img>` loads carry no `Origin`.
- **Rust holds the live event stream** and re-emits each event to the page
  (`lumen://event`). It recounts unread entries after each burst, so the
  tray tooltip and the Dock or taskbar badge stay right with the window
  closed. A stream silent for 80 seconds (the server sends a keep-alive
  every 25) is opened again, so it recovers after the computer sleeps.
- **Notifications:** a rule's "notify me" (`notify` event) shows a system
  notification while the window is hidden or in the background (at most
  four a minute); clicking it opens the entry. Off switch in Settings ›
  Desktop app, next to the one for the Dock or taskbar badge.
- **App menu** (`src/menu.rs`): the macOS menu bar, a window menu on
  Windows and Linux (without the editing items, which the web view
  handles). Most items emit `lumen://command` with a command id from the
  web command registry and the page runs it; Reload, Always on Top, Check
  for Updates…, the website and Quit are the shell's. Its texts come from
  the page (`set_menu_labels`, the locales' `shell.*` keys).
- **Tray:** the unread count, open, "Refresh all feeds" (`POST
  /api/v1/refresh` with the shell's own connection, so it works with the
  window closed) and quit, in the app's language (the page sends the
  labels). Closing the window keeps Lumen in the tray; this can be turned
  off in Settings › Desktop app.
- **Saving files:** OPML exports (`export_opml`), the account's data
  (`export_data`: streamed from `GET /api/v1/account/export` straight to
  the file, at most 1 GB, since it can outgrow what `api_request` passes
  to the page) and files the page makes (rules, quote cards:
  `save_export`, raw bytes) go to Downloads under a cleaned-up name, never
  over an existing file or through a symlink, and only as json, opml, xml,
  png, txt, csv or md.
- **Deep links:** `feed:` and `lumen://subscribe?url=…` open the add-feed
  dialog, and `lumen://entry/<id>` opens an entry. One instance runs at a
  time.
- **Start at login:** off by default; a toggle in Settings. A login launch
  passes `--hidden` and stays in the tray.
- **Window size and position** are remembered.
- **Auto-update:** signed, through GitHub Releases. Only builds that have
  the updater's public key compiled in (`LUMEN_UPDATER_PUBKEY`) contain it.
  They check 20 seconds after start when the last check is a day old, then
  daily (`src/updates.rs`); a new version shows a "Restart to update"
  toast, and nothing installs without that click.
- **CSP:** like the web app's, media may load over plain `http:` (podcast
  enclosures on old hosts); pictures stay `https:`, plus the shell's
  `lumen-image:` scheme (`http://lumen-image.localhost` on Windows), which
  also carries plain-`http:` pictures.
- **YouTube through the server:** YouTube's player won't start without a
  `Referer` ("Error 153") and a `tauri://` page sends none. So the page
  frames the server's `/embed/youtube/<id>` (apps/server README), which
  frames the player. When the bundled page loads, the shell adds the
  configured server's exact origin (`scheme://host[:port]`) to the CSP's
  `frame-src` (`on_web_resource_request`); nothing else changes, and
  without a server nothing is added. The navigation handler lets frames
  load only that origin's `/embed/youtube/` pages. Connecting to a server
  reloads the page so the CSP names it. A server at an IPv6 literal
  can't be named in a CSP, so YouTube doesn't play there.
- **Videos start by themselves in Low Power Mode (macOS)** (`src/webkit.rs`):
  WebKit then refuses `play()` on any video not started by a click in its
  own frame, so the players the page frames (YouTube two frames down)
  never autoplayed, while Chrome has no such rule. The shell turns on
  WebKit's `MediaUserGestureInheritsFromDocument`: once the person has
  clicked or typed in the window, a frame's `play()` counts as theirs.
  It is the one place with `unsafe` code (an Objective-C call, each
  private selector checked first).
- **Capabilities:** `capabilities/default.json` grants the window only
  `core:event:allow-listen`/`allow-unlisten` and the shell's own commands;
  a test checks the exact list. The CSP allows no
  network access except the IPC bridge.

## Develop

```bash
# A server to talk to (see apps/server/README.md), then:
cargo install tauri-cli --version "^2" --locked
cd apps/desktop
cargo tauri dev        # runs `pnpm dev` in apps/web and opens the window
cargo test             # needs apps/web/dist (pnpm build) or a stub index.html
```

`RUST_LOG=lumen_desktop=debug` logs every `api_request`, the event stream and
unread counts.

## Release

There is no hosted CI (the repository is private on GitHub's free plan), so
releases are built by hand on each platform:

1. Run `scripts/check.sh all` from the repository root.
2. Set `version` in `tauri.conf.json`, then on each OS run
   `cargo tauri build` in `apps/desktop` (it builds the web client first).
   macOS: build on Apple silicon and Intel, or pass
   `--target universal-apple-darwin`.
3. For signed updates, export `TAURI_SIGNING_PRIVATE_KEY` and
   `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` and build with `LUMEN_UPDATER_PUBKEY`
   set; for macOS signing and notarisation, the `APPLE_*` variables.
4. Publish: `gh release create desktop-vX.Y.Z <bundles> latest.json --draft`
   (the updater reads `latest.json` from the latest release).
