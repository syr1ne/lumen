import { Virtualizer } from "@tanstack/solid-virtual";
import { describe, expect, it } from "vitest";
import { fixedSizeLayout, rowMeasurer } from "./measure";

const ROW = 214;

/** A four-lane grid of 40 tiles whose rows are measured by `rowMeasurer(() => fixed)`. */
function grid(fixed: boolean) {
  const scroller = document.createElement("div");
  const v = new Virtualizer<HTMLDivElement, HTMLElement>({
    count: 40,
    lanes: 4,
    estimateSize: () => ROW,
    getScrollElement: () => scroller,
    scrollToFn: () => {},
    observeElementRect: (_, cb) => cb({ width: 1150, height: 800 }),
    observeElementOffset: (_, cb) => cb(0, false),
    measureElement: rowMeasurer(() => fixed),
  });
  v._willUpdate();
  return v;
}

/** A rendered row that the DOM says is `height` tall (a tile filling the pane's width). */
function row(index: number, height: number): HTMLElement {
  const el = document.createElement("div");
  el.dataset.index = String(index);
  Object.defineProperty(el, "offsetHeight", { value: height });
  document.body.append(el);
  return el;
}

const entry = (el: HTMLElement, height: number) =>
  ({
    target: el,
    borderBoxSize: [{ blockSize: height, inlineSize: 1150 }],
  }) as unknown as ResizeObserverEntry;

describe("row measuring", () => {
  it("a fixed grid keeps its rows' size whatever the DOM reports", () => {
    const v = grid(true);
    // The rows of a list just before, still watched, one frame at full width.
    for (let i = 0; i < 8; i++) v.measureElement(row(i, 801));
    for (let i = 0; i < 8; i++)
      v.resizeItem(i, v.options.measureElement(row(i, 801), entry(row(i, 801), 801), v));
    expect(v.getTotalSize()).toBe(10 * ROW);
    const m = v.measurementsCache;
    expect(m[0]?.size).toBe(ROW);
    // The second row of tiles starts right under the first: no gap.
    expect(m[4]?.start).toBe(ROW);
  });

  it("other lists are measured in the DOM", () => {
    const v = grid(false);
    v.measureElement(row(0, 801));
    expect(v.getTotalSize()).toBe(801 + 9 * ROW);
    expect(v.measurementsCache[0]?.size).toBe(801);
    expect(v.options.measureElement(row(1, 120), entry(row(1, 120), 120), v)).toBe(120);
  });

  it("rows of a list are fixed like the grids; posts, masonry and notifications are measured", () => {
    for (const layout of ["list", "audio", "videos", "audio-grid"] as const) {
      expect(fixedSizeLayout(layout)).toBe(true);
    }
    for (const layout of ["social", "pictures", "notifications"] as const) {
      expect(fixedSizeLayout(layout)).toBe(false);
    }
  });

  it("follows the layout as it changes", () => {
    let fixed = false;
    const measure = rowMeasurer(() => fixed);
    const v = grid(false);
    const el = row(2, 801);
    expect(measure(el, entry(el, 801), v)).toBe(801);
    fixed = true;
    expect(measure(el, entry(el, 801), v)).toBe(ROW);
  });
});
