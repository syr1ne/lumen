# Lumen architecture

How the rebuilt Lumen fits together. The decisions behind it are in
[ADR 0014](ADR/0014-rebuild-architecture.md); the plan and phases in the
[blueprint](REBUILD-BLUEPRINT.md).

```
                    lumen-server (Rust, Postgres)
                    REST /api/v1 + SSE, openapi.json
          ┌──────────────────┼───────────────────────┐
     Web client        Android client           iOS client
 (TypeScript, Solid)   (Kotlin, later)          (Swift, later)
          │
 Windows / macOS / Linux: one Tauri shell wrapping the web client
```

Every client needs a server. The only contract between them is
`apps/server/openapi.json`, generated from the server code and checked in CI.

## Server (`apps/server`)

One Cargo workspace, five crates, layered so each knows only the ones below:

| Crate | Owns | Depends on |
|---|---|---|
| `lumen-core` | Outbound HTTP through the SSRF guard, feed parsing, HTML sanitising, discovery, OPML, popular-site mapping, RSSHub routes | nothing of ours |
| `lumen-store` | PostgreSQL: migrations and every SQL query | nothing of ours |
| `lumen-api` | Axum routes under `/api/v1`, authentication, CSRF, rate limits, SSE, the OpenAPI document | core, store |
| `lumen-ai` | AI providers (Phase 5) | |
| `lumen-server` | The binary: configuration, the refresh worker and scheduler, startup, static web files | api, core, store |

### Data model

- **Feeds are shared.** A feed URL is one row in `feeds`, fetched once however
  many people follow it. Its entries (`entries`) are shared too.
- **What a person sees is theirs.** `subscriptions` (title, folder, view,
  order), `folders` (a tree per user) and `entry_states` (read, starred, read
  later) all carry a `user_id`. No `entry_states` row means unread.
- A starred or saved entry stays visible after unsubscribing, and its feed
  survives the hourly sweep of feeds nobody follows.
- Every store method that acts for a user takes the user id and filters by it
  in SQL. A row that belongs to someone else is "not found".

### Requests

- **Browsers** sign in and get an HttpOnly, `SameSite=Strict` session cookie,
  which expires after 30 days unused. Cookie-authenticated writes, and the
  public sign-in and sign-up forms, must come from Lumen's own origin
  (`Sec-Fetch-Site`, else `Origin` against `Host`).
- **Apps** (desktop, later mobile) sign in with a `device_name` and get a
  bearer token instead. Tokens last until revoked in Settings.
- Only SHA-256 hashes of session tokens and invite codes are stored. Passwords
  use Argon2id. Failed sign-ins are limited per address and per email, and
  sign-ups per address.
- Accounts: the first one is the admin. After that, registration is open,
  invite-only (the default) or closed, as the admin sets. The last enabled
  admin can't be removed. Each account has a subscription cap (2000 by
  default; admin setting).

### Background work

Jobs live in the `jobs` table and are claimed with `FOR UPDATE SKIP LOCKED`.
Several server processes could share them, and a job whose worker died is
reclaimed after ten minutes.

- **Scheduler** (every 30 s): queues a `refresh_feed` job for each due feed
  that has subscribers. A dedupe key keeps one queued refresh per feed.
- **Refresh**: a conditional GET (ETag / Last-Modified) through the SSRF guard,
  at most `FETCH_PER_HOST` at a time per host. Then lumen-core parses and
  sanitises the feed, and new entries are stored, deduplicated by guid and by a
  hash of URL and title.
  - **Next check:** about a quarter of the feed's average gap between posts,
    never sooner than its TTL or `Cache-Control` hint, within the configured
    bounds and with ±10% jitter.
  - **Failures** back off exponentially and honour `Retry-After`.
  - **`rsshub://` feeds** use the configured instance; without one, they're
    refused.
- **Housekeeping** (hourly): removes expired sessions and feeds nobody follows.

### Live updates

`GET /api/v1/events` is a per-user Server-Sent Events stream. Events name what
changed, carry no data, and clients refetch:

- `entries_added`, `entries_changed`, `entries_bulk_changed`
- `library_changed`, `feed_updated`
- `resync`, sent when a client fell behind

The hub is an in-process broadcast channel. Multiple replicas would need
Postgres `LISTEN/NOTIFY` here. Streams end at shutdown so graceful shutdown
doesn't hang.

### Security baseline

- **SSRF guard** (`lumen-core::net`), ported from legacy at the same strength.
  Every outbound request goes through `Fetcher`, which checks the first URL and
  each redirect hop, and resolves names through a resolver that drops refused
  addresses.
  - **Always refused:** link-local and metadata addresses, multicast and
    similar, including IPv4 embedded in IPv6.
  - **Refused once the server has two accounts:** loopback and private ranges,
    unless the operator chooses otherwise.
- **Feed HTML** is sanitised with ammonia before storage.
- **Response headers:** API responses are `no-store`. All responses carry
  `nosniff`, `no-referrer` and `X-Frame-Options: DENY`. The web client is
  served with a strict CSP (`serve.rs`, `WEB_CSP`).
- **CI** runs `cargo deny` (advisories, licenses, sources).
- **Still to come:** encrypting secrets at rest arrives with the first secrets
  (AI keys, Phase 5; VAPID, Phase 6).

## Web client (`apps/web`), desktop (`apps/desktop`)

Phase 2 and Phase 3; see the blueprint §6 and §7.
