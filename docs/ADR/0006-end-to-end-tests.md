# ADR 0006: End-to-end tests

- Status: accepted
- Date: 2026-11-25

## Decisions

- **Playwright (TypeScript) in `e2e/`.** The brief asks for Playwright. It is the only part of the project that isn't Rust; it lives in its own folder with its own pinned `package.json` and lockfile and never ships in the app or the Docker image.
- **Chromium only for now.** WebKit (Safari, and Tauri on macOS) and Firefox can be added as projects later; M6 (Tauri) is the natural point.
- **Real server, fake internet.** Each run starts `lumen-server` with an empty data folder (`scripts/e2e-server.sh`) plus `e2e/fixtures-server.mjs`, a dependency-free Node server that generates RSS, Media RSS, podcast feeds (a WAV tone with range requests, cover art, a WebVTT transcript), PNG images of known sizes and OPML. Tests never reach the network, so they are deterministic and run in CI.
- **One server, unique data per test.** Tests run one at a time against the same server; every test subscribes to feeds with its own random seed, so titles never collide and no reset step is needed. Tests that change reader preferences reset them afterwards (`POST /api/settings/ui/reset`).
- **Setup through the API, behaviour through the UI.** Tests create fixtures with API calls when the creation flow isn't what's being tested, then drive the UI as a user would (roles, labels, keyboard) and cross-check the result through the API.
- **CI.** The `e2e` job reuses the UI built by the `web` job, builds the server, installs Chromium and uploads the HTML report and traces when something fails. The Docker job waits for it.

## Bugs the first run found

- Sidebar tree items rendered a literal `attr:aria-level` attribute, so assistive tech never got the nesting level.
- Searching from a list that showed the same entries reused rows rendered before the search snippets arrived, so matches weren't highlighted; search highlights also lingered after leaving a search.
