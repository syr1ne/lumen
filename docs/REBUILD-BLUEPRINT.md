# Lumen rebuild: blueprint prompt

Paste everything below the line into a new Claude Code session opened in this
repository.

---

You are rebuilding **Lumen**, a self-hosted RSS reader, from a fresh layout. The
current code on `main` (Rust Axum server, Leptos WASM UI, Tauri desktop + a
Tauri iOS experiment) is the reference: port the good parts selectively, leave
the rest behind. Read this whole brief before writing anything.

## 1. Target architecture

```
                    lumen-server (Rust, Postgres)
                    REST /api/v1 + SSE, OpenAPI contract
          ┌──────────────────┼───────────────────────┐
          │                  │                       │
     Web client        Android client           iOS client
 (TypeScript, Solid)   (Kotlin, LATER)          (Swift, LATER)
          │
 ┌────────┼────────┐
Windows  macOS   Linux     ← one Tauri 2 (Rust) shell wrapping the web client
```

- **Every client needs a lumen-server.** There is no standalone/offline-only
  mode and no embedded server in the desktop app.
- The **web client is the only UI codebase** for browsers and the three desktop
  platforms. A change in `apps/web` reaches all of them.
- Android and iOS will be **native** apps (Kotlin, Swift) built later against
  the same OpenAPI contract. Only placeholder folders now.
- The boundary between server and clients is **one file**:
  `apps/server/openapi.json`, generated from the server code and committed.

## 2. Locked decisions (don't revisit without asking)

| Area | Decision |
|---|---|
| Server | Rust, Axum, sqlx, tokio. Single binary + Docker image. |
| Database | **PostgreSQL only** (with `pgvector`). Self-hosted servers may hold many accounts; Postgres gives concurrent writers, real full-text search (`tsvector`), vector search for AI, and standard backups (`pg_dump`). SQLite was chosen before because the desktop embedded the server; that reason is gone. Ship `docker-compose.yml` with server + `pgvector/pgvector` image. |
| Auth | **Accounts always.** Email + password (argon2id). First account is admin. Admin sets registration: open / invite-only / closed. Web uses an HttpOnly, SameSite=Strict session cookie (same origin). Desktop and future mobile use per-device bearer tokens, listed and revocable in Settings. No social login, no billing, everything free. |
| Web client | TypeScript (strict), SolidJS, @solidjs/router, TanStack Query (cache + stale-while-revalidate), TanStack Virtual (timeline), Vite, pnpm, Biome (lint + format), Vitest, Playwright. API types generated from `openapi.json` with `openapi-typescript` + `openapi-fetch`. |
| Desktop | Tauri 2, Rust. **UI bundled in the installer** (never load remote pages into the shell). The Rust side owns the server connection (see §6). |
| Mobile | Native later. Delete the Tauri iOS work completely. |
| Languages | English, zh-CN, ja. Every user-facing string goes through the i18n layer with entries in all three locale files; CI fails on missing keys. |
| Scope | Own feature list (`docs/FEATURES.md`). Folo parity tracking is dropped. Never use the Folo name, logo or assets, and never port Folo code. |
| Repo | Same repo. Tag current `main` as `legacy-v0`, build on branch `rebuild`, merge to `main` when the web + desktop reach the Phase 4 bar (§9). |

## 3. Repository layout

```
lumen/
├─ apps/
│  ├─ server/                  own Cargo workspace + Cargo.lock
│  │  ├─ crates/
│  │  │  ├─ core/              fetch, parse, sanitize, SSRF guard, RSSHub, sites, full text
│  │  │  ├─ store/             Postgres queries + migrations (only crate with SQL)
│  │  │  ├─ ai/                providers, summaries, translation, chat, embeddings
│  │  │  ├─ api/               Axum routes, auth, SSE, OpenAPI (utoipa)
│  │  │  └─ server/            binary: config, jobs, startup
│  │  ├─ openapi.json          generated, committed, CI checks it is current
│  │  └─ Dockerfile
│  ├─ web/                     pnpm package: the UI
│  │  ├─ src/{api,features,components,i18n,lib,styles}
│  │  ├─ locales/{en,zh-CN,ja}.json
│  │  └─ e2e/
│  ├─ desktop/                 own Cargo workspace + Cargo.lock (Tauri shell only)
│  │  ├─ src/ capabilities/ icons/ tauri.conf.json
│  ├─ android/README.md        "Native Kotlin client, not started"
│  └─ ios/README.md            "Native Swift client, not started"
├─ scripts/check.sh           every check, run locally (§8: no hosted CI)
├─ docker-compose.yml         server + PostgreSQL (pgvector), run from the root
├─ docs/ ARCHITECTURE.md FEATURES.md PERFORMANCE.md ADR/
├─ rust-toolchain.toml         pinned stable version (both workspaces)
└─ README.md
```

The server and desktop are **separate Cargo workspaces** with no shared Rust
crates: the desktop talks to the server only over HTTP, so a server change can
never rebuild the desktop and vice versa.

## 4. Feature scope

**Keep (port from legacy, cleaned up):**

- Feeds: subscribe by URL, discovery, OPML import/export, nested folders,
  refresh scheduler with per-feed backoff, ETag/Last-Modified, `rsshub://`
  routes on a server-configured RSSHub instance, popular-site mapping
  (`legacy core/src/sites.rs`), full-text extraction, image proxy.
  A feed URL is stored and fetched **once** for all users who follow it.
- Reading: views Articles, Social, Pictures, Videos (Shorts filter), Audio
  (podcasts), with players, galleries, image zoom, transcripts; read / star /
  read-later; search (Postgres full text); keyboard shortcuts; command palette;
  layout side setting; theme; three-pane, wide and phone layouts.
- Rules / actions per feed or globally (filter, mark read, rewrite, notify) and
  smart folders built on rules.
- Lists & sharing: collections of feeds with public share links.
- Push & offline: Web Push (VAPID, no third-party service), desktop
  notifications, offline reading cache (service worker in browsers).
- AI with the user's own provider key or a local Ollama: summaries,
  translation, chat over your library, semantic search (pgvector). Later in the
  AI phase: scheduled AI tasks, MCP, text-to-speech.
- Accounts: sign-up per registration mode, sign-in, devices/tokens, password
  change, admin user management (list, disable, delete, reset password), export
  your data.

**Drop:** email newsletters (IMAP, inbox webhooks), "send to" integrations
(Readwise, Instapaper, Notion, …), the CLI, Local mode / embedded server, the
Tauri iOS app, Folo parity docs. Design so integrations can return later as a
self-contained module.

## 5. Server design

- API under `/api/v1`, JSON, documented with utoipa; `GET /api/v1/meta` returns
  `{ api_version, min_client_version, registration, features }` so clients can
  warn when out of date.
- Live updates over SSE (`/api/v1/events`), per user.
- Background jobs in-process (tokio) with a Postgres-backed job table
  (`FOR UPDATE SKIP LOCKED`) so multiple server replicas could share work later.
- Limits for multi-user servers: per-user feed cap (admin setting), login and
  sign-up rate limits, request body limits, fetch concurrency caps per host.
- **Security baseline (non-negotiable):** port the SSRF guard
  (`legacy crates/core/src/net.rs`) unchanged in strength and route every
  outbound fetch through it; sanitize all feed HTML server-side (ammonia) before
  storage; strict CSP on the web client; secrets (AI keys, VAPID private key)
  encrypted at rest with the server key; CSRF protection (SameSite + Origin
  check); `cargo deny` in CI.
- Config via env vars + optional TOML; `DATABASE_URL` required.

## 6. Desktop shell design

- Thin: window, tray, OS integration, and the server connection. No UI logic.
- First run: "Connect to your Lumen server" (URL, then sign in). The bearer
  token is stored in the **OS keychain** by Rust and never exposed to
  JavaScript.
- The web client's API layer has a transport interface: in browsers it uses
  `fetch` with the session cookie; in the desktop it calls one Tauri command
  (`api_request`) and Rust performs the request with the token. No CORS, no
  token in the web view.
- Rust also holds the SSE stream and re-emits events to the UI, so the
  **tray unread badge** stays correct while the window is closed.
- Features: tray + unread badge, auto-update (signed, GitHub Releases), deep
  links (`feed://`, `lumen://`) with single instance, start at login
  (**off by default**, toggle in Settings), window state memory.
- Minimal Tauri capabilities; strict CSP; external links open in the system
  browser.

## 7. Web client design

- Feature folders (`features/timeline`, `features/reader`, `features/feeds`,
  `features/settings`, `features/ai`, …), shared UI in `components/`.
- Server state only through TanStack Query; local UI state in Solid signals or
  stores. No global mutable singletons.
- Timeline virtualized; reader scrolls inside its pane (remember legacy ADR
  0012's grid `minmax(0, 1fr)` fix).
- Touch-safe from day one: 16 px inputs on coarse pointers, hover-only UI behind
  `@media (hover: hover)`, safe-area padding (legacy ADR 0011 lessons).
- Performance budgets (record in `docs/PERFORMANCE.md`): initial JS ≤ 200 KB
  gzip, first paint from cache ≤ 300 ms, timeline 60 fps at 10k entries.

## 8. CI: one workflow per app

**Update (2026-11-27): hosted CI removed.** The repository is private on
GitHub's free plan and Actions jobs were refused for minutes/billing, so the
owner chose no hosted CI. `scripts/check.sh` runs these checks locally and
releases are built by hand (see ADR 0014). The table below is the original plan.

| Workflow | Runs when these change | Does |
|---|---|---|
| `server.yml` | `apps/server/**`, `rust-toolchain.toml` | fmt, clippy `-D warnings`, tests against a Postgres service, `openapi.json` drift check, `cargo deny`, Docker build (PRs touching Dockerfile) |
| `web.yml` | `apps/web/**`, `apps/server/openapi.json` | typecheck, Biome, Vitest, build, size budget, locale key check, Playwright E2E against the latest `lumen-server:main` image |
| `desktop.yml` | `apps/desktop/**`, `rust-toolchain.toml` | fmt, clippy, tests on Windows/macOS/Linux (with a stub UI dist, so no web build) |
| `nightly.yml` | schedule + manual | full E2E of current server + web + desktop build |
| `release-server.yml` | tag `server-v*` | multi-arch image to GHCR using native `ubuntu-24.04-arm` runners (no QEMU) |
| `release-desktop.yml` | tag `desktop-v*` | build web, bundle + sign for 3 OSes, updater manifest |

All workflows: `concurrency` cancel-in-progress per ref, `fail-fast: false`,
`Swatinem/rust-cache` / pnpm cache, toolchain from `rust-toolchain.toml`
(so a new stable clippy can't break CI unannounced). Path-filtered workflows
can't be required checks in branch protection; use an always-running
`ci-gate` job per workflow if protection is turned on.

## 9. Phases (each ends green in CI with docs updated)

0. Tag `legacy-v0`, create `rebuild`, scaffold layout, toolchain pin, the three
   CI workflows, ADR 0013 "Rebuild architecture" superseding ADRs 0001, 0002
   (no-auth), 0004, 0010, 0011.
1. Server foundation: config, Postgres migrations, accounts + tokens, feeds +
   folders + entries, fetch/parse/sanitize/SSRF, scheduler, SSE, OpenAPI.
2. Web core reader: sign-in, sidebar tree, timeline, reader, read/star, OPML,
   settings, i18n, shortcuts, palette.
3. Desktop shell: connect + keychain, `api_request` transport, tray badge,
   deep links, auto-update, start at login.
4. Views & media, rules + smart folders, lists & sharing, search.
   **Merge `rebuild` → `main` here.**
5. AI (summaries, translation, chat, semantic search), then scheduled tasks,
   MCP, TTS.
6. Push notifications and offline cache; admin tools; performance pass.

Data from the legacy build moves by OPML export → import. No database
migration tool unless asked.

## 10. Working rules

- Ask before any decision that changes scope, the stack, or these locked
  decisions. You may pitch better approaches; ask, don't just do.
- For each bug, find the cause before fixing it.
- Every new user-facing string goes through i18n with en, zh-CN and ja entries.
- Update docs (README, ARCHITECTURE, FEATURES, PERFORMANCE, ADRs) and add or
  adjust tests with each change.
- Commit in logical steps; stage explicit paths (never `git add -A`). Don't push
  until the owner says so.
- No paid or third-party services without asking.
