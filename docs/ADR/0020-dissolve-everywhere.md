# ADR 0020: The pixel dissolve in more places, and cheaper

- Status: accepted
- Date: 2026-11-28
- Builds on: [ADR 0019](0019-pixel-dissolve.md) (the pixel dissolve)

## Context

The owner asked for the dissolve in many more places (bead lu-rzg): the
timeline when the list changes, Settings sections, menus, the small bars
(find, selection, contents, podcast player), the narrow layout's panes and
drawer, the full-screen player, the welcome panel and banners, the command
palette (left out by ADR 0019 because people type into it at once) and the
sidebar's folders and categories as they open and close. Frequent areas
are to be short (about 250 ms); switching quickly (holding a key through
tabs, opening and closing a menu) must not animate at all. They also
reported that switching tabs quickly jitters, so speed is part of the task.

## Decision

- **One place for timing** (`WAVES` in `lib/boxyWave`): `quick` (250 ms)
  for lists, Settings, menus, bars, folders, the palette and panes;
  dialogs, the viewer and opened articles keep 320–460 ms; the full-screen
  player and the welcome panel 400 ms.
- **The rapid-switch rule** (`calm.ts`, tested): every trigger goes through
  `waveTrigger(area)`, which ends what still runs in that area and lets the
  new one animate only if the area was quiet for 300 ms. Each trigger
  counts, so holding a key stays instant until people pause. Dialogs, the
  viewer, toasts and opened articles follow it too.
- **Three shapes** (`solid.ts`), chosen per area:
  - *Overlays* (menus, the palette and other dialogs, the selection bar,
    the full-screen player, the safe-mode banner, the reconnecting pill,
    the drawer): captured as they close, removed at once, the canvas
    carries on alone. Nothing moves underneath, so nothing is covered.
  - *In normal flow* (the find bar, the contents list, the player bar, the
    welcome panel, the version banner, folder, category and site-group
    rows): `createPresence` keeps the element mounted and inert until its
    blocks are gone, then unmounts it. What follows doesn't move up under
    the ash; it moves once, when the ash is gone. The sidebar's keyboard
    cursor skips inert rows.
  - *Swaps* (the timeline when its scope changes, Settings sections, the
    narrow list/reader switch): `swapWave` captures the old content from a
    computation that runs before the page changes, draws it as ash from
    the capture alone (`detached`), and brings the new content in in the
    same box once it is there (the list waits for its first rows). A
    scroll, key or tap shows the new list at once.
- **Appear on change, not on mount:** folders, bars and banners appear when
  they open, never when the page loads with them open.
- **The palette** appears too: the mask leaves the input focused and typing
  works from the first key (checked in WebKit and Chromium).
- **One route for all lists.** The reader's list paths were separate routes
  with the same component, so every switch between All and a category
  built the whole layout (sidebar, list, reader) again: the tab-switch
  jitter people saw, with or without the dissolve. They are now one route
  with several paths; the layout stays.
- **Cheaper frames** (superseded by the flipbook below; kept for the
  record): quarter-block cells scaled up with `image-rendering:
  pixelated`, a one-pixel-per-block layer for blocks in place, the mask
  set every 25 ms, at most 4,500 blocks of at most 14 px, reused canvases,
  an idle warm-up. Measured in headless Chromium only.

### Smoothness in the macOS app (lu-c0z)

The owner found the 08:24 build smooth and everything since laggy.
Measured in a real WKWebView (a small native host with its own,
non-persistent data store, so nothing touches the installed app) at 1470 ×
891, 2×, interface 90 %, dark theme, and with the screen itself recorded
(ScreenCaptureKit), not only `requestAnimationFrame`:

- **The owner's Mac runs in Low Power Mode** (`pmset -g`: `lowpowermode 1`,
  on battery and on power). WebKit then gives a page 30 animation frames a
  second: every rAF interval was 33 ms, in both old and new engines. A
  canvas redrawn per frame can't be smoother than that; a 250 ms wave is
  seven or eight pictures. The compositor isn't throttled: a CSS or Web
  Animations opacity/transform animation reached the screen at 60 fps,
  even with the main thread busy 40 ms out of every 60.
- **The dissolve then runs while the app works.** Since lu-rzg it plays
  on tab switches, where the new list is built in the same moments: rAF
  intervals of 60–100 ms during an Articles → Videos switch, so a quick
  wave showed two to four pictures. The 08:24 build had the same engine
  speed but only animated dialogs, the viewer, toasts and opened articles,
  where nothing else happens at the same time.
- WKWebView has no setting to lift the Low Power Mode throttling
  (`WKPreferences` features checked: `PreferPageRenderingUpdatesNear60FPS`
  and the others change nothing; there is no rendering-update throttling
  key), and lifting it would spend the battery the owner chose to save.

Decision:

- **A flipbook played by the compositor** (`flipbook.ts`). All frames of
  a run (60 a second: 15 for 250 ms) are drawn when it starts, one canvas
  pixel per cell (a quarter block), into one canvas (an atlas, in columns
  of frames). A frame-sized box above everything shows one frame at a
  time: one Web Animation on the atlas's `transform`, linear, with hard
  cuts made of repeated offsets (`steps()` would run on the main thread).
  The ash moves at 60 fps under Low Power Mode and keeps moving while the
  main thread builds the next list; no per-frame work is left on the main
  thread except the element's mask.
- **Frames are written as pixels**, not drawn: WebKit sends every canvas
  call to the GPU process, and a few thousand rectangles per frame cost
  more than writing the frame's words in JavaScript and one
  `putImageData`. Blocks in place are kept from frame to frame and copied
  in one go. Sprite blocks (cross-origin pictures, which can't be read)
  are still drawn one by one on their way; in place, the whole sprite is
  drawn once per frame through a mask of them.
- **The first frames before the next paint, the rest just after**: at
  least 6 frames (100 ms) and up to 6 ms in the task that starts the wave,
  the rest in the next tasks, 4 ms at a time. Atlases are kept at their
  size between runs (giving a canvas new pixels cost 10–70 ms per run in
  WebKit) and let go after 8 s without runs.
- **The element keeps its crisp part**, through the mask as before, now
  set from the animation's own clock, at most every 30 ms. The main thread
  can be late: an appearing block stays drawn for 3 frames after it lands,
  and the element is revealed one frame ahead, under blocks about to land,
  so the crisp part never shows a hole. A disappearing element is hidden
  behind its blocks as they leave (a late mask only doubles a block for a
  frame, under itself). Removed elements and swaps have no mask at all.
- Blocks are now a whole number of cells (a multiple of 4 device pixels):
  at most 1 CSS pixel larger than before.
- The opened article's own rise (from transparent) hid it from the capture:
  it showed no ash at all, in every build since 08:24, and moved under the
  blocks. It now stays still while the wave runs, like dialogs.

## Consequences

- Initial JS grows by 2.8 KB gzip (161.9 → 164.7 KB: the helpers and the wiring), and 1.6 KB more for the flipbook. Measurements are in docs/PERFORMANCE.md.
- Starting a wave costs 2–6 ms more (the first frames); the input-to-paint
  time of a click stays within a few milliseconds of the old engine.
- An atlas holds every frame: up to about 12 MB for a window-sized viewer
  run, kept for 8 s after the last run (at most three).
- A closing in-flow element (a folder's rows, the find bar) holds its space
  for 250 ms, inert; the rows below move once it is gone.
- The sample is as approximate as before (ADR 0019). Drift moves in steps
  of a cell (a quarter block), which reads as part of the pixel look.
- Settings off or reduced motion: everything mounts and unmounts exactly as
  before, the drawer slides again.
