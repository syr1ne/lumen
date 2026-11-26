# ADR 0012: Post-M7 UI fixes: layout side, Shorts, instant first paint, popular sites

- Status: accepted
- Date: 2026-11-26

## Context

The owner asked for ten fixes after M7: a layout-side setting, a YouTube Shorts
filter, a theme button that changes on every click, scrolling articles, image
zoom, a faster first load, a simpler sidebar, an expand/collapse-all button, a
one-line transcript mode and following popular sites that have no RSS. This
records the decisions and the causes that were found.

## Causes found

- **Theme button:** the button cycled system → dark → light. On a device that is
  already dark, "system" and "dark" look the same, so the first click changed
  nothing. The icon also showed a moon for "system" on a light device.
- **Articles didn't scroll** (three-pane layout, desktop and tablet): the page
  grid had one implicit `auto` row. A grid item's automatic minimum height is
  its content height, so the row grew to the full article (14,572 px in a
  860 px window) and the body's `overflow: hidden` cut it off. The reader's own
  scroll area never overflowed. The timeline was spared only because its
  scroller uses `contain: strict`. Fix: `grid-template-rows: minmax(0, 1fr)` and
  `min-height: 0` on the panes. Quick look and the phone layout were not
  affected.
- **x.com, instagram.com:** not the network guard. The pages are sign-in walls
  or script-only apps with no feed links, so discovery found nothing, and a
  direct preview tried to parse HTML as a feed ("no root element"). RSSHub has
  routes for both, but the public instance refuses them (404 for X, 403 for
  Instagram): they need an instance that has the site's credentials set up.

## Decisions

- **Layout side:** `ui.layout_side`, `right` by default as requested, `left` for
  the previous arrangement. "Right" mirrors the chrome: the panes go sidebar →
  list → reader from the right, the resizers work in the mirrored direction,
  the corner tools and mini player follow the sidebar, the reader toolbar's two
  groups swap, and the chat panel and AI button move to the free side so they
  don't cover the sidebar. Only the order flips (`direction: rtl` on the grid,
  reset to `ltr` on every pane), so text stays left to right and left-aligned.
  Headers keep the title on the left and actions on the right. The side is also
  remembered on the device so the first paint, before the settings arrive, is
  already on the right side.
- **Shorts detection:** a `youtube.com/shorts/<id>` link. YouTube's own channel
  feeds link Shorts that way; they carry no duration, and every video claims
  640×390 (40 of 122 YouTube entries in the test data were Shorts, all found by
  address). For other feeds, a vertical video of three minutes or less counts
  when the feed gives both size and duration. The filter runs in SQL
  (`hide_shorts` on `/api/entries`), so pages stay full. Hidden by default; the
  Shorts button in Videos (and Settings › General) shows them, saved in
  `ui.show_shorts`. Unread counts still include Shorts.
- **Instant first paint:** no new store. The page reads the service worker's
  existing API cache (the offline cache from ADR 0011) directly, shows the saved
  tree, settings, first list page and article, then the normal network-first
  request replaces them (stale-while-revalidate). The clearing rules stay the
  same: on a 401, on sign-in and on sign-out. The page also writes an owner
  marker (`/__lumen/owner`, the user id) and only reads answers under its own
  marker. A different marker drops the cache before use, so another account's
  data is never shown. The cache is capped at 32 MB and 600 answers (oldest
  dropped first, sizes recorded per answer), and answers over 4 MB aren't kept.
  The sign-in check (`/api/auth/status`) is never answered from the cache.
  Timings are in PERFORMANCE.md.
- **Sidebar:** Lists, Inboxes and Smart folders left the sidebar. The features
  stay, unchanged, in a new **Settings › Collections** tab (open, edit, copy
  links, delete) and in the command palette. Nothing was deleted.
- **Expand / collapse all:** one button next to "New folder". It expands when
  any folder is closed, otherwise collapses; its icon, label and `data-next`
  say which comes next (Shift+E / Shift+C in the palette).
- **Image zoom:** images open fitted to the screen. Zoom ranges ×1 to ×8 with
  buttons, the wheel, trackpad pinch (a wheel event with Ctrl), two-finger touch
  pinch, double-click (×2.5 ↔ fit) and `+` / `−` / `0`. The spot under the
  pointer stays put. A zoomed image pans by dragging, limited so it always
  covers the centre. While zoomed, swipes pan instead of changing images and a
  click doesn't close the viewer.
- **Transcript:** `ui.transcript_mode`, `line` by default: only the cue being
  spoken, found by binary search on the playback time (seeking updates it at
  once), with a short fade-and-rise on change that the reduced-motion settings
  turn off. `full` keeps the earlier list view.
- **Popular sites:** `lumen_core::sites` maps profile addresses. X, Instagram,
  Threads, TikTok and Telegram go to RSSHub routes on the configured instance.
  Bluesky, Reddit and Medium go to their own feeds. Facebook and LinkedIn get "can't
  be followed" (no feeds, no route that works without signing in). Routes are
  stored as `rsshub://…`, so changing the instance keeps working. When the
  instance refuses, the error names the site and the instance and says that X
  and Instagram need an instance with credentials. The SSRF guard is unchanged.
  Every fetch still goes through it, and no new service is contacted: native
  feeds are ordinary feed URLs, and routes use the existing RSSHub setting.

## Not done

- Safari's own `gesture*` pinch events aren't handled. Chrome, Edge and
  Firefox report trackpad pinch as Ctrl+wheel, which is; in Safari the
  buttons, double-click and keys still work.
- Opening an article link on a phone still shows the list first (unchanged from
  before).
