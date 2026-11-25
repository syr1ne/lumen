# Lumen

A fast, self-hostable RSS and information reader written in Rust. Single user, no accounts, every feature included.

> **Status: milestones 1–5 complete** (backend, reader UI, views and media, power features, AI). The web UI has:
> - a three-pane reader with a nested, drag-and-drop folder tree, six views (Articles, Social, Pictures, Videos, Audio, Notifications), a lightbox, quick look and a podcast player with transcripts
> - automation rules (hide, star, mark read, rewrite, full text, notify, webhooks) that run on new or starred entries
> - lists (with optional public pages), smart folders, and inboxes fed by webhook or by a mailbox (IMAP)
> - notifications to ntfy, Gotify, Telegram, webhooks and browser push
> - integrations: Readwise, Instapaper, wallabag, Readeck, linkding, Karakeep, Cubox, Obsidian, Notion, Outline, Zotero, Eagle, qBittorrent, Transmission, plus your own HTTP or URL-scheme ones
> - Discover: RSSHub routes with a parameter form and fallback instances, and turning any web page into a feed
> - Spotlight highlighting, a feed manager, full-text search, OPML import/export, a ⌘K palette and vim-style shortcuts
> - AI with your own key or a local model (Anthropic, OpenAI, Gemini, OpenRouter, Ollama, any OpenAI-compatible server): summaries, bilingual translation, a chat that can search and read your feeds (plus MCP tools), AI shortcuts, scheduled AI reports, sorting by relevance, read aloud, transcripts for episodes without one, and search by meaning
> - highlights with notes on any passage
>
> See [docs/PARITY.md](docs/PARITY.md) for what's left.

## Quick start

### Docker

```bash
docker compose up -d
```

Then open http://localhost:8420. Data lives in the `lumen-data` volume.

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
- RSSHub URL
- retention

Moving from Feedly, Inoreader, Folo, NetNewsWire, Miniflux or FreshRSS? See [docs/MIGRATING.md](docs/MIGRATING.md).

## Exposing Lumen safely

**Lumen has no login.** Anyone who can reach the port can read and change everything. That's why it binds to `127.0.0.1` by default, and why it logs a warning when you bind to anything else.

If you want to reach it from other devices, pick one of these:

1. **LAN only.** Set `APP_BIND=0.0.0.0` (or publish the Docker port on your LAN IP). Only do this on a network you trust.
2. **VPN (recommended).** Use Tailscale, WireGuard or ZeroTier, and publish the port only on the VPN interface (e.g. `100.x.y.z:8420:8420`).
3. **Reverse proxy with its own authentication.** Put Caddy, Traefik or nginx in front, with basic auth, Authelia, Authentik or oauth2-proxy. Caddy example:

   ```
   reader.example.com {
       basicauth {
           me $2a$14$...   # caddy hash-password
       }
       reverse_proxy 127.0.0.1:8420
   }
   ```

   Keep the long-lived `/api/events` stream unbuffered. Caddy does this by default; for nginx, set `proxy_buffering off`.

Other hardening that's already on:

- All feed HTML is sanitised with an allow-list (`ammonia`).
- Only well-known video hosts may be embedded.
- Every response carries a strict Content-Security-Policy, plus `nosniff` and `no-referrer`.
- Rule webhooks run from the server's job queue with retries; only `http(s)` URLs are accepted.

### Paths meant for the outside world

Two kinds of path are designed to be reachable without your proxy's login. Leave everything else behind it.

- **Inbox webhooks**, `POST /api/inboxes/{handle}/webhook`. Each inbox has its own random secret, required in the `X-Lumen-Secret` header (or `Authorization: Bearer …`) and compared in constant time. Unknown handles and wrong secrets get the same 401, so handles can't be probed. Pushed content is sanitised like feed HTML, and you can rotate the secret at any time.
- **Public list pages**, `GET /public/lists/{slug}` (plus `.rss`, `.json` and `.opml`). These are off unless you switch on "Public page" for a list. They are read-only and show only that list's recent entries and its feed URLs.

With Caddy, for example, let these through and keep basic auth on everything else:

```
reader.example.com {
    @open path_regexp ^/(public/lists/[^/]+|api/inboxes/[a-z0-9_-]+/webhook)$
    handle @open {
        reverse_proxy 127.0.0.1:8420
    }
    handle {
        basicauth {
            me $2a$14$...
        }
        reverse_proxy 127.0.0.1:8420
    }
}
```

## API

- OpenAPI spec: `GET /api/openapi.json` (generated from the code with `utoipa`).
- Live updates: `GET /api/events` (Server-Sent Events: `entries_added`, `feed_updated`, `feed_error`, `unread_changed`, `tree_changed`, `refresh_started`, `refresh_finished`, and `resync` if a client falls behind).

Examples:

```bash
curl -X POST localhost:8420/api/folders -H 'content-type: application/json' -d '{"name":"Tech"}'
curl -X POST localhost:8420/api/feeds   -H 'content-type: application/json' -d '{"url":"blog.rust-lang.org","folder_id":1}'
curl localhost:8420/api/tree
curl 'localhost:8420/api/entries?folder_id=1&filter=unread'
curl -X POST localhost:8420/api/opml --data-binary @subscriptions.opml
```

## Development

```bash
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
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

The tests cover subscribing, reading, starring, search, nested folders by drag and drop, undo, OPML import, settings, and the Pictures, Social, Audio (playback, resume, transcript) and quick-look flows. Each run starts with an empty data folder (`e2e/.data`). Set `LUMEN_BIN` to test an already-built server binary.

Workspace layout (see [docs/ADR](docs/ADR)):

```
crates/
  db/      SQLite schema, migrations, repositories, FTS5 search
  core/    fetch, parse, sanitise, discovery, OPML, scheduler, event bus
  api/     Axum REST + SSE router, OpenAPI
  server/  lumen-server binary (API + static web UI)
  types/   shared serde types (also compiled to WASM)
  web/     Leptos UI (WASM): trunk + Tailwind
  desktop/ Tauri 2 shell            (milestone 6)
e2e/       Playwright end-to-end tests and the feed/media fixture server
```

## Licence

MIT OR Apache-2.0. Lumen is an independent implementation. It contains no code, icons or branding from other RSS readers.
