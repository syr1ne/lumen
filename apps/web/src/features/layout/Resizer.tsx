// Resizable panes (legacy main.rs:137-146, 219-277): drag the rule between
// the sidebar and the list, or between the list and the reader; arrow keys
// move it (Shift for big steps), Home / End go to the limits, a double
// click puts it back. Widths are per device (they depend on the screen) and
// mirror with the sidebar side.

import { createSignal } from "solid-js";
import { t } from "../../i18n";
import { readPref, writePref } from "../../lib/storage";
import { uiZoom } from "../../lib/uiZoom";

interface PaneSize {
  min: number;
  max: number;
  fallback: number;
}

export const SIDEBAR_SIZE: PaneSize = { min: 200, max: 420, fallback: 300 };
export const LIST_SIZE: PaneSize = { min: 300, max: 640, fallback: 420 };

export function clampWidth(size: PaneSize, width: number): number {
  return Math.round(Math.min(size.max, Math.max(size.min, width)));
}

/**
 * The width a key asks for, or undefined for other keys. `sign` is 1 when
 * the pane grows to the right (sidebar on the left), -1 when it grows to the
 * left (sidebar on the right).
 */
export function keyWidth(size: PaneSize, width: number, key: string, shift: boolean, sign: 1 | -1) {
  const step = shift ? 40 : 10;
  switch (key) {
    case "ArrowRight":
      return clampWidth(size, width + step * sign);
    case "ArrowLeft":
      return clampWidth(size, width - step * sign);
    case "Home":
      return size.min;
    case "End":
      return size.max;
    default:
      return undefined;
  }
}

/** A saved pane width (per device); `undefined` for the layout's own. */
function paneWidth(name: string, size: PaneSize) {
  const read = () => {
    const v = readPref(name);
    return typeof v === "number" && Number.isFinite(v) ? clampWidth(size, v) : undefined;
  };
  const [get, set] = createSignal<number | undefined>(read());
  return [
    get,
    /** `live`: while dragging, shown but saved only when the drag ends. */
    (v: number | undefined, live = false) => {
      set(v);
      if (!live) writePref(name, v);
    },
  ] as const;
}

export const [sidebarWidth, setSidebarWidth] = paneWidth("device.sidebarWidth", SIDEBAR_SIZE);
export const [listWidth, setListWidth] = paneWidth("device.listWidth", LIST_SIZE);

/** The rule people drag: a vertical separator over a pane's edge. */
export function Resizer(props: {
  pane: "sidebar" | "list";
  side: "left" | "right";
  width: number | undefined;
  onWidth: (w: number | undefined, live?: boolean) => void;
}) {
  const size = () => (props.pane === "sidebar" ? SIDEBAR_SIZE : LIST_SIZE);
  // The sidebar grows away from its side; the list grows towards the reader.
  const sign = (): 1 | -1 => (props.side === "left" ? 1 : -1);
  let el: HTMLDivElement | undefined;
  const pane = () =>
    el?.parentElement?.querySelector<HTMLElement>(
      props.pane === "sidebar" ? ":scope > .sidebar" : ":scope > .timeline",
    );
  // Widths are CSS pixels. With an interface size other than 100% the page is
  // zoomed, so on-screen measures (bounding boxes, pointer moves) differ by
  // that scale: use the pane's CSS width, and convert pointer movement.
  const current = () => props.width ?? pane()?.offsetWidth ?? size().fallback;
  const onPointerDown = (e: PointerEvent) => {
    if (e.button !== 0 || !el) return;
    e.preventDefault();
    const startX = e.clientX;
    const start = current();
    const k = uiZoom(pane() ?? undefined) || 1;
    el.setPointerCapture(e.pointerId);
    el.dataset.dragging = "";
    let last: number | undefined;
    // Saved once, when the drag ends (not on every pointer move).
    const move = (ev: PointerEvent) => {
      last = clampWidth(size(), start + ((ev.clientX - startX) / k) * sign());
      props.onWidth(last, true);
    };
    const up = () => {
      if (last !== undefined) props.onWidth(last);
      el?.removeEventListener("pointermove", move);
      el?.removeEventListener("pointerup", up);
      el?.removeEventListener("pointercancel", up);
      if (el) delete el.dataset.dragging;
    };
    el.addEventListener("pointermove", move);
    el.addEventListener("pointerup", up);
    el.addEventListener("pointercancel", up);
  };
  return (
    // biome-ignore lint/a11y/useSemanticElements: a focusable, movable separator has no HTML element (<hr> can't take focus or keys).
    <div
      ref={el}
      role="separator"
      tabIndex={0}
      class="pane-resizer"
      data-pane={props.pane}
      aria-orientation="vertical"
      aria-label={props.pane === "sidebar" ? t("layout.resize_sidebar") : t("layout.resize_list")}
      aria-valuemin={size().min}
      aria-valuemax={size().max}
      aria-valuenow={Math.round(props.width ?? size().fallback)}
      title={t("layout.resize_hint")}
      onPointerDown={onPointerDown}
      onDblClick={() => props.onWidth(undefined)}
      onKeyDown={(e) => {
        const next = keyWidth(size(), current(), e.key, e.shiftKey, sign());
        if (next === undefined) return;
        e.preventDefault();
        e.stopPropagation();
        props.onWidth(next);
      }}
    />
  );
}
