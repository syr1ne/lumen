# Lumen

> **This is the `rebuild` branch.** Lumen is being rebuilt from a new layout
> (`apps/server`, `apps/web`, `apps/desktop`): PostgreSQL, a TypeScript +
> SolidJS web client, a thin Tauri desktop shell, and native mobile apps later.
> See [ADR 0014](docs/ADR/0014-rebuild-architecture.md), the
> [blueprint](docs/REBUILD-BLUEPRINT.md), [ARCHITECTURE](docs/ARCHITECTURE.md)
> and [FEATURES](docs/FEATURES.md).
>
> **Status:** Phases 1 to 4 are in place (views and media, search, rules,
> smart folders, lists and public sharing included). `apps/server` runs accounts,
> feeds, folders, entries, refresh, SSE and the OpenAPI contract (see
> [apps/server/README.md](apps/server/README.md)); `apps/web` is the core
> reader (sign-in, sidebar, timeline, reader, settings, OPML, shortcuts,
> command palette, three languages). Serve it from the server with
> `LUMEN_WEB_DIR=apps/web/dist`, or run `pnpm dev` in `apps/web` next to a
> local server. `apps/desktop` is the Tauri shell for Windows, macOS and
> Linux (see [apps/desktop/README.md](apps/desktop/README.md)). The rest of this README describes the
> legacy build (tag `legacy-v0`), whose code stays under `crates/` as a
> reference until it is ported.
>
> | Folder | Checks |
> |---|---|
> | `apps/server` | `cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test` (with `DATABASE_URL` pointing at a PostgreSQL server) |
> | `apps/web` | `pnpm install && pnpm check:api && pnpm typecheck && pnpm lint && pnpm test && pnpm check:locales && pnpm build && pnpm check:size`; end to end: [apps/web/e2e/README.md](apps/web/e2e/README.md) |
> | `apps/desktop` | same as the server (needs `apps/web/dist`: run `pnpm build` in `apps/web` first) |

A fast, self-hostable RSS and information reader written in Rust, for you or a small group. Sign in with email and password; every feature is included and nothing costs money.

> **Status: milestones 1–7 complete** (backend, reader UI, views and media, power features, AI, accounts and the desktop app, polish). Lumen has:
> - a three-pane reader with a nested, drag-and-drop folder tree, six views (Articles, Social, Pictures, Videos, Audio, Notifications), a zoomable lightbox, quick look and a podcast player with transcripts that follow along line by line; the sidebar sits on the right (or the left, in Settings › Appearance), and YouTube Shorts stay out of Videos unless you ask for them
> - automation rules (hide, star, mark read, rewrite, full text, notify, webhooks) that run on new or starred entries
> - lists (with optional public pages), smart folders, and inboxes fed by webhook or by a mailbox (IMAP), all in Settings › Collections
> - notifications to ntfy, Gotify, Telegram, webhooks and browser push
> - integrations: Readwise, Instapaper, wallabag, Readeck, linkding, Karakeep, Cubox, Obsidian, Notion, Outline, Zotero, Eagle, qBittorrent, Transmission, plus your own HTTP or URL-scheme ones
> - Discover: RSSHub routes with a parameter form and fallback instances, and turning any web page into a feed; pasting an X, Instagram, Threads, TikTok, Telegram, Bluesky, Reddit or Medium profile picks the right feed or RSSHub route
> - Spotlight highlighting, a feed manager, full-text search, OPML import/export, a ⌘K palette and vim-style shortcuts
> - AI with your own key or a local model (Anthropic, OpenAI, Gemini, OpenRouter, Ollama, any OpenAI-compatible server): summaries, bilingual translation, a chat that can search and read your feeds (plus MCP tools), AI shortcuts, scheduled AI reports, sorting by relevance, read aloud, transcripts for episodes without one, and search by meaning
> - highlights with notes on any passage
> - accounts: each person has their own library; admins add users; sessions and personal API tokens can be reviewed and revoked
> - a desktop app (macOS, Windows, Linux) that runs Lumen on your computer or connects to your server, with a tray, unread badge, native notifications and `lumen://` / `feed:` links, and the same app on iPhone (connects to your server; simulator builds for now)
> - the interface in English, 简体中文 and 日本語; accent colours, fonts and article typography, custom CSS, rebindable shortcuts, code colouring, a table of contents, print / PDF and quote cards
> - offline reading of recent lists and opened entries (the same cache makes the app appear instantly, then refresh), a welcome tour with starter feeds, admin backups, and the `lumen` command-line client
>
> See [docs/PARITY.md](docs/PARITY.md) for what's left.

## Quick start

### Docker

```bash
docker compose up -d
```

Then open http://localhost:8420 and create the first account: it becomes the admin, and it gets any library that was already there (from versions before accounts). Data lives in the `lumen-data` volume.

The image is a static binary on an empty distroless base: about 34 MB unpacked with the web UI, around 20 MiB of RAM at idle. It runs as a non-root user and has a built-in healthcheck.

To run your own RSSHub instance next to it:

```bash
RSSHUB_URL=http://rsshub:1200 docker compose --profile rsshub up -d
```

### From source

```bash
rustup target add wasm32-unknown-unknown
cargo install trunk --locked --version 0.21.14
(cd crates/web && npm ci && trunk build --release)    # the UI → crates/web/dist
cargo build --release -p lumen-server
./target/release/lumen-server                         # http://127.0.0.1:8420, data in ./data
```

### Desktop app

Download it from [GitHub Releases](https://github.com/S1ngularitarians/lumen/releases). On first launch it asks whether to run Lumen **on this computer** (your library stays local; nothing else to install) or to **connect to a Lumen server** (enter its address, then sign in as on the web). Switch later from **Lumen › Switch Server…**.

To build it yourself (after building the web UI as above):

```bash
cargo run -p lumen-desktop                           # development build
(cd crates/desktop && npx @tauri-apps/cli@2 build)   # installable bundle in target/release/bundle
```

On Linux you need the system web view first (`libwebkit2gtk-4.1-dev`, `libayatana-appindicator3-dev`, `librsvg2-dev`). See [ADR 0010](docs/ADR/0010-desktop.md) for how it works.

### iPhone app

The same app runs on iPhone ([ADR 0011](docs/ADR/0011-ios-app.md)): it connects to your Lumen server (enter its address, then sign in), shows the unread count on its icon, opens `lumen://` and `feed:` links and sends other links to Safari. There's no built-in server on the phone. It isn't on the App Store or TestFlight yet; to run it in the simulator you need a Mac with Xcode, the Rust iOS targets, XcodeGen and CocoaPods:

```bash
rustup target add aarch64-apple-ios aarch64-apple-ios-sim
brew install xcodegen cocoapods
cargo install tauri-cli --version "^2.9" --locked
cd crates/desktop
cargo tauri ios build --debug --target aarch64-sim   # unsigned simulator build in gen/apple/build/arm64-sim/Lumen.app
cargo tauri ios dev                                  # or build, install and launch on a simulator
```

A phone or TestFlight build needs an Apple Developer team (`bundle > iOS > developmentTeam` in `tauri.conf.json` or `APPLE_DEVELOPMENT_TEAM`). Servers on your local network (`.local` names, private addresses) may use plain `http://`; anything on the internet needs `https://`.

### UI development

```bash
scripts/dev-server.sh 8436      # API + built UI on :8436 with a throwaway data-dev/ folder
cd crates/web && trunk serve    # live-reloading UI on :8080; it proxies /api to a server on :8420
```

## Configuration

| Variable | Default | Meaning |
|---|---|---|
| `APP_BIND` | `127.0.0.1` | Address to listen on. The Docker image sets `0.0.0.0` inside the container, and compose publishes the port on `127.0.0.1` only. |
| `APP_PORT` | `8420` | Port. |
| `DATA_DIR` | `./data` (`/data` in Docker) | Holds `lumen.db` (SQLite in WAL mode), `secret.key` (encrypts stored tokens) and `cache/` (proxied images and generated speech, safe to delete) and, if you use Piper, `piper/` (downloaded voices). Back up `lumen.db` **and** `secret.key`: without the key, saved channel and integration tokens can't be decrypted and must be entered again. |
| `WEB_DIR` | `./crates/web/dist` (`/web` in Docker) | Built web UI. If it's missing, a status page is served. |
| `RSSHUB_URL` | `https://rsshub.app` | RSSHub instance for `rsshub://` routes. It only seeds the setting on first run; after that, change it in settings or with `PUT /api/settings/fetch`. |
| `BLOCK_PRIVATE_NETWORKS` | automatic | Lumen never connects to link-local or cloud metadata addresses (169.254.0.0/16, fe80::/10). Loopback and private networks are refused for feeds, images, webhooks, integrations, AI providers and mailboxes **once the server has more than one account**, so one user can't probe the server's own network. `true` always refuses them, `false` never does (a single-account server reaches LAN feeds, a local Ollama and so on either way). |
| `ALLOWED_PRIVATE_HOSTS` | (none) | Comma-separated host names that may still be on the private network when it's blocked, e.g. `ollama,rss.lan`. The RSSHub instances in Settings › Feeds are always allowed. |
| `TRUST_PROXY` | `false` | Set `true` behind a reverse proxy so sign-in throttling uses the client address the proxy adds to `X-Forwarded-For`, not the proxy's own. |
| `PIPER_PATH` | `piper` | The Piper program for on-device read aloud (server configuration only). |
| `RUST_LOG` | `info,sqlx=warn` | Log filter. |
| `LUMEN_SECRET_KEY` | (unset) | Base64 32-byte key used instead of `DATA_DIR/secret.key`, e.g. from a secrets manager. |
| `LUMEN_VAPID_SUBJECT` | `mailto:lumen@localhost` | Contact sent to browser push services with Web Push notifications. |

Notification channels (ntfy, Gotify, Telegram, webhooks, e-mail, browser push), integrations, AI providers, MCP servers and inbox mailboxes (IMAP) are configured in the app; their tokens and passwords are stored encrypted with that key and are never sent back to the browser. Mailboxes are checked every 5 minutes over TLS (plain IMAP only to localhost).

### AI

AI is off until you add a provider in **Settings → AI**. Lumen sends requests straight from the server to that provider with your key (stored encrypted, like other tokens); there's no Lumen service in between and no usage limit other than your provider's. Using a provider means the text of the entries you summarise, translate or chat about is sent to it; choose **Ollama** to keep everything on your machine. From Docker, reach an Ollama on the host at `http://host.docker.internal:11434/v1` (Docker Desktop) or the host's LAN address, not `localhost`.

- **Models per task:** chat (also shortcuts and scheduled tasks), summaries, translation and embeddings. A small, fast model works well for summaries and translation.
- **Read aloud** uses the browser's voices by default. It can use a provider's speech endpoint (`/audio/speech`) instead, or [Piper](https://github.com/rhasspy/piper) for offline voices: install the `piper` program on the machine running Lumen (it isn't in the Docker image) and download voices from Settings → AI; they're kept in `DATA_DIR/piper`.
- **Search by meaning** needs an embeddings model (for example Ollama's `nomic-embed-text`). New entries are indexed in the background.
- **Scheduled tasks** can send their reports to any notification channel, including e-mail through your own SMTP server.
- **Transcripts** for episodes without one need a transcription model (OpenAI's, or an OpenAI-compatible Whisper server); episodes up to 25 MB.
- **MCP servers** with an OAuth sign-in: save the server, then use **Sign in**. The sign-in returns to `/api/ai/mcp/oauth/callback` on the address you use for Lumen.

Images and media live under `GET/PUT /api/settings/media`:

- image size and blurhash probing
- whether the UI loads images through Lumen's proxy (`/api/proxy/image?url=…`), which hides your IP and referrer from image hosts and caches images on disk
- image cache size (default 256 MB, least-recently-used images are evicted)

Folders can set `settings.refresh_interval_secs`. Sub-folders and feeds inherit it unless they set their own.

Refresh behaviour lives under `GET/PUT /api/settings/fetch`:

- default, minimum and maximum interval
- global and per-host concurrency
- timeout
- user agent
- proxy
- RSSHub URL (X and Instagram routes only work on an instance that has those sites' credentials set up; the public instance refuses them, and Lumen says so)
- retention

### Accounts

Everyone signs in, also on `localhost`. Admins manage people in **Settings › Users**: add someone with a starting password, make them an admin, set a new password, disable or delete them, or let anyone create an account (open sign-up is off by default). Each account has its own feeds, entries, rules, lists, settings, AI providers and chats; server-wide settings (fetching, images, sign-up) are for admins.

Locked out? On the server, `lumen-server reset-password you@example.com` sets a new random password and prints it (in Docker: `docker compose exec lumen lumen-server reset-password you@example.com`).

Moving from Feedly, Inoreader, Folo, NetNewsWire, Miniflux or FreshRSS? See [docs/MIGRATING.md](docs/MIGRATING.md).

## Exposing Lumen safely

Everything except a few public paths (below) needs a sign-in. Lumen still binds to `127.0.0.1` by default; to reach it from other devices:

1. **VPN (simplest).** Tailscale, WireGuard or ZeroTier; publish the port only on the VPN interface (e.g. `100.x.y.z:8420:8420`).
2. **Reverse proxy with TLS.** Put Caddy, Traefik or nginx in front so passwords and session cookies never travel unencrypted:

   ```
   reader.example.com {
       reverse_proxy 127.0.0.1:8420
   }
   ```

   Lumen marks its session cookie `Secure` when the proxy sends `X-Forwarded-Proto: https` (Caddy and Traefik do). Keep the long-lived `/api/events` stream unbuffered: Caddy does this by default; for nginx, set `proxy_buffering off`. You can still add your proxy's own login on top, but the desktop app and API tokens then need to get past it too.
3. **LAN only.** `APP_BIND=0.0.0.0` (or publish the Docker port on your LAN IP), on a network you trust: without TLS, passwords cross the network in the clear.

What's already on:

- Passwords are hashed with Argon2id. Sessions and API tokens are random 256-bit values of which only the SHA-256 is stored.
- The session cookie is `HttpOnly` and `SameSite=Lax`, and requests that change something are refused unless they come from Lumen's own pages (`Sec-Fetch-Site`, or `Origin`/`Referer` against the host).
- Sign-in attempts are limited per address (5 per 15 minutes), per email and address (5), and per email overall (30), counted before the password is checked so parallel requests get no extra guesses.
- Each person's data is separate: someone else's feed, entry or rule answers 404.
- Server-side requests can't be pointed at link-local or cloud metadata addresses, by name, IP (including IPv4 inside IPv6) or redirect, and with more than one account they stay off your private network; answers from user-chosen services are size-capped.
- Responses carry `Cross-Origin-Opener-Policy`, a restrictive `Permissions-Policy`, `X-Frame-Options`, `Cross-Origin-Resource-Policy` on the API, and HSTS when served over HTTPS.
- All feed HTML is sanitised with an allow-list (`ammonia`), and only well-known video hosts may be embedded.
- Every response carries a strict Content-Security-Policy, `nosniff` and `Referrer-Policy: same-origin` (other sites get no referrer).
- Rule webhooks run from the server's job queue with retries; only `http(s)` URLs are accepted.

### Paths meant for the outside world

These work without signing in, each with its own protection:

- **Inbox webhooks**, `POST /api/inboxes/{handle}/webhook`. Each inbox has its own random secret, required in the `X-Lumen-Secret` header (or `Authorization: Bearer …`) and compared in constant time. Unknown handles and wrong secrets get the same 401, so handles can't be probed. Pushed content is sanitised like feed HTML, and you can rotate the secret at any time.
- **Public list pages**, `GET /public/lists/{slug}` (plus `.rss`, `.json` and `.opml`). These are off unless you switch on "Public page" for a list. They are read-only and show only that list's recent entries and its feed URLs.
- **Sign-in**, `/api/auth/*` (throttled, and refused from other sites), `/api/health`, and the MCP OAuth callback (protected by its one-time state).

## CLI

`lumen` is a small command-line client (`crates/cli`). Install it with `cargo install --path crates/cli`.

```bash
lumen login --server https://rss.example.com --email you@example.com   # asks for the password
lumen status                          # server version, who you are, unread count
lumen feeds                           # subscriptions with unread counts and folder IDs
lumen subscribe blog.rust-lang.org --folder 1 --view articles
lumen refresh --feed 3                # or no flag to queue every feed
lumen entries --unread --folder 1 --limit 20
lumen read 42 --full                  # the article as text; --full fetches the original page
lumen mark read 42 43                 # read | unread | star | unstar | later | unlater
lumen search "async rust"
lumen lists
lumen opml export subs.opml           # or no file for stdout
lumen opml import subs.opml
lumen logout                          # revokes the token and deletes the config
```

Add `--json` to any command for the API's JSON instead of tables. The token is stored in `lumen/cli.json` under your config directory (`~/.config`, `~/Library/Application Support` or `%APPDATA%`), readable only by you. `LUMEN_SERVER` and `LUMEN_TOKEN` override it (handy with a token from **Settings › Account**), `LUMEN_PASSWORD` skips the password prompt, and `LUMEN_CONFIG` moves the file.

## API

- OpenAPI spec: `GET /api/openapi.json` (generated from the code with `utoipa`).
- Live updates: `GET /api/events` (Server-Sent Events: `entries_added`, `feed_updated`, `feed_error`, `unread_changed`, `tree_changed`, `refresh_started`, `refresh_finished`, and `resync` if a client falls behind).

Scripts authenticate with a personal API token: create one in **Settings › Account**, or sign in for one:

```bash
TOKEN=$(curl -s -X POST localhost:8420/api/auth/token -H 'content-type: application/json' \
  -d '{"email":"you@example.com","password":"…","name":"my script"}' | jq -r .token)
auth="Authorization: Bearer $TOKEN"
curl -X POST localhost:8420/api/folders -H "$auth" -H 'content-type: application/json' -d '{"name":"Tech"}'
curl -X POST localhost:8420/api/feeds   -H "$auth" -H 'content-type: application/json' -d '{"url":"blog.rust-lang.org","folder_id":1}'
curl localhost:8420/api/tree -H "$auth"
curl 'localhost:8420/api/entries?folder_id=1&filter=unread' -H "$auth"
curl -X POST localhost:8420/api/opml -H "$auth" --data-binary @subscriptions.opml
```

Tokens don't expire; revoke them in **Settings › Account**.

## Development

```bash
cargo test
cargo clippy --all-targets -- -D warnings      # the default members; the desktop crate: -p lumen-desktop
```

The tests need no network: upstream feeds are mocked with `wiremock`, and SQLite runs in memory.

### End-to-end tests

Playwright drives the real UI in Chromium against a fresh `lumen-server` and a local fixture server that generates feeds, podcast audio, transcripts and images (no internet needed):

```bash
(cd crates/web && trunk build --release)   # the UI under test
cd e2e
npm ci
npx playwright install chromium            # once
npx playwright test
```

A setup step creates the test account and the other tests reuse its session. The tests cover sign-in and per-user libraries, subscribing, reading, starring, search, nested folders by drag and drop, undo, OPML import, settings, and the Pictures, Social, Audio (playback, resume, transcript) and quick-look flows. Each run starts with an empty data folder (`e2e/.data`). Set `LUMEN_BIN` to test an already-built server binary.

Workspace layout (see [docs/ADR](docs/ADR)):

```
crates/
  db/      SQLite schema, migrations, repositories, FTS5 search
  core/    fetch, parse, sanitise, discovery, OPML, scheduler, event bus
  api/     Axum REST + SSE router, OpenAPI
  server/  lumen-server: the API + static web UI (also a library, embedded by the desktop app)
  types/   shared serde types (also compiled to WASM)
  web/     Leptos UI (WASM): trunk + Tailwind
  desktop/ Tauri 2 desktop app: local and remote modes, tray, menu, deep links, updates
e2e/       Playwright end-to-end tests and the feed/media fixture server
```

## Licence

MIT OR Apache-2.0. Lumen is an independent implementation. It contains no code, icons or branding from other RSS readers.
