# ADR 0005: Views, media and the audio player

- Status: accepted
- Date: 2026-11-25

## Context

Milestone 3 adds the Social, Pictures, Videos, Audio and Notifications views, a lightbox, an audio player and per-view reader layouts. The list must stay fast with thousands of entries, media must not leak more to third parties than necessary, and listening progress should follow the user across devices without accounts.

## Decisions

- **One layout engine, four shapes.** `timeline.rs` turns the entry list into positioned boxes for the current view: fixed-height rows (Articles 92 px, Audio 96 px, Notifications 58 px, with optional date headers), a grid (Videos 16:9, Pictures square) or masonry (Pictures). Only boxes near the viewport are rendered. Masonry heights come from the image dimensions the server probes (M1), so tiles don't jump as images load; unknown sizes get 4:3.
- **Social posts flow instead.** Post heights depend on text, images and fonts, so they can't be predicted. Social cards render in normal flow with `content-visibility: auto`, which lets the browser skip off-screen posts. Lists grow by 60 entries per page, so the DOM stays modest; measuring and re-positioning cards was rejected as jumpy and complex.
- **Post bodies only when needed.** `GET /api/entries?include_content=true` adds each entry's sanitised HTML (the Social view uses it). Other views keep the light summaries.
- **Wide layout.** Pictures and Videos always use the full width, and the `wide_mode` setting extends that to every view. In a wide list, entries open in a quick-look window (the same reader component), and the main reader isn't mounted at all, so nothing renders or plays twice. The URL only includes `/entry/{id}` while quick look shows it.
- **Collections keep the article list.** Starred, Read later, History, Search and Everything mix views, so they always use the row layout.
- **Lightbox above everything.** It is a separate overlay (not a dialog), so it can open from quick look. It browses the whole stream in Pictures and Videos, owns the keyboard while open, shows the blurhash or preview first and falls back to the preview with a Retry button if the full image fails. Downloads go through the image proxy with `?download=1`, which makes the response same-origin with `Content-Disposition: attachment`.
- **Video embeds are privacy-friendly and sandboxed.** YouTube uses `youtube-nocookie.com`, Vimeo gets `dnt=1`, Bilibili uses its player page. All run in iframes with `sandbox="allow-scripts allow-same-origin allow-presentation allow-popups"`. Nothing third-party loads until the user presses play (lists show proxied thumbnails). Direct video files play in a `<video>` element; hover previews are only used for direct files, never for embeds.
- **One audio element for the app.** `player.rs` owns a single `<audio>` element outside the component tree, so playback continues across navigation. The Media Session API (called through `js_sys::Reflect`, because web-sys only exposes it behind an unstable flag) wires OS media keys and lock-screen controls.
- **Playback positions live on the server.** `PUT /api/entries/{id}/playback` stores position, duration and completion in a `playback` table. The client saves every 15 s while playing, on pause, on close and on page hide; lists and entries return `play_position` / `play_completed_at`, so progress bars and "Resume from …" work on any device. Finishing (or getting within 5 s of the end) marks the episode played; finished episodes start over.
- **Transcripts are fetched by the server.** `<podcast:transcript>` links are parsed into attachments (`rel: "transcript"`, timed formats preferred). `GET /api/entries/{id}/transcript` fetches the file once with the media client (bounded to 8 MB), parses WebVTT, SRT, Podcasting 2.0 JSON, HTML or plain text, merges three-word captions into readable chunks, and caches the result in a `transcripts` table. Fetching server-side avoids CORS problems and keeps the reader's IP away from transcript hosts.
- **Blurhash is decoded in the browser.** A small decoder (no dependency) renders a 24×18 placeholder to a canvas data URL, cached per hash.
- **Smaller WASM with type-erased components.** The new views pushed the release bundle to 652 KB gzipped, over the 600 KB budget. Building with `--cfg erase_components` (set for `wasm32` in `.cargo/config.toml`) makes Leptos views `AnyView` instead of deeply nested generic types: the WASM dropped to 519 KB gzipped (about 540 KB in total with JS and CSS), and builds got faster. The runtime cost is an extra dynamic dispatch per view, which isn't measurable here.
- **Tab order is a setting.** `view_order` and `hidden_views` in `UiSettings` drive the sidebar tabs, number keys and Tab cycling. Articles is always first and can't be hidden.

## Consequences

- Social lists don't virtualise; a user who scrolls through thousands of posts in one session keeps them in the DOM (cheap thanks to `content-visibility`, but not free).
- Transcripts generated by speech recognition (Whisper) are M5; Lumen only shows transcripts that feeds publish.
- Tailwind generates utility classes for any class name it finds in the source, so component classes must not reuse utility names (`inline`, `block`, `flex`…): `article-meta inline` silently became `display: inline` until it was renamed.
