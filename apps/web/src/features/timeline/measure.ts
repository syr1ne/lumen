// How the timeline's virtualizer sizes its rows.

import { measureElement, type Virtualizer } from "@tanstack/solid-virtual";
import type { CardLayout } from "./Cards";

// List rows are all one height, by kind, never measured: measured rows
// re-used for other entries (a refetch, new entries) could keep a stale
// height and overlap, and their heights varied with the text. Each is the
// most its content takes (styles: app.css .entry-row, media.css
// .episode-status), plus a little; the rest is blank below, and anything
// longer is clipped (timeline.css [data-fixed-rows]).

/**
 * An article-style row: padding 2 × 10, the meta line 12, gap 5, a title
 * of two lines 2 × 19.5 (15 px × 1.3), gap 5, a summary of two lines
 * 2 × 18.85 (13 px × 1.45), the rule 1: 119.7.
 */
export const LIST_ROW = 122;
/** Phones: the same with a one-line summary (app.css), 18.85 less: 100.85. */
export const PHONE_LIST_ROW = 103;
/**
 * The Videos category as a list, its title only: padding 20, meta 12, gap
 * 5, title 39, rule 1 = 77; the thumbnail (64, also capped there when
 * shown at its own shape) with padding and rule: 85.
 */
export const VIDEO_LIST_ROW = 86;
/**
 * An Audio row: an article-style row and the episode's line under it (gap
 * 5, margin 2, the Played badge 16, its progress bar on a line of its own
 * 8 + 2): about 152.
 */
export const AUDIO_ROW = 154;
/** A date header (timeline.css .date-header). */
export const HEADER_ROW = 40;

/**
 * Layouts whose rows are all the size the layout gives them (not
 * measured): the Videos and Audio grids, and the lists of rows (Articles,
 * and any category shown as a list). Social posts, the Pictures masonry
 * and Notifications are measured.
 */
export function fixedSizeLayout(layout: CardLayout): boolean {
  return layout === "videos" || layout === "audio-grid" || layout === "list" || layout === "audio";
}

/**
 * The virtualizer's `measureElement`: rows are measured in the DOM, except
 * in a fixed layout (`fixedSizeLayout`: the Videos and Audio grids, lists
 * of rows), where every row is the size the layout gives it.
 *
 * Measuring a row also leaves it watched by the virtualizer's
 * ResizeObserver, and rows stay mounted when the list changes. After a list
 * of rows (Articles) the same rows become a grid's (Videos), and for a
 * frame they still fill the pane's whole width (the pane's new width isn't
 * known yet): a tile three rows tall. Reported back as a measurement, that
 * height would be cached for the row, and a grid row is drawn at its cached
 * height, so it stayed: the first row of tiles, then three rows of nothing
 * (lu-3na; WebKit reports that frame, Chromium the next one).
 */
export function rowMeasurer(
  fixedSize: () => boolean,
): (
  el: HTMLElement,
  entry: ResizeObserverEntry | undefined,
  instance: Virtualizer<HTMLDivElement, HTMLElement>,
) => number {
  return (el, entry, instance) =>
    fixedSize()
      ? instance.options.estimateSize(instance.indexFromElement(el))
      : measureElement(el, entry, instance);
}
