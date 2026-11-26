# ADR 0004: Web frontend

- Status: superseded by [ADR 0014](0014-rebuild-architecture.md) (rebuild architecture)
- Date: 2026-11-25

## Decisions

- **Leptos 0.8 (CSR).** Leptos 0.9 was still a release candidate, so we use the stable line. The UI is client-side rendered and talks only to the HTTP API. That keeps one code path for the web build and the Tauri shell (M6).
- **Shared `lumen-types` crate.** All API types live in a serde-only crate that compiles to `wasm32`. sqlx and utoipa derives sit behind the `sqlx` and `openapi` features. Server and UI therefore cannot drift apart.
- **trunk 0.21.14, pinned.** trunk 0.22 needs rustc 1.96.1; the project's toolchain is 1.95. CI and Docker install the same version. trunk fetches `wasm-bindgen` and `wasm-opt` from their official releases at build time. The prebuilt `wasm-bindgen` needs glibc ≥ 2.38, so the Docker UI stage uses Debian trixie (bookworm's glibc 2.36 is too old); the final image is still the static distroless one.
- **WASM build profile `web-release`:**
  - `opt-level = "z"`, `panic = "abort"`, no `strip`, because wasm-bindgen needs the `target_features` section. wasm-opt strips afterwards.
  - wasm-opt is given the feature set Rust 1.95 enables by default for wasm32: bulk memory, sign-ext, nontrapping-fptoint, mutable globals, reference types and multivalue.
  - Fat LTO (`opt-level = "s"` was tried and came out 16% bigger).
  - Initial bundle after M2: about 522 KB gzipped (WASM 505 KB, JS 9 KB, CSS 8 KB), against a budget of 600 KB at the time (raised to 800 KB during M4 and to 1.2 MB before M5, see docs/PERFORMANCE.md), which CI enforces. After M3 it is about 540 KB (WASM 519 KB, JS 11 KB, CSS 11 KB), thanks to building with `--cfg erase_components` (see ADR 0005). Lazy-loading the settings and dialog code (and later AI chat) is the next lever if the budget gets tight.
- **Tailwind CSS v4 via npm**, pinned with a lockfile and run as a trunk `pre_build` hook. The look is defined with CSS custom properties (design tokens) and component classes in `style/input.css`, so the visual identity lives in one file. Text colours meet WCAG AA in both themes.
- **Strict CSP kept.** trunk injects one inline `<script type="module">` that loads the WASM. Rather than allow `'unsafe-inline'`, `lumen-server` hashes each inline script in `index.html` and adds `'sha256-…'` sources. It recomputes when the file changes, so a new UI build needs no restart.
- **State.** One `App` struct of signals in context. Every local action (read, star, read later, mark all read, rename, move) updates the UI first and calls the API in the background. Failures roll back and show a toast. Server-Sent Events drive live updates: bursts are coalesced into one tree reload, and new entries appear behind a "N new entries" pill rather than shifting the list.
- **Virtualised timeline.** Rows have a fixed height (92 px). Only visible rows plus a margin above and below are in the DOM, and pagination is keyset-based. So 100k-entry lists cost the same as 100. M3 generalises this to grids and masonry (ADR 0005).
- **Views.** As in Folo, each feed belongs to one of the six views. The sidebar shows only that view's feeds; folders whose feeds are all in other views are hidden, while empty folders show everywhere. `GET /api/entries` accepts `view` together with `feed_id` or `folder_id`.
- **Drag and drop** uses native HTML5 events. Dropping on the top or bottom quarter of a row places the item before or after it; the middle of a folder means "into". Cmd/Ctrl-click selects several items to move together. Sort values are midpoints between neighbours, and cycles are rejected both in the UI and by the server.

- **Command registry.** Every action is one entry in `commands.rs`, with an id, title, category, default keys and handler. The palette, the keyboard handler and the shortcut sheet all read it. Rebinding (M7) will map keys onto these ids.
- **Settings.** UI preferences (`UiSettings`) live on the server, so all devices share them. They apply instantly and are saved after a short debounce. Feed and media settings save explicitly because the server validates them. Every group can be reset, and every setting can be found from the palette ("Settings: …").
- **Undo.** Unsubscribe and folder deletion hide the item at once and commit after a 6-second undo window. ⌘Z or the toast's Undo button cancels. Undo actions are plain `Arc` closures rather than Leptos `Callback`s: a callback belongs to the component that created it, so one created in a context menu died with the menu. That broke undo until browser testing caught it.
- **Routing.** History API paths (`/{view}/folder/{id}/entry/{id}` and so on). Changing lists pushes a history entry; opening an entry replaces it, so Back isn't flooded.
- **Timeline layout.** Date headers make rows uneven, so the list keeps precomputed row offsets and finds the visible window by binary search.

## Remaining limitations

- There's no PWA manifest or service worker yet (M7).
- Code splitting is still to do (see the bundle note above).
