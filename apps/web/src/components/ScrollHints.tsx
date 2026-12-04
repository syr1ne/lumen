// Rows of cells that scroll sideways when they don't all fit (the view strip,
// the reader toolbar). An edge with more cells beyond it fades and shows a
// small chevron that slides the row; a mouse wheel scrolls it sideways too.

import { onCleanup } from "solid-js";
import { reduceMotion } from "../lib/prefs";
import { Icon } from "./Icon";

/**
 * Watch a sideways-scrolling row (call from its `ref`): marks it with
 * `data-more-start` / `data-more-end` while cells are cut off on that side.
 */
export function scrollHints(row: HTMLElement): void {
  const update = () => {
    const max = row.scrollWidth - row.clientWidth;
    const at = Math.abs(row.scrollLeft);
    row.toggleAttribute("data-more-start", max > 1 && at > 1);
    row.toggleAttribute("data-more-end", max > 1 && at < max - 1);
  };
  // Most mice only scroll up and down: turn that into sideways here.
  const wheel = (e: WheelEvent) => {
    if (e.ctrlKey || Math.abs(e.deltaY) <= Math.abs(e.deltaX)) return;
    if (row.scrollWidth - row.clientWidth <= 1) return;
    row.scrollLeft += e.deltaMode === 1 ? e.deltaY * 16 : e.deltaY;
    e.preventDefault();
  };
  row.addEventListener("scroll", update, { passive: true });
  row.addEventListener("wheel", wheel, { passive: false });
  // Cells come and go (settings, the open entry) and the pane resizes.
  const resized = new ResizeObserver(update);
  resized.observe(row);
  const changed = new MutationObserver(update);
  changed.observe(row, { childList: true, subtree: true });
  queueMicrotask(update);
  onCleanup(() => {
    row.removeEventListener("scroll", update);
    row.removeEventListener("wheel", wheel);
    resized.disconnect();
    changed.disconnect();
  });
}

/** The chevron at one end of a row; shown only while cells are cut off there. */
export function ScrollHint(props: { side: "start" | "end" }) {
  return (
    <button
      type="button"
      class="scroll-hint"
      data-side={props.side}
      tabIndex={-1}
      aria-hidden="true"
      onClick={(e) => {
        const row = e.currentTarget.parentElement;
        if (!row) return;
        // Either kind of reduced motion: the app's setting or the system's.
        const smooth = !reduceMotion() && !matchMedia("(prefers-reduced-motion: reduce)").matches;
        row.scrollBy({
          left: (props.side === "end" ? 1 : -1) * row.clientWidth * 0.7,
          behavior: smooth ? "smooth" : "auto",
        });
      }}
    >
      <Icon name="chevron" size={14} />
    </button>
  );
}
