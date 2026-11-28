// The pixel dissolve: an element breaks into square blocks of ash that a
// random wave blows away ('disappear'), or the blocks fly in and settle into
// it ('appear'). A canvas over the element draws the blocks; the element
// itself is never moved or resized, only masked (or hidden) while it runs.
// The wave maths is in wave.ts, the sampling in capture.ts.
//
// - Off with the "Pixel dissolve" setting, the app's "Reduce motion" or the
//   system's: it then resolves at once and the element just shows or hides.
// - 'disappear' captures synchronously, so the caller may remove the
//   element right after calling it; the blocks it hasn't reached yet are
//   then drawn from the capture. If the element stays, those parts are the
//   element itself, and it must be hidden or removed when the promise
//   resolves (its styles are put back just before).
// - A second call for the same element, the signal, a hidden page or an
//   error ends the running one at once.
// - `detached` disappears draw the element's look from the capture alone and
//   leave the element be: its content is being replaced in the same box (a
//   list swap), and an 'appear' on it may run at the same time.
// - Call sites take their timing from WAVES and go through waveTrigger(),
//   which applies the rapid-switch rule (calm.ts) per area.

import { pixelDissolve, reduceMotion } from "../prefs";
import { createCalm } from "./calm";
import { captureBlocks, parseColor } from "./capture";
import {
  ALPHA_LEVELS,
  alphaLevel,
  ashColor,
  blockProgress,
  type ColorMode,
  DRIFT,
  driftDirections,
  gridFor,
  hintAmount,
  inkRange,
  pickWave,
  type Rgb,
  rowRuns,
  SIZE_STEPS,
  sizeStep,
  travel,
  type WaveMode,
  waveDelays,
} from "./wave";

export type { ColorMode, WaveMode } from "./wave";

export interface BoxyWaveOptions {
  /** The blocks' side in CSS pixels (they grow on big areas to keep the count down). */
  blockSize?: number | undefined;
  /** Milliseconds. */
  duration?: number | undefined;
  colorMode?: ColorMode | undefined;
  /** Ends the animation at once (the element shows as it is). */
  signal?: AbortSignal | undefined;
  /**
   * 'disappear' only: the element's content is being replaced, not removed.
   * Everything is drawn from the capture, the element is left alone, and
   * other waves on it (the new content's 'appear') don't end this one.
   */
  detached?: boolean | undefined;
}

const DEFAULT_BLOCK = 10;
const DEFAULT_DURATION = 480;

/**
 * Every call site's timing, in one place. Frequent areas are short; big,
 * rare ones (dialogs, the viewer, an opened article) take longer.
 */
export const WAVES = {
  /** List swaps, Settings sections, menus, small bars, folders, the palette, narrow panes. */
  quick: { duration: 250 },
  /** Small bars and menus: a little finer, they are small. */
  quickSmall: { duration: 250, blockSize: 8 },
  dialogIn: { duration: 360 },
  dialogOut: { duration: 320 },
  viewerIn: { duration: 460, blockSize: 12 },
  viewerOut: { duration: 420, blockSize: 12 },
  article: { duration: 420 },
  toast: { duration: 400, blockSize: 8 },
  /** The full-screen player and the welcome panel. */
  large: { duration: 400 },
} as const satisfies Record<string, BoxyWaveOptions>;

const reducedQuery =
  typeof matchMedia === "function" ? matchMedia("(prefers-reduced-motion: reduce)") : undefined;

/** Whether boxyWave would animate now (the setting and both kinds of reduced motion). */
export function waveEnabled(): boolean {
  return (
    pixelDissolve() &&
    !reduceMotion() &&
    !reducedQuery?.matches &&
    typeof document !== "undefined" &&
    typeof requestAnimationFrame === "function"
  );
}

const running = new Map<Element, () => void>();
/** Detached disappears (not keyed by their element). */
const detachedRuns = new Set<() => void>();

/** Whether a wave runs on `el` or one of its ancestors (so a nested one can stay out). */
export function isWaving(el: Element | null | undefined): boolean {
  for (let node = el; node; node = node.parentElement) if (running.has(node)) return true;
  return false;
}

const calm = createCalm(() => performance.now());
const areaRuns = new Map<string, AbortController>();

/**
 * A trigger for area `key` (a list, the menu, a bar…): ends whatever still
 * runs there and says whether this one may animate: the setting and reduced
 * motion allow it, and the area has been quiet for RAPID_MS (otherwise it
 * shows at once). Pass `signal` to the area's boxyWave calls.
 */
export function waveTrigger(key: string): { animate: boolean; signal: AbortSignal; end: () => void } {
  areaRuns.get(key)?.abort();
  const run = new AbortController();
  areaRuns.set(key, run);
  const quiet = calm(key);
  return { animate: quiet && waveEnabled(), signal: run.signal, end: () => run.abort() };
}

/** Ends whatever runs in area `key` at once (the area shows its final state). */
export function endArea(key: string): void {
  areaRuns.get(key)?.abort();
}

let listening = false;
/** A hidden page gets no frames: end everything so nothing stays half done. */
function listen() {
  if (listening) return;
  listening = true;
  const endAll = () => {
    for (const end of [...running.values(), ...detachedRuns]) end();
  };
  addEventListener("pagehide", endAll);
  document.addEventListener("visibilitychange", () => {
    if (document.hidden) endAll();
  });
}

let maskPrefix: string | null | undefined;
/**
 * The mask properties' prefix ("" or "-webkit-"), or null without masks. A
 * mask shows the element's own pixels where no block is; unlike clip-path
 * it leaves clicks alone, so an appearing dialog can be closed at once.
 */
function masks(): string | null {
  if (maskPrefix !== undefined) return maskPrefix;
  const ok = (p: string) =>
    typeof CSS !== "undefined" && CSS.supports?.(`${p}mask-image`, "linear-gradient(#000, #000)");
  maskPrefix = ok("") ? "" : ok("-webkit-") ? "-webkit-" : null;
  return maskPrefix;
}

const canPopover = () => typeof HTMLElement.prototype.showPopover === "function";

function inTopLayer(el: Element): boolean {
  try {
    return el.matches(":modal, :popover-open");
  } catch {
    return el instanceof HTMLDialogElement && el.open;
  }
}

/** The part of `rect` on screen: inside the window and every scrolling or clipping parent. */
function visiblePart(el: HTMLElement, rect: DOMRect) {
  let left = Math.max(rect.left, 0);
  let top = Math.max(rect.top, 0);
  let right = Math.min(rect.right, innerWidth);
  let bottom = Math.min(rect.bottom, innerHeight);
  for (let node: HTMLElement | null = el; node && node !== document.body; node = node.parentElement) {
    const s = getComputedStyle(node);
    if (node !== el && (s.overflowX !== "visible" || s.overflowY !== "visible")) {
      const r = node.getBoundingClientRect();
      left = Math.max(left, r.left);
      top = Math.max(top, r.top);
      right = Math.min(right, r.right);
      bottom = Math.min(bottom, r.bottom);
    }
    // Fixed boxes and the top layer (modal dialogs) aren't clipped by their parents.
    if (s.position === "fixed" || inTopLayer(node)) break;
  }
  return right > left && bottom > top ? { left, top, right, bottom } : undefined;
}

/** The theme's background and text colours, for grey ash that matches it. */
function themeInk() {
  const root = getComputedStyle(document.documentElement);
  const body = getComputedStyle(document.body);
  const bg = parseColor(root.getPropertyValue("--bg")) ?? parseColor(body.backgroundColor);
  const fg = parseColor(root.getPropertyValue("--fg")) ?? parseColor(body.color);
  return inkRange(bg?.rgb ?? [255, 255, 255], fg?.rgb ?? [0, 0, 0]);
}

/** Saves inline styles to put back exactly. */
function styleSaver(el: HTMLElement, names: string[]) {
  const saved = names.map((n) => [n, el.style.getPropertyValue(n), el.style.getPropertyPriority(n)] as const);
  return () => {
    for (const [n, v, p] of saved) {
      if (v) el.style.setProperty(n, v, p);
      else el.style.removeProperty(n);
    }
  };
}

/**
 * Plays the pixel dissolve on `el`. Resolves when it is over (at once when
 * motion is off).
 */
export function boxyWave(el: HTMLElement, mode: WaveMode, options: BoxyWaveOptions = {}): Promise<void> {
  const detached = mode === "disappear" && !!options.detached;
  if (!detached) running.get(el)?.();
  if (!waveEnabled() || options.signal?.aborted) return Promise.resolve();
  return new Promise<void>((resolve) => {
    let ended = false;
    const cleanups: (() => void)[] = [];
    const end = () => {
      if (ended) return;
      ended = true;
      if (!detached && running.get(el) === end) running.delete(el);
      for (const c of cleanups.reverse()) {
        try {
          c();
        } catch {
          // Keep putting the rest back.
        }
      }
      resolve();
    };
    try {
      run(el, mode, options, cleanups, end);
    } catch {
      end();
    }
  });
}

function run(
  el: HTMLElement,
  mode: WaveMode,
  options: BoxyWaveOptions,
  cleanups: (() => void)[],
  end: () => void,
) {
  const rect = el.getBoundingClientRect();
  const view = visiblePart(el, rect);
  if (!view) return end();
  // Device pixels, so every block edge lands on a whole pixel and stays sharp.
  const dpr = Math.max(1, devicePixelRatio || 1);
  const x0 = Math.floor(view.left * dpr);
  const y0 = Math.floor(view.top * dpr);
  const W = Math.ceil(view.right * dpr) - x0;
  const H = Math.ceil(view.bottom * dpr) - y0;
  if (W < 4 || H < 4) return end();
  const grid = gridFor(W, H, Math.round((options.blockSize ?? DEFAULT_BLOCK) * dpr));
  const { cols, rows, block } = grid;
  const n = cols * rows;
  const area = { left: x0 / dpr, top: y0 / dpr, width: W / dpr, height: H / dpr };
  const colorMode = options.colorMode ?? "bw-hint";
  const duration = Math.max(50, options.duration ?? DEFAULT_DURATION);

  const t0 = performance.now();
  const cap = captureBlocks(el, area, grid, dpr, colorMode);
  // For the performance notes (docs/PERFORMANCE.md): read with performance.getEntriesByName.
  performance.measure?.("boxyWave:capture", { start: t0 });

  const rng = Math.random;
  const wave = pickWave(rng);
  const delays = waveDelays(wave, cols, rows, rng);
  const dirs = driftDirections(wave, cols, rows, rng);
  const ink = themeInk();

  // Each block's ash colour (an index into `palette`) and opacity; empty blocks are left out.
  const palette: string[] = [];
  const paletteIndex = new Map<number, number>();
  const colorOf = new Int32Array(n);
  const baseAlpha = new Float32Array(n);
  const active: number[] = [];
  const sprite = cap.sprite;
  for (let i = 0; i < n; i++) {
    if (sprite && cap.spriteMask?.[i]) {
      colorOf[i] = -1;
      baseAlpha[i] = 1;
      active.push(i);
      continue;
    }
    const a = (cap.data[i * 4 + 3] ?? 0) / 255;
    if (a < 0.06) continue;
    const rgb: Rgb = [cap.data[i * 4] ?? 0, cap.data[i * 4 + 1] ?? 0, cap.data[i * 4 + 2] ?? 0];
    const [r, g, b] = ashColor(rgb, colorMode, ink, hintAmount(rng), rng() * 2 - 1);
    const key = (r << 16) | (g << 8) | b;
    let idx = paletteIndex.get(key);
    if (idx === undefined) {
      idx = palette.push(`rgb(${r} ${g} ${b})`) - 1;
      paletteIndex.set(key, idx);
    }
    colorOf[i] = idx;
    baseAlpha[i] = a;
    active.push(i);
  }
  // Grouped by colour, so the fill colour changes once per colour a frame.
  active.sort((a, b) => (colorOf[a] ?? 0) - (colorOf[b] ?? 0));

  // The canvas reaches past the element (within the window) so drifting ash isn't cut off at its edge.
  const reach = DRIFT * block;
  const margin = Math.ceil(reach * 1.25 + block);
  const cx0 = Math.max(0, x0 - margin);
  const cy0 = Math.max(0, y0 - margin);
  const CW = Math.min(Math.floor(innerWidth * dpr), x0 + W + margin) - cx0;
  const CH = Math.min(Math.floor(innerHeight * dpr), y0 + H + margin) - cy0;
  const ox = x0 - cx0;
  const oy = y0 - cy0;
  const canvas = document.createElement("canvas");
  canvas.width = CW;
  canvas.height = CH;
  canvas.setAttribute("aria-hidden", "true");
  const cs = canvas.style;
  for (const [k, v] of [
    ["position", "fixed"],
    ["inset", "auto"],
    ["left", `${cx0 / dpr}px`],
    ["top", `${cy0 / dpr}px`],
    ["width", `${CW / dpr}px`],
    ["height", `${CH / dpr}px`],
    ["max-width", "none"],
    ["max-height", "none"],
    ["margin", "0"],
    ["padding", "0"],
    ["border", "0"],
    ["background", "transparent"],
    ["overflow", "visible"],
    ["pointer-events", "none"],
    ["z-index", "2147483647"],
  ])
    cs.setProperty(k as string, v as string, "important");
  const ctx = canvas.getContext("2d");
  if (!ctx) return end();
  ctx.imageSmoothingEnabled = false;
  // A manual popover sits in the top layer, above modal dialogs; elsewhere the z-index does.
  if (canPopover()) canvas.setAttribute("popover", "manual");
  document.body.append(canvas);
  cleanups.push(() => canvas.remove());
  if (canPopover()) canvas.showPopover();

  // Where blocks aren't drawn the element shows itself, masked to those blocks.
  const pre = masks();
  const detached = mode === "disappear" && !!options.detached;
  let crisp = pre !== null && !detached;
  const maskProps = ["image", "position", "size", "repeat"].map((p) => `${pre ?? ""}mask-${p}`);
  const restore = styleSaver(el, [...maskProps, "opacity", "visibility"]);
  cleanups.push(restore);
  // Mask positions are in the element's own CSS pixels (the interface size zooms them).
  const zoom = el.offsetWidth > 0 ? rect.width / el.offsetWidth : 1;
  const lx = (devX: number) => Math.round(((x0 + devX) / dpr - rect.left) * (100 / zoom)) / 100;
  const ly = (devY: number) => Math.round(((y0 + devY) / dpr - rect.top) * (100 / zoom)) / 100;
  const solid = "linear-gradient(#000, #000)";
  /** Mask layers: [image, position, size]. */
  type Layer = [string, string, string];
  // Outside the animated part (off screen, scrolled away) an appearing element shows normally.
  const outside: Layer[] = [];
  if (mode === "appear") {
    const w = el.offsetWidth;
    const h = el.offsetHeight;
    const [gx0, gy0, gx1, gy1] = [lx(0), ly(0), lx(W), ly(H)];
    if (gy0 > 0) outside.push([solid, "0 0", `100% ${gy0}px`]);
    if (gy1 < h) outside.push([solid, `0 ${gy1}px`, `100% ${h - gy1}px`]);
    if (gx0 > 0) outside.push([solid, `0 ${gy0}px`, `${gx0}px ${gy1 - gy0}px`]);
    if (gx1 < w) outside.push([solid, `${gx1}px ${gy0}px`, `${w - gx1}px ${gy1 - gy0}px`]);
  }
  // Without masks the element hides for the whole run (opacity keeps it clickable).
  if (!crisp && mode === "appear") el.style.setProperty("opacity", "0", "important");
  if (!crisp && mode === "disappear" && !detached) el.style.setProperty("visibility", "hidden", "important");
  /** Whether the element is still on screen to show its own pixels. */
  const stillShown = () => el.isConnected && el.getClientRects().length > 0;

  let lastMask = "";
  /** One layer per row of blocks: a gradient with hard stops, opaque over each run of blocks. */
  const setMask = (t: number) => {
    const layers = [...outside];
    for (let r = 0; r < rows; r++) {
      const runs = rowRuns(cols, (c) => {
        const p = blockProgress(t, delays[r * cols + c] ?? 0);
        return mode === "disappear" ? p <= 0 : p >= 1;
      });
      if (runs.length === 0) continue;
      const stops = ["transparent 0"];
      for (let k = 0; k < runs.length; k += 2) {
        const a = lx((runs[k] ?? 0) * block);
        const b = lx(Math.min(W, (runs[k + 1] ?? 0) * block));
        stops.push(`transparent ${a}px`, `#000 ${a}px`, `#000 ${b}px`, `transparent ${b}px`);
      }
      const top = ly(r * block);
      const bottom = ly(Math.min(H, (r + 1) * block));
      layers.push([`linear-gradient(90deg, ${stops.join(", ")})`, `0 ${top}px`, `100% ${bottom - top}px`]);
    }
    if (layers.length === 0) layers.push(["linear-gradient(transparent, transparent)", "0 0", "100% 100%"]);
    const image = layers.map((l) => l[0]).join(", ");
    const position = layers.map((l) => l[1]).join(", ");
    if (image + position === lastMask) return;
    lastMask = image + position;
    const [pImage, pPosition, pSize, pRepeat] = maskProps as [string, string, string, string];
    el.style.setProperty(pImage, image, "important");
    el.style.setProperty(pPosition, position, "important");
    el.style.setProperty(pSize, layers.map((l) => l[2]).join(", "), "important");
    el.style.setProperty(pRepeat, "no-repeat", "important");
  };

  const draw = (t: number) => {
    ctx.clearRect(0, 0, CW, CH);
    let fill = -2;
    let level = -1;
    for (const i of active) {
      const p = blockProgress(t, delays[i] ?? 0);
      let q: number;
      if (mode === "disappear") {
        if (p >= 1) continue;
        if (p <= 0) {
          if (crisp) continue;
          q = 0;
        } else q = p;
      } else {
        if (p <= 0) continue;
        if (p >= 1) {
          if (crisp) continue;
          q = 0;
        } else q = 1 - p;
      }
      const a = alphaLevel(q, baseAlpha[i] ?? 1);
      if (a <= 0) continue;
      const col = i % cols;
      const row = (i - col) / cols;
      const bx = col * block;
      const by = row * block;
      const bw = Math.min(block, W - bx);
      const bh = Math.min(block, H - by);
      const scale = SIZE_STEPS[sizeStep(q)] ?? 1;
      const sw = Math.max(1, Math.round(bw * scale));
      const sh = Math.max(1, Math.round(bh * scale));
      const go = travel(q) * reach;
      const x = ox + bx + ((bw - sw) >> 1) + Math.round((dirs[i * 2] ?? 0) * go);
      const y = oy + by + ((bh - sh) >> 1) + Math.round((dirs[i * 2 + 1] ?? 0) * go);
      if (a !== level) {
        ctx.globalAlpha = a / ALPHA_LEVELS;
        level = a;
      }
      const c = colorOf[i] ?? -1;
      if (c < 0 && sprite) {
        ctx.drawImage(sprite, col, row, 1, 1, x, y, sw, sh);
        continue;
      }
      if (c !== fill) {
        ctx.fillStyle = palette[c] ?? "transparent";
        fill = c;
      }
      ctx.fillRect(x, y, sw, sh);
    }
    if (crisp) setMask(t);
  };

  const begin = performance.now();
  let frameId = 0;
  const frame = (now: number) => {
    try {
      const t = Math.max(0, (now - begin) / duration);
      if (t >= 1) return end();
      // Closed while still appearing: nothing left to bring in.
      if (mode === "appear" && !stillShown()) return end();
      // The caller removed or hid the element: draw the rest from the capture.
      if (crisp && mode === "disappear" && !stillShown()) {
        crisp = false;
        restore();
      }
      draw(t);
      frameId = requestAnimationFrame(frame);
    } catch {
      end();
    }
  };

  if (!detached) running.set(el, end);
  else detachedRuns.add(end);
  cleanups.push(() => detachedRuns.delete(end));
  listen();
  const timer = setTimeout(end, duration + 1000);
  const onAbort = () => end();
  options.signal?.addEventListener("abort", onAbort, { once: true });
  cleanups.push(() => {
    cancelAnimationFrame(frameId);
    clearTimeout(timer);
    options.signal?.removeEventListener("abort", onAbort);
  });

  // The first frame now, so no frame shows neither the element nor the blocks.
  draw(0);
  if (mode === "disappear" && !detached) {
    // Whether the caller removes the element is known once its code has run.
    queueMicrotask(() => {
      if (!crisp || stillShown()) return;
      crisp = false;
      restore();
      draw(0);
    });
  }
  frameId = requestAnimationFrame(frame);
}
