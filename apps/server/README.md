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
| `LUMEN_WEB_DIR` | `web_dir` | none | Serve the built web client from this folder |
| `BLOCK_PRIVATE_NETWORKS` | `private_networks` (`auto`/`block`/`allow`) | auto | Loopback and private ranges: refused once the server has two accounts (`auto`), always (`true`), never (`false`) |
| `ALLOWED_PRIVATE_HOSTS` | `allowed_private_hosts` | none | Host names that may resolve to private addresses |
| `RSSHUB_URL` | `rsshub_url` | none | RSSHub instance for `rsshub://` feeds; none disables them |
| `RSSHUB_KEY` | `rsshub_key` | none | Its access key |
| `RSSHUB_FALLBACKS` | `rsshub_fallbacks` | none | More instances, comma-separated, tried in order (no keys; add keys in Settings) |
| `FETCH_TIMEOUT_SECS` | `fetch_timeout_secs` | 30 | Outbound request timeout |
| `FETCH_USER_AGENT` | `fetch_user_agent` | `Lumen/<version> …` | Outbound `User-Agent` |
| `FETCH_PROXY` | `fetch_proxy` | none | Outbound proxy (resolves names itself, so only IP-literal SSRF checks apply through it) |
| `FETCH_WORKERS` | `fetch_workers` | 16 | Feeds fetched at once |
| `FETCH_PER_HOST` | `fetch_per_host` | 2 | Feeds fetched at once from one host |
| `REFRESH_MIN_SECS` / `_DEFAULT_` / `_MAX_` | `refresh_min_secs` … | 600 / 1800 / 86400 | Refresh interval bounds |
| `RETENTION_DAYS` | `retention_days` | 0 | Delete read entries older than this (0 keeps everything) |
| `IMAGE_CACHE_MB` | `image_cache_mb` | 0 | Image proxy disk cache size (0 turns it off) |
| `IMAGE_CACHE_DIR` | `image_cache_dir` | `<temp>/lumen-image-cache` | Where that cache lives (a volume keeps it across restarts) |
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
("Export your data": subscriptions as OPML, saved entries, rules, smart
folders, lists and preferences).

```bash
# With the bundled docker compose (service `db`; run from the repository root):
docker compose exec -T db pg_dump -U lumen -Fc lumen > lumen-$(date +%F).dump
# Restore into an empty database:
docker compose exec -T db pg_restore -U lumen -d lumen --clean --if-exists < lumen-2026-11-27.dump
```

Nothing else needs saving: the image cache refills itself.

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
