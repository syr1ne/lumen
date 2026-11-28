# ADR 0019: The pixel dissolve

- Status: accepted
- Date: 2026-11-28
- Builds on: [ADR 0014](0014-rebuild-architecture.md) (web client, bundle budget)

## Context

The owner asked for a reusable enter and exit effect (bead lu-qef): an
element breaks into crisp square blocks of "ash" that a random wave blows
away, or the blocks fly in and settle into it. Strictly pixelated (8–14 px
blocks, no blur), mostly grey with a hint of the element's own colours,
different every time, and a setting to turn it off. It has to work in
Safari and the macOS app's WKWebView, keep the initial JS under its 200 KB
budget, and never make the app feel slower.

The hard part is turning the element into blocks. Options weighed:

- **html2canvas** (MIT, about 45 KB gzip): re-implements CSS layout and
  painting, slow on big articles, unmaintained since 2022, and stops at
  colour functions it doesn't know (browsers report Lumen's `color-mix()`
  as `color(srgb …)`).
- **html-to-image** (MIT, about 7 KB gzip): clones the element with every
  computed style into an SVG `foreignObject`. Asynchronous, fetches every
  image and font again, and Safari is known to drop images in
  `foreignObject` on the first draw.
- **A built-in sampler.** A block shows one colour, so a rough repaint is
  enough: backgrounds, borders, text lines in their colour at the share of
  the line ink covers, images drawn as they are, into a canvas with one
  pixel per block.

## Decision

- **Built-in sampler, no library** (`lib/boxyWave/capture.ts`). It reads
  only computed styles and boxes, skips what's off screen or clipped, and
  runs synchronously in a few milliseconds (budget 14 ms or 2,500
  elements, then it keeps what it has). Being synchronous matters: a
  modal dialog can be captured and closed in the same task, so the page
  is usable at once and the canvas carries on alone. Images from other
  sites would taint the sample, so they go to a second canvas that is only
  drawn from (greyed with a `saturation` blend), never read.
- **Where the element still shows, it is the element.** While a block
  hasn't left (or has landed), the element shows its own pixels there
  through a CSS mask: one hard-stop gradient layer per row of blocks,
  opaque over each run. A mask, not `clip-path`, because clip-path also
  clips clicks and a dialog must close when its close button is clicked
  mid-animation. The canvas only draws blocks in flight. When the caller removes the element at once
  (dialogs, the viewer), the blocks the wave hasn't reached are drawn from
  the sample instead. The element's box is never changed.
- **Above everything:** the canvas is a manual popover, so it sits in the
  top layer above modal dialogs (z-index otherwise), with
  `pointer-events: none`.
- **Pure parts are separate and tested** (`wave.ts`): grid sizing with a
  6,000-block cap, sweep / radial / noise waves with jitter from an
  injectable random source, drift, stepped sizes and opacity, ash colours
  between the theme's `--bg` and `--fg`.
- **Where it runs:** every `Dialog` except the command palette (typed into
  at once), the image viewer, toasts, and an article opened in the reader
  (any scroll, key or tap shows it at once). Not timeline rows or anything
  that runs while scrolling. ([ADR 0020](0020-dissolve-everywhere.md)
  extends it to lists, menus, bars, panes, folders and the palette, and
  makes it cheaper.)
- **Off switch:** the synced `pixelDissolve` preference (Settings ›
  Appearance › Pixel dissolve animations, on by default). Reduce motion,
  the app's or the system's, also turns it off; then everything shows and
  hides as before, at once.

## Consequences

- +6.9 KB gzip of initial JS (it must be loaded to capture synchronously).
- The sample is approximate: shadows, gradients, background images and
  text inside form fields don't show in the blocks. At block size nobody
  sees the difference except in dialogs that are mostly plain surface.
- A closing dialog shows its not-yet-reached part as blocks rather than
  crisp for the fraction of a second the wave takes.
