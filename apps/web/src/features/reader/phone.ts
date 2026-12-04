// Phones: what the reader shares with the bottom bar (features/reader/
// ReadingBar.tsx), which sits outside it in the layout's grid: whether the
// bar is out of the way while reading, how far the article is read, and the
// open article's state that the More sheet shows. Also the swipe gestures:
// right goes back to the list, left on to the next entry.

import { createSignal } from "solid-js";

/** The bar slides away while scrolling down; back on scrolling up or at the end. */
export const [readingBarHidden, setReadingBarHidden] = createSignal(false);
/** How far the article is read, 0 to 1 (the thin line on top). */
export const [readProgress, setReadProgress] = createSignal(0);

/** The open article, for the More sheet. */
export interface ReaderInfo {
  /** The full text is on screen instead of the feed's. */
  full: boolean;
  /** Enough headings for a table of contents. */
  hasToc: boolean;
}
export const [readerInfo, setReaderInfo] = createSignal<ReaderInfo>({ full: false, hasToc: false });

/**
 * The bar's next state after a scroll: hidden when moving down past the
 * top, shown when moving up, near the top or at the end. Small moves keep
 * it as it is. `undefined`: no change (the last position stays).
 */
export function barAfterScroll(s: {
  top: number;
  last: number;
  height: number;
  view: number;
}): boolean | undefined {
  const atEnd = s.top + s.view >= s.height - 24;
  if (atEnd || s.top < 80) return false;
  if (Math.abs(s.top - s.last) <= 8) return undefined;
  return s.top > s.last;
}

/** 0 to 1: how much of the article has scrolled past. */
export function progressOf(top: number, height: number, view: number): number {
  const range = height - view;
  if (range <= 0) return 1;
  return Math.min(1, Math.max(0, top / range));
}

/** Where a swipe starts counts as the screen's edge (the back gesture). */
export const EDGE = 28;
/** How far the finger travels before a swipe is decided on release. */
export const SWIPE_COMMIT = 90;
/** How far it moves before the direction is decided. */
const SWIPE_SLOP = 12;

/**
 * Whether a move is a horizontal swipe: clearly sideways (twice as far as
 * up or down). `undefined` while it's too short to tell.
 */
export function swipeAxis(dx: number, dy: number): "x" | "y" | undefined {
  if (Math.abs(dx) < SWIPE_SLOP && Math.abs(dy) < SWIPE_SLOP) return undefined;
  return Math.abs(dx) > 2 * Math.abs(dy) ? "x" : "y";
}

/**
 * Whether the finger is on something that scrolls sideways (a wide table,
 * code, a strip of pictures): swipes there are its own, whichever way it
 * can still scroll, so reaching its end never turns into leaving the
 * article. Only a swipe from the screen's edge goes back from there.
 */
export function inSideScroller(target: EventTarget | null, stop: Element | null): boolean {
  let el = target instanceof Element ? target : null;
  while (el && el !== stop) {
    if (el instanceof HTMLElement && el.scrollWidth > el.clientWidth + 1) {
      const overflow = getComputedStyle(el).overflowX;
      if (overflow === "auto" || overflow === "scroll") return true;
    }
    el = el.parentElement;
  }
  return false;
}
