# Lumen

A self-hosted RSS reader for you or a small group. Run one Lumen server; read
in the browser, in the desktop app (Windows, macOS, Linux), and later in
native Android and iOS apps. Every feature is included and nothing costs
money.

- **Feeds:** RSS, Atom and JSON Feed. Paste a site or a profile on a popular
  site and Lumen finds the feed, or use RSSHub routes on your own RSSHub. OPML
  import and export keep your folders.
- **Reading:**
  - **Views:** Articles, Social, Pictures, Videos (YouTube Shorts are optional)
    and Audio.
  - **Media:** a podcast player with transcripts that follow along, a lightbox,
    and full text from the original page.
  - **State and search:** read, star and read later, plus search, including
    Chinese and Japanese.
- **Automation:** rules that mark read, star, save, hide, notify or rewrite
  new entries; smart folders (saved searches); lists of feeds you can share
  with a public link, as a page, an RSS feed or OPML.
- **Comfort:**
  - Layouts: three panes, wide, and phone.
  - Keyboard shortcuts and a command palette.
  - Live updates.
  - The interface in English, 简体中文 and 日本語.
- **Accounts:** the first account is the admin; then registration is open,
  invite-only (the default) or closed. Each browser and device signs in
  separately and can be signed out from Settings.

## Run the server

From the repository root (where `docker-compose.yml` is):

```bash
echo "LUMEN_DB_PASSWORD=$(openssl rand -hex 24)" > .env
docker compose up -d
```

Open http://localhost:8080 and create the first account; it becomes the
admin. The image contains the server and the web client; PostgreSQL (with
pgvector) runs next to it. To reach Lumen from other machines, put a reverse
proxy with TLS in front and set `LUMEN_PUBLIC_URL` and `LUMEN_TRUST_PROXY`.
Every setting is listed in [apps/server/README.md](apps/server/README.md).

## Desktop app

Build it from [apps/desktop](apps/desktop/README.md) (installers are built
by hand; see its Release section). On first start it asks for your
server's address; your sign-in is kept in the system keychain.

## Moving in

Export OPML from your old reader and import it under Settings › Library;
see [docs/MIGRATING.md](docs/MIGRATING.md).

## Develop

| Folder | What | Checks |
|---|---|---|
| `apps/server` | Rust: Axum, sqlx, PostgreSQL | `cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test` (with `DATABASE_URL` pointing at PostgreSQL) |
| `apps/web` | TypeScript, SolidJS, Vite | `pnpm install && pnpm check:api && pnpm typecheck && pnpm lint && pnpm test && pnpm check:locales && pnpm build && pnpm check:size`; end to end: [apps/web/e2e](apps/web/e2e/README.md) |
| `apps/desktop` | Tauri 2 shell around the web client | the server's checks (needs `apps/web/dist`) |
| `apps/android`, `apps/ios` | Native apps, not started | |

The server and its clients meet at one file, `apps/server/openapi.json`,
generated from the server code. Read [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md)
for how it fits together, [docs/FEATURES.md](docs/FEATURES.md) for what is
done, [docs/PERFORMANCE.md](docs/PERFORMANCE.md) for the budgets and
[docs/ADR](docs/ADR) for the decisions. The first build (Leptos web UI,
SQLite, an embedded-server desktop app) is the tag `legacy-v0`;
[ADR 0014](docs/ADR/0014-rebuild-architecture.md) explains the rebuild.

## License

MIT OR Apache-2.0.
