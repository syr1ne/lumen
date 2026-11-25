# ADR 0004: Web frontend

- Status: accepted
- Date: 2026-11-25

## Decisions

- **Leptos 0.8 (CSR).** Leptos 0.9 was still a release candidate, so we use the stable line. The UI is client-side rendered and talks only to the HTTP API. That keeps one code path for the web build and the Tauri shell (M6).
- **Shared `lumen-types` crate.** All API types live in a serde-only crate that compiles to `wasm32`. sqlx and utoipa derives sit behind the `sqlx` and `openapi` features. Server and UI therefore cannot drift apart.
- **trunk 0.21.14, pinned.** trunk 0.22 needs rustc 1.96.1; the project's toolchain is 1.95. CI and Docker install the same version. trunk fetches `wasm-bindgen` and `wasm-opt` from their official releases at build time. The prebuilt `wasm-bindgen` needs glibc ≥ 2.38, so the Docker UI stage uses Debian trixie (bookworm's glibc 2.36 is too old); the final image is still the static distroless one.
- **WASM build profile `web-release`:**
  - `opt-level = "z"`, `panic = "abort"`, no `strip`, because wasm-bindgen needs the `target_features` section. wasm-opt strips afterwards.
  - wasm-opt is given the feature set Rust 1.95 enables by default for wasm32: bulk memory, sign-ext, nontrapping-fptoint, mutable globals, reference types and multivalue.
  - Initial bundle: about 372 KB gzipped (WASM 356 KB, JS 9 KB, CSS 7 KB), against a budget of 600 KB, which CI enforces.
- **Tailwind CSS v4 via npm**, pinned with a lockfile and run as a trunk `pre_build` hook. The look is defined with CSS custom properties (design tokens) and component classes in `style/input.css`, so the visual identity lives in one file. Text colours meet WCAG AA in both themes.
- **Strict CSP kept.** trunk injects one inline `<script type="module">` that loads the WASM. Rather than allow `'unsafe-inline'`, `lumen-server` hashes each inline script in `index.html` and adds `'sha256-…'` sources. It recomputes when the file changes, so a new UI build needs no restart.
- **State.** One `App` struct of signals in context. Every local action (read, star, read later, mark all read, rename, move) updates the UI first and calls the API in the background. Failures roll back and show a toast. Server-Sent Events drive live updates: bursts are coalesced into one tree reload, and new entries appear behind a "N new entries" pill rather than shifting the list.
- **Virtualised timeline.** Rows have a fixed height (92 px). Only visible rows plus 8 above and below are in the DOM, and pagination is keyset-based. So 100k-entry lists cost the same as 100.
- **Views.** As in Folo, each feed belongs to one of the six views. The sidebar shows only that view's feeds; folders whose feeds are all in other views are hidden, while empty folders show everywhere. `GET /api/entries` accepts `view` together with `feed_id` or `folder_id`.
- **Drag and drop** uses native HTML5 events. Dropping on the top or bottom quarter of a row places the item before or after it; the middle of a folder means "into". Cmd/Ctrl-click selects several items to move together. Sort values are midpoints between neighbours, and cycles are rejected both in the UI and by the server.

## Known gaps (tracked in PARITY.md as M2 todo)

- Not yet built:
  - settings UI (group by date, dim read, mark read on scroll or hover, sort order, thumbnail ratio)
  - full-text extraction
  - edit-feed dialog
  - "Move to…" picker
  - shareable URL routes
  - undo for unsubscribe
  - Tab to switch views
- PWA manifest and service worker (planned for M7).
