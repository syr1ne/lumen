// How the timeline's virtualizer sizes its rows.

import { measureElement, type Virtualizer } from "@tanstack/solid-virtual";

/**
 * The virtualizer's `measureElement`: rows are measured in the DOM, except
 * in a fixed grid (videos, square pictures), where every row is the size
 * the grid gives it.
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
  fixedGrid: () => boolean,
): (
  el: HTMLElement,
  entry: ResizeObserverEntry | undefined,
  instance: Virtualizer<HTMLDivElement, HTMLElement>,
) => number {
  return (el, entry, instance) =>
    fixedGrid()
      ? instance.options.estimateSize(instance.indexFromElement(el))
      : measureElement(el, entry, instance);
}
