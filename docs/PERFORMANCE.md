# Performance budgets

Budgets Lumen is held to, how each is checked, and the latest measurement. CI enforces the ones marked **CI**; the rest are checked by hand at the end of each milestone until the benchmark suite (M7) automates them.

| What | Budget | How it's checked | Latest (2026-11-25, M6) |
|---|---|---|---|
| Web UI first load (WASM + JS + CSS, gzipped) | **< 1.2 MB** | **CI** (`web` job) | ≈ 1.08 MB: 1,075,604 bytes (WASM 1,047 KB, JS 13 KB, CSS 15 KB) |
| Docker image (linux/amd64, unpacked) | **< 50 MB** | **CI** (`docker` job) | 45.4 MB: 47,580,848 bytes (arm64 build, local, M6; was 45.9 MB at M5) |
| Server memory at idle (Docker, empty library) | < 40 MiB | by hand (`docker stats`) | ≈ 20 MiB |
| Timeline with 100,000 entries | same scroll cost as 100 | design: virtualised list + keyset pages (ADR 0004/0005) | — |
| Opening a list (first page of 60) | < 50 ms server time on 100k entries | by hand, M7 benchmark | — |
| Full-text search | < 100 ms on 100k entries | by hand, M7 benchmark | — |
| End-to-end test suite | < 2 min | **CI** (`e2e` job, informational) | ≈ 36 s locally (28 tests, including the sign-in setup) |

## History

- **M2:** first-load budget set at 600 KB gzipped (bundle 522 KB).
- **M3:** the new views pushed the bundle to 652 KB; building with `--cfg erase_components` brought it back to 540 KB (ADR 0005).
- **M4 (start):** the rules editor took it to 592 KB, and the remaining M4 screens (lists, inboxes, integrations, feed manager, Spotlight) don't fit under 600 KB. `wasm-opt -Oz --converge` gained nothing. Options were raising the budget, code-splitting with cargo-leptos (replacing trunk), or a separate management bundle. The budget was raised to **800 KB**: Lumen is self-hosted, the bundle is cached after the first visit, and splitting can be revisited in M7 when the tooling allows it without changing the build tool.

- **M4 (end):** lists, inboxes, integrations, notifications, Spotlight, the feed manager and Discover brought it to about 793 KB, with roughly 26 KB of headroom. The options for M5 were code splitting with Leptos `#[lazy]` (via a wasm-split build step or cargo-leptos) or a higher budget; the budget was raised to **1.2 MB** (1,258,291 bytes in CI), keeping one trunk bundle. Splitting can be revisited in M7.

- **M5:** the AI settings, chat panel (history, tool steps, mentions and shortcuts typeahead, attachments), summary card, translation, read aloud and semantic search took the bundle to about 1.00 MB; highlights, transcription and MCP sign-in brought it to 1.02 MB, leaving roughly 238 KB under the 1.2 MB budget. Markdown for chat and summaries is rendered on the server, so no Markdown renderer ships in the bundle. M6 (desktop) adds little UI; M7's remaining settings screens are where splitting or another budget decision may come up again.
- **M6:** the sign-in and setup screen, Settings › Account and › Users, and the desktop bridge (menu commands, deep links, badge, Desktop settings) took the bundle to 1.08 MB, about 183 KB under the budget. Sign-in costs one Argon2id hash (default parameters: 19 MiB, 2 passes) per attempt, run off the async threads; authenticated requests cost one indexed lookup of the token's SHA-256 and at most one write a minute per session. The desktop app adds no work to the server; in local mode the same server runs in-process.
- **Semantic search** scans stored vectors (exact similarity). At 768 dimensions that reads about 3 KB per entry: roughly 30 MB for 10,000 indexed entries per query, well under a second on an SSD. It's measured by hand until the M7 benchmarks; ADR 0008 explains why there is no vector extension.

## How to measure

```bash
(cd crates/web && trunk build --release)
for f in crates/web/dist/*.{wasm,js,css}; do printf '%s ' "$f"; gzip -9c "$f" | wc -c; done
docker build -t lumen . && docker image inspect lumen --format '{{.Size}}'
```
