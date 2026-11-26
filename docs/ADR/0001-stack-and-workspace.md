# ADR 0001: Stack, workspace layout and dependency versions

- Status: superseded by [ADR 0014](0014-rebuild-architecture.md) (rebuild architecture)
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
- **Docker** builds a fully static musl binary on `rust:alpine` and ships it on `gcr.io/distroless/static-debian12:nonroot`, which has no libc, no shell and a non-root user. The first attempt used `distroless/cc` (glibc): it was 70.4 MB unpacked, mostly libc6, libssl and libstdc++ that Lumen doesn't use, so it broke the 50 MB budget. The static image measured on arm64, 2026-11-25:
  - 28.6 MB unpacked, 7.8 MB compressed (30.2 MB after adding image decoding for blurhash)
  - 19.8 MiB RAM at idle
- **musl's allocator** is slow under concurrent load, so musl builds use `mimalloc` as the global allocator (`cfg(target_env = "musl")` only; native desktop and dev builds keep the system allocator). CI enforces the size budget on the unpacked image.

## Consequences

- Upgrading any major version above may need code changes. Each one is isolated to one crate.
- The Alpine builder installs `cmake` and `perl` for aws-lc (TLS). Switching reqwest to the `ring` provider would drop that requirement if build time becomes a problem.
- The linux/amd64 image is only built in CI (QEMU). The arm64 image was verified locally.
