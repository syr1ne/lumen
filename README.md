# Lumen

A fast, self-hostable RSS and information reader written in Rust. Single user, no accounts, every feature included.

> **Status: milestone 1 (foundation) complete.** The backend works: database, feed fetching and parsing, the refresh scheduler, background jobs (image sizes and blurhash placeholders), the image proxy, and the REST + SSE API. The reader UI (Leptos) arrives in milestone 2. Until then, the server shows a status page and you use the API directly. See [docs/PARITY.md](docs/PARITY.md) for feature progress.

## Quick start

### Docker

```bash
docker compose up -d
```

Then open http://localhost:8420. Data lives in the `lumen-data` volume.

The image is a static binary on an empty distroless base: about 30 MB unpacked, 8 MB to download, around 20 MiB of RAM at idle. It runs as a non-root user and has a built-in healthcheck.

To run your own RSSHub instance next to it:

```bash
RSSHUB_URL=http://rsshub:1200 docker compose --profile rsshub up -d
```

### Single binary

```bash
cargo build --release -p lumen-server
./target/release/lumen-server        # http://127.0.0.1:8420, data in ./data
```

## Configuration

| Variable | Default | Meaning |
|---|---|---|
| `APP_BIND` | `127.0.0.1` | Address to listen on. The Docker image sets `0.0.0.0` inside the container, and compose publishes the port on `127.0.0.1` only. |
| `APP_PORT` | `8420` | Port. |
| `DATA_DIR` | `./data` (`/data` in Docker) | Holds `lumen.db` (SQLite in WAL mode) and `cache/` (proxied images, safe to delete). Back up `lumen.db`. |
| `WEB_DIR` | `./web/dist` (`/web` in Docker) | Static web UI build. If it's missing, a status page is served. |
| `RSSHUB_URL` | `https://rsshub.app` | RSSHub instance for `rsshub://` routes. It only seeds the setting on first run; after that, change it in settings or with `PUT /api/settings/fetch`. |
| `RUST_LOG` | `info,sqlx=warn` | Log filter. |

These are reserved for later milestones and not read yet: `ENCRYPTION_KEY` (AI and integration secrets, M5), `SMTP_*` and `IMAP_*` (email inbox, M4).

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
- Inbox webhooks (M4) will need a per-inbox secret even though the rest of the app has no auth.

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

Workspace layout (see [docs/ADR](docs/ADR)):

```
crates/
  db/      SQLite schema, migrations, repositories, FTS5 search
  core/    fetch, parse, sanitise, discovery, OPML, scheduler, event bus
  api/     Axum REST + SSE router, OpenAPI
  server/  lumen-server binary (API + static web UI)
  web/     Leptos UI                (milestone 2)
  desktop/ Tauri 2 shell            (milestone 6)
```

## Licence

MIT OR Apache-2.0. Lumen is an independent implementation. It contains no code, icons or branding from other RSS readers.
