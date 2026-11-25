# ADR 0001: Stack, workspace layout and dependency versions

- Status: accepted
- Date: 2026-11-25

## Context

The brief sets the stack: Rust, Axum, SQLite via sqlx with FTS5, feed-rs, reqwest with rustls, ammonia, Leptos and Tauri 2. It allows deviations only when documented here.

## Decision

- **One engine, several shells.** The crates are `db` (persistence), `core` (engine), `api` (Axum router), `server` (binary), `web` (Leptos, M2) and `desktop` (Tauri, M6). `api` never touches SQL directly. It goes through `core::Engine` and `db::Db`.
- **Edition 2024**, resolver 3, MSRV 1.88. This is within the brief's "edition 2021+", and lets us use let-chains and precise `use<>` captures.
- **Latest major versions as of 2026-11:**
  - sqlx 0.9
  - feed-rs 3
  - reqwest 0.13 (rustls via aws-lc-rs)
  - tower-http 0.7
  - utoipa 6
  - quick-xml 0.42
  - axum 0.8

  sqlx 0.9 requires `AssertSqlSafe` around dynamic SQL. We only use it for constant column lists. All user input goes through bind parameters or `QueryBuilder::push_bind`.
- **No compile-time-checked `query!` macros.** Runtime `query_as` with `FromRow` keeps the build free of `DATABASE_URL`/offline metadata. Integration tests run every query against a real SQLite.
- **Timestamps** are stored as unix milliseconds (`INTEGER`). JSON columns map to typed serde structs (`#[sqlx(json)]`). Settings structs use `deny_unknown_fields`.
- **Release profile:** `lto = "thin"`, `strip = true`. Build scripts and proc-macros are exempt from stripping (`[profile.release.build-override]`), because stripping them breaks `dlopen` on macOS.
- **Docker** uses `distroless/cc` (glibc) rather than Alpine/musl. aws-lc-rs and the bundled SQLite build cleanly against glibc on both target architectures, and the base image is ~25 MB. The 50 MB budget is enforced in CI.

## Consequences

- Upgrading any major version above may need code changes. Each one is isolated to one crate.
- Moving to musl/static later would need `cmake` in the builder for aws-lc-rs, or switching reqwest to the `ring` provider.
