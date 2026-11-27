# ADR 0014: Rebuild architecture

- Status: accepted
- Date: 2026-11-26
- Supersedes: [ADR 0001](0001-stack-and-workspace.md) (stack and workspace),
  [ADR 0002](0002-no-auth-security-model.md) (no authentication),
  [ADR 0004](0004-web-frontend.md) (Leptos web frontend),
  [ADR 0010](0010-desktop.md) (desktop with local and remote modes),
  [ADR 0011](0011-ios-app.md) (Tauri iPhone app)
- Plan: [REBUILD-BLUEPRINT.md](../REBUILD-BLUEPRINT.md)

## Context

The first build grew from a single-user, no-auth reader into a multi-account
server with a desktop app that could embed the server, and an iPhone
experiment. Several early choices no longer fit:

- SQLite was chosen because the desktop embedded the server. With accounts on a
  shared self-hosted server, concurrent writers, full-text search and vector
  search matter more.
- The Leptos WASM UI is large (1.17 MB initial bundle) and slow to iterate on,
  and every UI change rebuilds the Rust workspace.
- One Cargo workspace and one CI workflow meant a CSS change ran desktop builds
  on three OSes, and a new stable clippy release could break everything at once.
- Local mode (embedded server) doubled the desktop's code paths.

The owner decided to rebuild from a fresh layout, using the old code as a
reference. The current `main` is tagged `legacy-v0`; work happens on the
`rebuild` branch and merges to `main` at Phase 4 of the blueprint.

## Decision

- **One server for every client.** `lumen-server` (Rust, Axum, sqlx, tokio)
  serves REST under `/api/v1` plus SSE, documented by an OpenAPI file
  (`apps/server/openapi.json`) that is generated from the code and committed.
  It is the only contract between the server and clients. There is no embedded
  or local mode.
- **PostgreSQL only**, with `pgvector`. Shipped with a `docker-compose.yml`.
- **Accounts always.** Email and password (argon2id); the first account is
  admin; registration is open, invite-only or closed. Browsers use an HttpOnly,
  SameSite=Strict session cookie; the desktop and future mobile apps use
  per-device bearer tokens, listed and revocable. No social login, no billing,
  everything free.
- **Web client in TypeScript and SolidJS** (Vite, pnpm, Biome, Vitest,
  Playwright, TanStack Query and Virtual, types from `openapi-typescript`).
  It is the only UI codebase: browsers and the three desktop platforms share it.
- **Desktop: a thin Tauri 2 shell** for Windows, macOS and Linux with the UI
  bundled. Rust holds the server connection: the token lives in the OS keychain
  and never reaches JavaScript; the UI calls one `api_request` command; Rust
  keeps the SSE stream for the tray badge.
- **Mobile: native later** (Kotlin, Swift) against the same contract. The Tauri
  iOS app is dropped; `apps/android` and `apps/ios` are placeholders.
- **Dropped:** email newsletters (IMAP, inbox webhooks), "send to" integrations,
  the CLI, Local mode, Folo parity tracking (`docs/FEATURES.md` replaces it).
- **Kept:** AI, rules and actions, media views, lists and sharing, push and
  offline, English / zh-CN / ja.
- **Security baseline unchanged in strength:** the SSRF guard is ported as is
  and every outbound fetch goes through it; feed HTML is sanitised before
  storage; strict CSP; secrets encrypted at rest; CSRF protection; `cargo deny`
  in CI.

## Layout

```
apps/server/    Cargo workspace: crates core, store, ai, api, server
apps/web/       pnpm package (the UI)
apps/desktop/   Cargo workspace (the Tauri shell)
apps/android/   placeholder
apps/ios/       placeholder
rust-toolchain.toml   one pinned toolchain for both workspaces and CI
```

The server and desktop share no Rust crates, so a change to one never rebuilds
the other. The legacy tree (`crates/`, `e2e/`, the root `Cargo.toml`) stays on
the branch as a reference while it is ported, and is removed before the merge.

## CI

**Update (2026-11-27):** hosted CI is removed. The repository is private on
GitHub's free plan, and Actions jobs were refused once the included minutes
ran out ("recent account payments have failed or your spending limit needs to
be increased"). `scripts/check.sh` runs the same checks locally (server,
web, desktop, E2E, Docker image) and releases are built by hand
(`apps/desktop/README.md`, `apps/server/README.md`). What follows describes the
workflows as they were.

One workflow per app, each started only by changes to its own folder:

| Workflow | Paths | Runs |
|---|---|---|
| `server.yml` | `apps/server/**`, `rust-toolchain.toml` | fmt, clippy `-D warnings`, tests with a Postgres (pgvector) service, `openapi.json` drift check, `cargo deny` |
| `web.yml` | `apps/web/**`, `apps/server/openapi.json` | typecheck, Biome, Vitest, locale key check, build, 200 KB initial JS budget |
| `desktop.yml` | `apps/desktop/**`, `rust-toolchain.toml` | fmt, clippy, tests on Windows, macOS and Linux against a stub UI page |

All of them cancel superseded runs on the same ref, let every matrix entry
finish (`fail-fast: false`), cache Rust or pnpm, and install the Rust version
from `rust-toolchain.toml` (1.100.0), so a new stable clippy can't break CI
unannounced. The legacy `ci.yml` is removed on this branch.

## Phase 0 notes

- **Steps that start with their subject.** The `openapi.json` drift check runs
  once the file exists (Phase 1). The Docker build on PRs that touch the
  Dockerfile, Playwright E2E against a `lumen-server:main` image, `nightly.yml`
  and the two release workflows are added with the server, the web reader and
  the first releases (Phases 1–3); writing them now would mean untested YAML.
- **SolidJS 1.9, not 2.0.** Solid 2.0 is out, but TanStack Query for Solid and
  `vite-plugin-solid` still require Solid 1.x. The web client stays on 1.9 until
  they support 2.0.
- **pnpm's release-age guard is kept.** pnpm 12 refuses packages published in
  the last day; dependencies are pinned to versions older than that rather than
  adding exceptions.
- **Numbering.** The blueprint calls this ADR 0013; that number was taken by
  "Search follows the list", merged the same day.
- The desktop keeps the legacy bundle identifier
  (`io.github.s1ngularitarians.lumen`) for now.

## Consequences

- Legacy data moves by OPML export and import; there is no database migration.
- Until Phase 4, `main` keeps the legacy app and its CI; `rebuild` has the new
  layout and the three new workflows.
- Branch protection can't require a workflow that path filters skipped. If it
  is turned on, the workflows move the path check inside (a first job decides
  what changed) and end with an always-running `ci-gate` job to require.
