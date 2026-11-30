# ADR 0022: Grid or list, per category

- Status: accepted
- Date: 2026-11-29
- Builds on: [ADR 0018](0018-categories-and-hidden-feeds.md) (categories),
  [ADR 0005](0005-views-and-media.md) (views and media)

## Context

Social, Pictures and Videos had one layout each (posts, a picture grid, a
video grid, all filling the area with no reader column); Audio was a list
of episodes. Pictures had a masonry button, a square-grid alternative (an
account setting and a folder setting) and a "pictures only" switch to hide
the captions. The owner asked (2026-11-29) for a single grid or list choice
on every one of these categories instead, a YouTube-like grid for Audio,
and a hover effect on video tiles.

## Decision

- **One button.** In Social, Pictures, Videos and Audio (a category, a
  feed or folder of one, or a collection within it) the list's toolbar has
  a button where the masonry one was: "Show as a list", or "Show as a
  grid" ("Show as posts" for Social). Its icon shows what a click shows.
  The `timeline.layout` command does the same; Articles and Notifications
  have no other layout.
- **The grid** is each category's own layout, as before, filling the area
  (entries open in quick look over it): Social's posts, Pictures in
  masonry without captions (each picture keeps its shape), the Videos
  grid, and Audio's new grid.
- **Audio's grid**, as on a video site: every episode in the same 16:9
  frame (its own picture, else the feed's, else a tint of the accent
  colour), a square play button that plays it in the player (the accent
  colour on hover and while it plays), its length, "Played" when finished,
  a bar for how far along a started one is, and the title below, which
  opens the entry. The grid is Audio's default.
- **The list** is the Articles layout: rows with the text and a
  thumbnail, beside the reader. Audio's list keeps its play covers and
  episode status. Pictures' list still lists only entries with a picture.
- **Rows of one height** (owner request, 2026-11-30): measured rows varied
  with their text, and rows re-used for other entries (a refetch, new
  entries) could keep a stale height and overlap. Every list row is now one
  height by kind, set and never measured (`measure.ts`): an article-style
  row has room for the meta line, a two-line title and a two-line summary
  (130 px, blank below when shorter); the Videos category as a list shows
  titles only (94 px); Audio's rows add the episode's line (162 px). The
  text starts at the top and anything longer is clipped, so a row can't
  spill into the next. Social posts, the Pictures masonry and Notifications
  are still measured.
- **Cards** (owner request, 2026-11-30): a Video or Audio tile is a box,
  the picture on top and a one-line title below (Videos add the feed and
  time), on an **accent plate** that peeks out behind it, with an even
  12 px gutter. Under a mouse the card **tilts toward the pointer** (up to
  7° / 9°) and lifts, the plate slides out on the far side as the card
  rises, and a glare follows the pointer; keyboard focus lifts it without
  the tilt. A **long title scrolls** right to left and back while the card
  is hovered or focused, else it is cut with an ellipsis. **Pictures** just
  lift a little. `features/timeline/tilt.ts` turns the pointer into CSS
  variables; `media.css` ("Grid cards") draws it.
- **One switch**, Settings › Appearance › Lists › "Animate grid tiles" (on
  by default; synced as `gridMotion`): off, the cards stay still (plate
  peeking, titles cut), and only their colours answer the pointer. Reduce
  motion (the app's or the system's) and touch screens behave the same.
  It replaces the short-lived "Grid tiles: Subtle / Card" choice.
- **Remembered per category, synced:** the `listCategories` preference
  (the categories shown as a list), saved to the account like the others.
- **Removed:** the square Pictures grid (Settings › Appearance and Edit
  folder's Pictures layout), the "pictures only" switch and the masonry
  command. The server keeps `folders.pictures_layout`; the client no longer
  reads or writes it.

## Consequences

- Audio opens as a grid: an episode opens in quick look over it, with the
  same show notes, transcript and player buttons as the reader.
- A folder that had chosen the square grid now shows masonry like any
  other.
