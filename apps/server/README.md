# lumen-server

The Lumen server: REST under `/api/v1`, Server-Sent Events, PostgreSQL. Every
Lumen client (web, desktop, later Android and iOS) talks to one of these. The
contract is [`openapi.json`](openapi.json), generated from the code.

## Run it

From the repository root, where [`docker-compose.yml`](../../docker-compose.yml) is:

```bash
echo "LUMEN_DB_PASSWORD=$(openssl rand -hex 24)" > .env
docker compose up -d
curl http://localhost:8080/api/v1/meta
```

The first account created becomes the admin. After that, registration is
**invite-only** until the admin changes it (`PUT /api/v1/admin/settings`).

The port is published on `127.0.0.1` only. To reach the server from other
machines, put a reverse proxy with TLS in front, then set `LUMEN_PUBLIC_URL`
to its `https://` address and `LUMEN_TRUST_PROXY=true`.

## Configuration

Environment variables, optionally on top of a TOML file named by
`LUMEN_CONFIG` (keys are the lower-case names in the second column).
Environment variables win.

| Variable | TOML key | Default | Meaning |
|---|---|---|---|
| `DATABASE_URL` | `database_url` | required | `postgres://user:password@host:5432/db` |
| `DATABASE_MAX_CONNECTIONS` | `database_max_connections` | 16 | Pool size |
| `LUMEN_LISTEN` | `listen` | `0.0.0.0:8080` | Listen address |
| `LUMEN_PUBLIC_URL` | `public_url` | none | Public URL; `https` makes cookies `Secure` |
| `LUMEN_TRUST_PROXY` | `trust_proxy` | false | Trust `X-Forwarded-For` / `-Proto` |
| `LUMEN_TRUSTED_PROXIES` | `trusted_proxies` | loopback and private networks | Addresses or ranges (`10.0.0.0/8`, comma-separated) the reverse proxy connects from; with `LUMEN_TRUST_PROXY`, forwarded headers from anyone else are dropped. Set it to the proxy's own address: with the default, any client on a private network (and, with a published port, Docker's own proxy) is believed, and the server warns at startup |
| `LUMEN_WEB_DIR` | `web_dir` | none | Serve the built web client from this folder |
| `BLOCK_PRIVATE_NETWORKS` | `private_networks` (`auto`/`block`/`allow`) | auto | Loopback and private ranges: refused once the server has two accounts (`auto`), always (`true`/`block`), never (`false`/`allow`); any other value stops the server from starting |
| `ALLOWED_PRIVATE_HOSTS` | `allowed_private_hosts` | none | Host names that may resolve to private addresses |
| `RSSHUB_URL` | `rsshub_url` | none | RSSHub instance for `rsshub://` feeds; none disables them. Every user can reach it, so leave RSSHub's `ALLOW_USER_SUPPLY_UNSAFE_DOMAIN` off |
| `RSSHUB_KEY` | `rsshub_key` | none | Its access key |
| `RSSHUB_FALLBACKS` | `rsshub_fallbacks` | none | More instances, comma-separated, tried in order (no keys; add keys in Settings) |
| `FETCH_TIMEOUT_SECS` | `fetch_timeout_secs` | 30 | Outbound request timeout |
| `FETCH_USER_AGENT` | `fetch_user_agent` | `Lumen/<version> …` | Outbound `User-Agent` |
| `FETCH_PROXY` | `fetch_proxy` | none | Outbound proxy (resolves names itself, so only IP-literal SSRF checks apply through it). The usual `HTTP_PROXY`/`HTTPS_PROXY`/`ALL_PROXY` variables are ignored for feeds and pictures |
| `FETCH_WORKERS` | `fetch_workers` | 16 | Feeds fetched at once |
| `FETCH_PER_HOST` | `fetch_per_host` | 2 | Feeds fetched at once from one host |
| `REFRESH_MIN_SECS` / `_DEFAULT_` / `_MAX_` | `refresh_min_secs` … | 600 / 1800 / 86400 | Refresh interval bounds (at least 60, at most 604800: a week) |
| `RETENTION_DAYS` | `retention_days` | 0 | Delete read entries older than this (0 keeps everything; at most 36500) |
| `LUMEN_DATA_DIR` | `data_dir` | none (`/var/lib/lumen` in the Docker image) | Where the server keeps files: so far only the image cache |
| `IMAGE_CACHE_MB` | `image_cache_mb` | 1024 | Image proxy disk cache size: originals and thumbnails (0 turns it off) |
| `IMAGE_CACHE_DIR` | `image_cache_dir` | `<data dir>/image-cache`, else `<temp>/lumen-image-cache` | Where that cache lives (a volume keeps it across restarts; the bundled compose file mounts one on the data directory) |
| `RUST_LOG` | | `info,sqlx=warn` | Log filter |

Commands: `lumen-server [serve | migrate | openapi | healthcheck | --version]`.

### Settings an admin can change

Settings → Server changes these at runtime, without a restart: the refresh
bounds, `FETCH_USER_AGENT`, `FETCH_TIMEOUT_SECS`, RSSHub (`RSSHUB_URL`,
`RSSHUB_KEY`, `RSSHUB_FALLBACKS`), `RETENTION_DAYS` and `IMAGE_CACHE_MB`.
The variables above are the defaults: a section saved there is stored in the
database and wins until "Use the server default" resets it. Several server
processes pick a change up within a minute. `FETCH_PROXY`, `FETCH_WORKERS`
and `FETCH_PER_HOST` are shown but only the environment sets them (a proxy
resolves names itself, so it isn't something to change from a web page).

Retention (off by default) runs hourly and only deletes entries that every
subscriber has read, that nobody starred or saved for later, that aren't
among their feed's newest 200 and that nothing else (a highlight, a note)
refers to.

## Back up

Back up the database with `pg_dump`; there is no whole-server download over
HTTP. Each person can download their own data in Settings → Account
("Export your data": subscriptions as OPML, saved entries, rules, highlights
and preferences).

```bash
# With the bundled docker compose (service `db`; run from the repository root):
docker compose exec -T db pg_dump -U lumen -Fc lumen > lumen-$(date +%F).dump
# Restore into an empty database:
docker compose exec -T db pg_restore -U lumen -d lumen --clean --if-exists < lumen-2026-11-27.dump
```

Nothing else needs saving: the image cache refills itself.

## Images

`GET /api/v1/proxy/image?url=…` loads a picture through the server
(SSRF-guarded, raster types only, never SVG, at most 12 MB). With `&w=…`
it answers a thumbnail for grid tiles and cards: the width is rounded up
to 160, 320, 480, 640, 960 or 1280 pixels, larger pictures are downscaled
(JPEG, or lossless WebP when transparent; EXIF rotation applied, colour
profile kept) and smaller ones, GIFs, animations and formats the server
doesn't decode (AVIF, BMP, icons) come as they are. Thumbnails are kept in
the image cache and sent as `private, max-age=31536000, immutable`.

- **Large originals:** a thumbnail may be made from an original of up to
  256 MB (downloaded within 120 s, at most three such downloads at once).
  Big JPEGs and PNGs are scaled down while decoding, up to 200 megapixels;
  other formats over 16384 pixels a side or 40 megapixels aren't decoded.
  A picture refused for its size answers 422 `too_large`.
- **One download, every width:** the original is fetched once; the 160,
  320, 480 and 640 pixel copies are all made from it (the asked-for one is
  sent first), and a narrower copy is made from a wider one already cached.
- **Pending:** while a large original is still downloading after 1.5 s, the
  answer is a 1×1 PNG with `Cache-Control: no-store`, `Retry-After: 2` and
  `x-lumen-pending: 1`, so slow pictures don't hold the browser's
  connections; the web client asks again until the copy is ready.
- **Warming:** after a refresh, the newest new entries of feeds someone
  shows in Social, Pictures or Videos get their first picture's 480-pixel
  thumbnail made in the background (only while the cache is on).

## YouTube in the desktop app

`GET /embed/youtube/<id>` is a public page whose only content is YouTube's
privacy-enhanced player (`youtube-nocookie.com`). YouTube's player won't
start without a `Referer` ("Error 153"), and the desktop app's page
(`tauri://localhost`) sends none, so the app frames this page and the
player sees the server's origin instead. The id must be 11 of
`A-Z a-z 0-9 _ -` (anything else is a 404); only `autoplay=1` and
`start=<seconds>` (at most 999999) are passed on, the rest of the query is
ignored. The page has no scripts and its own headers: a CSP that allows
only the player frame and the page's one inline style, `frame-ancestors`
limited to the desktop app (`tauri://localhost`, `http(s)://tauri.localhost`)
and the server itself, `Referrer-Policy: strict-origin-when-cross-origin`
(YouTube gets the origin, never a path), `nosniff` and
`Cache-Control: public, max-age=86400`. It is not part of the API, so it
isn't in `openapi.json`. A reverse proxy in front must not add
`X-Frame-Options` to it.

## Develop

Tests need a PostgreSQL server; each test gets its own throwaway database.

```bash
docker run -d --name lumen-pg -e POSTGRES_USER=lumen -e POSTGRES_PASSWORD=lumen \
  -e POSTGRES_DB=lumen -p 5432:5432 pgvector/pgvector:pg17
export DATABASE_URL=postgres://lumen:lumen@localhost:5432/lumen

cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
# After changing any route or API type:
cargo run -q -p lumen-server -- openapi > openapi.json
```

Crates: `core` (fetch, SSRF guard, parse, sanitise, discovery, OPML, sites,
RSSHub; no database), `store` (the only crate with SQL; migrations in
`crates/store/migrations`), `api` (Axum routes, auth, SSE, OpenAPI), `ai`
(Phase 5), `server` (configuration, refresh worker, startup). See
[docs/ARCHITECTURE.md](../../docs/ARCHITECTURE.md).

## Release

There is no hosted CI; run `scripts/check.sh all` from the repository root
first. Then build and push the multi-arch image by hand:

```sh
docker buildx build --platform linux/amd64,linux/arm64 \
  --build-context web=../web \
  -t ghcr.io/<owner>/lumen-server:X.Y.Z -t ghcr.io/<owner>/lumen-server:latest \
  --push .
```

(Run it in `apps/server`, signed in with `docker login ghcr.io`.)
