// The grid's motion (ADR 0022): a Video or Audio card tilts toward the
// pointer over its accent plate, which slides out on the far side (depth:
// the card rises toward the pointer, the plate stays behind), with a glare
// where the pointer is; a long title scrolls on hover. This
// sets the CSS variables and classes; media.css draws it. Nothing moves
// with the "Animate grid tiles" switch off, with Reduce motion (the app's or
// the system's), or without a mouse.

import { onCleanup } from "solid-js";
import { gridMotion, reduceMotion } from "../../lib/prefs";

/** The most a card turns, in degrees: around its width (x) and height (y). */
const MAX_RX = 7;
const MAX_RY = 9;
/** How far the pointer moves the plate, in pixels (media.css: away from it). */
const MAX_SHIFT = 6;

const round = (n: number) => Math.round(n * 100) / 100;
const clamp01 = (n: number) => (Number.isFinite(n) ? Math.min(1, Math.max(0, n)) : 0.5);

export interface Tilt {
  /** rotateX / rotateY, degrees: the side under the pointer comes forward. */
  rx: number;
  ry: number;
  /** The pointer's pull, pixels (the plate moves the opposite way). */
  px: number;
  py: number;
  /** Where the glare is, percent of the card. */
  gx: number;
  gy: number;
}

/** The tilt for a pointer at (`x`, `y`) on a card `width` × `height` (its own pixels). */
export function tiltVars(x: number, y: number, width: number, height: number): Tilt {
  const nx = clamp01(x / width) - 0.5;
  const ny = clamp01(y / height) - 0.5;
  return {
    rx: round(ny * 2 * MAX_RX),
    ry: round(-nx * 2 * MAX_RY),
    px: round(nx * 2 * MAX_SHIFT),
    py: round(ny * 2 * MAX_SHIFT),
    gx: round((nx + 0.5) * 100),
    gy: round((ny + 0.5) * 100),
  };
}

// Parsed once: motionOn runs on every pointer move over a tile.
const query = (q: string) => (typeof matchMedia === "function" ? matchMedia(q) : undefined);
const reducedQuery = query("(prefers-reduced-motion: reduce)");
const fineQuery = query("(pointer: fine)");

/** Whether grid tiles may move now. */
export function motionOn(): boolean {
  return gridMotion() && !reduceMotion() && !reducedQuery?.matches && !!fineQuery?.matches;
}

const VARS = ["--rx", "--ry", "--px", "--py", "--gx", "--gy"] as const;

/**
 * Pointer handlers for a card's wrap (call inside the card's component).
 * Moves are applied once a frame; leaving lets the card settle back.
 */
export function tiltHandlers() {
  let frame = 0;
  let target: HTMLElement | undefined;
  let at = { x: 0, y: 0 };
  const apply = () => {
    frame = 0;
    if (!target?.isConnected) return;
    const r = target.getBoundingClientRect();
    const v = tiltVars(at.x - r.left, at.y - r.top, r.width, r.height);
    const s = target.style;
    s.setProperty("--rx", `${v.rx}deg`);
    s.setProperty("--ry", `${v.ry}deg`);
    s.setProperty("--px", `${v.px}px`);
    s.setProperty("--py", `${v.py}px`);
    s.setProperty("--gx", `${v.gx}%`);
    s.setProperty("--gy", `${v.gy}%`);
    target.dataset.tilting = "";
  };
  const reset = (el: HTMLElement) => {
    cancelAnimationFrame(frame);
    frame = 0;
    for (const name of VARS) el.style.removeProperty(name);
    delete el.dataset.tilting;
  };
  onCleanup(() => cancelAnimationFrame(frame));
  return {
    onPointerMove: (e: PointerEvent) => {
      if (e.pointerType !== "mouse" || !motionOn()) return;
      target = e.currentTarget as HTMLElement;
      at = { x: e.clientX, y: e.clientY };
      if (!frame) frame = requestAnimationFrame(apply);
    },
    onPointerLeave: (e: PointerEvent) => reset(e.currentTarget as HTMLElement),
  };
}

/** Pixels a second a long title scrolls at, and the pause at each end. */
const SPEED = 40;
const PAUSES = 2.4;

/**
 * Scrolls a title (`.tile-title` around one `.marquee`) right to left and
 * back while the card is hovered or focused, when it is cut off.
 */
export function startMarquee(title: HTMLElement | undefined): void {
  if (!title || !motionOn()) return;
  const inner = title.firstElementChild as HTMLElement | null;
  if (!inner) return;
  const shift = inner.scrollWidth - inner.clientWidth;
  if (shift <= 2) return;
  title.style.setProperty("--shift", `${shift}px`);
  title.style.setProperty("--dur", `${(shift / SPEED + PAUSES).toFixed(2)}s`);
  title.classList.add("scrolling");
}

export function stopMarquee(title: HTMLElement | undefined): void {
  title?.classList.remove("scrolling");
}
