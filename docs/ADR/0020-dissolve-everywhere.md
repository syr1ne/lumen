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
- **Cheaper frames:**
  - The canvas draws in cells (a whole divisor of the block, about a
    quarter of it) and the page scales it up with `image-rendering:
    pixelated`: blocks stay crisp, shrink in about quarters and drift in
    small steps, with 16 times fewer canvas pixels to clear, fill and
    composite.
  - Blocks in place, when the element can't show them itself (it was
    removed, or a swap), sit in a one-pixel-per-block layer drawn in one
    `drawImage`, not one rectangle each.
  - The element's mask, whose every change restyles and repaints the whole
    element, is set at most every 25 ms (every other frame); blocks are
    drawn by the mask's time, so nothing doubles or goes missing.
  - Up to 4,500 blocks (was 6,000) and blocks no larger than 14 px: a
    reader pane at 1440 × 900 gets 12–14 px blocks instead of 10, a list
    pane 10–12.
  - Canvases and the sampling canvas are reused; a tiny capture runs once
    while the page is idle so the first real one isn't the slow one.
  - Sampling reads a box's position before its styles (off-screen rows of
    a long list cost no style reads), one border read for borderless
    boxes, and stops after 8 ms (was 14).

## Consequences

- Initial JS grows by 2.8 KB gzip (161.9 → 164.7 KB: the helpers and the wiring). Measurements are in docs/PERFORMANCE.md.
- A closing in-flow element (a folder's rows, the find bar) holds its space
  for 250 ms, inert; the rows below move once it is gone.
- The sample is as approximate as before (ADR 0019). Drift moves in steps
  of a cell (a quarter block), which reads as part of the pixel look.
- Settings off or reduced motion: everything mounts and unmounts exactly as
  before, the drawer slides again.
