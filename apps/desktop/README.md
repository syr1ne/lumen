# Lumen desktop

A thin Tauri 2 shell for Windows, macOS and Linux around the web client
(`apps/web`). It needs a Lumen server; there is no offline-only or embedded
mode.

## How it works

- **The UI is bundled** (`apps/web/dist`). The window never loads a remote
  page: any other address opens in the system browser. Only iframes from
  the embed hosts in the CSP's `frame-src` (video players and the like)
  load inside it.
- **Rust owns the connection.**
  - **Server address:** the person picks it on first run. It's saved in
    `shell.json` in the app's config folder.
  - **Signing in:** sign-in and sign-up get a `device_name` added. The device
    token in the reply goes to the OS keychain (one entry per server) and is
    blanked before the page sees the reply.
  - **API calls:** the page calls one command, `api_request`. Only `/api/v1/…`
    paths and content headers pass, and Rust adds the token.
  - **Signing out:** signing out, or a 401 `unauthorized` because the token
    was revoked elsewhere, removes the token and sends the page to sign-in.
- **Rust holds the live event stream** and re-emits each event to the page
  (`lumen://event`). It recounts unread entries after each burst, so the
  tray tooltip and the Dock or taskbar badge stay right with the window
  closed.
- **Tray:** open and quit, in the app's language (the page sends the labels).
  Closing the window keeps Lumen in the tray; this can be turned off in
  Settings › Desktop app.
- **Deep links:** `feed:` and `lumen://subscribe?url=…` open the add-feed
  dialog, and `lumen://entry/<id>` opens an entry. One instance runs at a
  time.
- **Start at login:** off by default; a toggle in Settings.
- **Window size and position** are remembered.
- **Auto-update:** signed, through GitHub Releases. Only builds that have
  the updater's public key compiled in (`LUMEN_UPDATER_PUBKEY`) contain it.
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
