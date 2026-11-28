# Performance budgets

Budgets Lumen is held to, how each is checked, and the latest measurement. `scripts/check.sh` enforces the rebuild's ones marked **check.sh** (there is no hosted CI); the rest are checked by hand at the end of each milestone. The database budgets are timed by `cargo run --release -p lumen-db --example bench` (`crates/db/examples/bench.rs`), which fails when a budgeted median is over its budget.

## Rebuild (`apps/`, ADR 0014)

| What | Budget | How it's checked | Latest (2026-11-27, after legacy parity) |
|---|---|---|---|
| Web client initial JS (scripts `index.html` loads, gzipped) | **≤ 200 KB** | **check.sh** (`pnpm check:size`) | 148.4 KB after the legacy-parity work (116.5 KB when Chinese and Japanese strings moved to on-demand chunks of about 13 KB each, down from 140.8 KB; 83.9 KB at the pre-merge review). English is bundled as the fallback; dialogs, settings tabs, the feed manager, the full-screen player and other secondary screens are lazy chunks; the desktop-only Tauri API is a separate 1 KB chunk |
| First paint from cache | ≤ 300 ms | by hand: Playwright, median of 7 reloads, navigation start → first timeline row | 44 ms with a warm HTTP cache and a local server (before B11). Since B11 the service worker's cache gives the session and the sidebar before the API answers (`lib/offline/seed.ts`, at most 150 ms spent looking); the first list page and an opened article still wait for the API unless the network fails. Not re-measured after B11. |
| Timeline scrolling at 10,000 entries | 60 fps | by hand: Playwright, all 10,000 entries loaded, scrolled top to bottom over 600 animation frames | median frame 16.7 ms, p95 17.6 ms, worst 20.4 ms; about 30 rows in the DOM at any time (TanStack Virtual). Chromium, Apple-silicon Mac. |
| End-to-end suite | < 2 min | **check.sh** (`scripts/check.sh e2e`, informational) | 1.5 min locally (58 tests) after the legacy-parity work; 16 s at 15 tests |
| Timeline first page (server) | < 50 ms | by hand: `EXPLAIN ANALYZE` on a generated library of 200,000 entries | 37 ms; the existing indexes serve it, so no new one was added |
| Library (subscriptions with unread counts) | < 50 ms | by hand: as above | 40 ms, after counting read and hidden entries per feed in one pass (was 950 ms) |
| Grid picture (thumbnail through the server) | — (measured, no budget) | by hand: release server, `curl` of `/api/v1/proxy/image?…&w=` against a local origin | a 4032 × 1812 JPEG of 2,285,879 bytes: 12,433 bytes at `w=320`, 25,577 at `w=480` (≈ 75 ms to fetch, decode, downscale and encode on an Apple-silicon Mac; 1–4 ms from the disk cache after that). A 1440-pixel 405,049-byte JPEG: 12,405 bytes at 320. Before (2026-11-28), Pictures tiles loaded originals: 0.8–2.7 MB from Instagram, 1.2–3.4 s each |

## Legacy build (tag `legacy-v0`)

| What | Budget | How it's checked | Latest (2026-11-26, after M7) |
|---|---|---|---|
| Web UI first load (WASM + JS + CSS, gzipped) | **< 1.5 MB** | **CI** (`web` job) | ≈ 1.17 MB: 1,169,508 bytes (one bundle; translations load separately; +2.7 KB for the iPhone touch fixes) |
| Warm reload: subscriptions, first list page and an opened article on screen | — (measured, no budget) | by hand: Playwright, median of 7, through a proxy adding 300 ms to every API call (see History) | tree 357 ms, list 362 ms, article 369 ms (before the cache: 669, 964 and 983 ms) |
| Docker image (linux/amd64, unpacked) | **< 50 MB** | **CI** (`docker` job) | 46.1 MB: 48,298,130 bytes (arm64 build, local, after M7; 45.4 MB at M6) |
| Server memory at idle (Docker, empty library) | < 40 MiB | by hand (`docker stats`) | ≈ 20 MiB |
| Timeline with 100,000 entries | same scroll cost as 100 | design: virtualised list + keyset pages (ADR 0004/0005); **CI** (`Benchmarks` job) times page 100 of 60, held to the 50 ms list budget | page 100 of 60: 2.8 ms (Apple-silicon Mac, release build) |
| Opening a list (first page of 60) | < 50 ms server time on 100k entries | **CI** (`Benchmarks` job, `lumen-db` `bench` example) | unread, all: 2.8 ms; one feed: 0.7 ms; one folder: 0.7 ms (M7, Apple-silicon Mac, release build) |
| Full-text search | < 100 ms on 100k entries | **CI** (`Benchmarks` job, `lumen-db` `bench` example) | common word (40k hits): 44.6 ms; two words (9.7k hits): 17.7 ms; rare word: 1.0 ms; a word in every entry ("the", not enforced): 105 ms (M7, Apple-silicon Mac, release build) |
| End-to-end test suite | < 2 min | **CI** (`e2e` job, informational) | ≈ 66 s locally (38 tests, including sign-in, offline reading, both layout sides and phone width) |

## History

- **M2:** first-load budget set at 600 KB gzipped (bundle 522 KB).
- **M3:** the new views pushed the bundle to 652 KB; building with `--cfg erase_components` brought it back to 540 KB (ADR 0005).
- **M4 (start):** the rules editor took it to 592 KB, and the remaining M4 screens (lists, inboxes, integrations, feed manager, Spotlight) don't fit under 600 KB. `wasm-opt -Oz --converge` gained nothing. Options were raising the budget, code-splitting with cargo-leptos (replacing trunk), or a separate management bundle. The budget was raised to **800 KB**: Lumen is self-hosted, the bundle is cached after the first visit, and splitting can be revisited in M7 when the tooling allows it without changing the build tool.

- **M4 (end):** lists, inboxes, integrations, notifications, Spotlight, the feed manager and Discover brought it to about 793 KB, with roughly 26 KB of headroom. The options for M5 were code splitting with Leptos `#[lazy]` (via a wasm-split build step or cargo-leptos) or a higher budget; the budget was raised to **1.2 MB** (1,258,291 bytes in CI), keeping one trunk bundle. Splitting can be revisited in M7.

- **M5:** the AI settings, chat panel (history, tool steps, mentions and shortcuts typeahead, attachments), summary card, translation, read aloud and semantic search took the bundle to about 1.00 MB; highlights, transcription and MCP sign-in brought it to 1.02 MB, leaving roughly 238 KB under the 1.2 MB budget. Markdown for chat and summaries is rendered on the server, so no Markdown renderer ships in the bundle. M6 (desktop) adds little UI; M7's remaining settings screens are where splitting or another budget decision may come up again.
- **M6:** the sign-in and setup screen, Settings › Account and › Users, and the desktop bridge (menu commands, deep links, badge, Desktop settings) took the bundle to 1.08 MB, about 183 KB under the budget. Sign-in costs one Argon2id hash (default parameters: 19 MiB, 2 passes) per attempt, run off the async threads; authenticated requests cost one indexed lookup of the token's SHA-256 and at most one write a minute per session. The desktop app adds no work to the server; in local mode the same server runs in-process.
- **M7 (start):** the budget was raised to **1.5 MB** (1,572,864 bytes in CI) before the remaining settings, reader extras and languages, again keeping one trunk bundle instead of splitting (the owner's choice). Translations load at run time from `/locales/<lang>.json` and don't count towards the bundle.
- **M7 (end):** appearance settings, reader extras, rebindable shortcuts, the About and welcome screens, the offline bridge and the translation layer took the bundle to 1.15 MB, about 425 KB under the budget. The Chinese and Japanese catalogs (89 and 108 KB, about 32–33 KB compressed) are fetched only when that language is chosen. Static files now carry Cache-Control: hashed build files are immutable for a year, everything else is revalidated.
- **M7:** the database benchmark (`crates/db/examples/bench.rs`, CI `Benchmarks` job) builds 100,000 generated entries in 200 feeds and 6 folders in a temporary WAL database, then times each query 20 times after 3 warm-up runs and reports median and p95. Its first run missed the list budget: timelines sort by `COALESCE(published_at, inserted_at), id`, which no index matched, so the All timeline and folders read and sorted all of a user's entries (unread, all: 65 ms; one folder: 61 ms; page 100: 80 ms). Migration 0011 adds `(user_id, COALESCE(published_at, inserted_at) DESC, id DESC)` and the same on `feed_id`; the per-feed index keeps the planner from walking the user index for a single feed. Afterwards: 2.8 ms, 0.7 ms and 4.6 ms. Search ranks every match, so its cost grows with the number of matches: a word in 40% of entries takes 45 ms, and a word in every entry about 105 ms, over the budget; that case is reported but not enforced. Also measured, without a budget: inserting runs at about 2,300 entries/s (dedupe lookup, insert and FTS trigger per entry), 100,000 entries take 229 MB on disk with the search index, and marking a feed of 3,276 unread entries read takes 120–220 ms.
- **After M7 (hardening pass):** deep pages now add a plain `sort_ts <= cursor` bound beside the row-value comparison, so SQLite seeks on the sort index instead of walking from the top (page 100: 4.6 → 2.8 ms). Three `entries` indexes made redundant by the M7 sort indexes were dropped (migration 0012), shrinking a 100k-entry database from 229 to 222 MB. Marking a scope read now commits once instead of once per 500 entries.
- **After M7 (UI fixes, ADR 0012):** the page now paints the subscriptions, settings, first list page and opened articles from the service worker's API cache, then refreshes them from the network. Measured with Playwright on the dev library (41 feeds, 7,132 entries): a warm reload of a feed (`/articles/feed/22`) and of a long article, median of 7 runs, with a local proxy adding 300 ms to every API request to stand in for a server across the internet. Before → after: subscriptions 669 → 357 ms, first list page 964 → 362 ms, article text 983 → 369 ms. What's left is start-up plus the one sign-in check (`/api/auth/status`), which is never answered from the cache. With no added delay both builds paint in 50–70 ms, so the cache costs nothing on a local server. The cache is capped at 32 MB and 600 answers (single answers over 4 MB aren't kept); each answer records its size, and the oldest go first. The Shorts filter adds one `LIKE` on the address and, only for entries whose media lists a duration, a JSON walk, and only in the Videos view. Bundle: 1,146,728 → 1,166,844 bytes (+20 KB) for the layout side, Shorts toggle, Collections tab, image zoom, the one-line transcript and the cache reads.
- **Semantic search** scans stored vectors (exact similarity). At 768 dimensions that reads about 3 KB per entry: roughly 30 MB for 10,000 indexed entries per query, well under a second on an SSD. It's measured by hand until the M7 benchmarks; ADR 0008 explains why there is no vector extension.

## How to measure

```bash
(cd crates/web && trunk build --release)
for f in crates/web/dist/*.{wasm,js,css}; do printf '%s ' "$f"; gzip -9c "$f" | wc -c; done
# First paint with a slow server: serve a build through a proxy that delays
# /api by 300 ms, then time the first .entry-row / .prose with Playwright
# (MutationObserver from addInitScript; warm reloads, median of 7).
docker build -t lumen . && docker image inspect lumen --format '{{.Size}}'
cargo run --release -p lumen-db --example bench -- --entries 100000   # add --keep to keep the database for EXPLAIN QUERY PLAN
```
