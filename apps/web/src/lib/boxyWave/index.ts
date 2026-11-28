// The pixel dissolve: an element breaks into square blocks of ash that a
// random wave blows away ('disappear'), or the blocks fly in and settle into
// it ('appear'). The blocks are a flipbook over the element, drawn when the
// run starts and played by the compositor (flipbook.ts); the element itself
// is never moved or resized, only masked (or hidden) while it runs. The
// wave maths is in wave.ts, the sampling in capture.ts.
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
  atlasKeyframes,
  CELLS,
  cellBlock,
  createFrames,
  FRAME_MS,
  frameCount,
  framesPerColumn,
  type Plan,
  type SpriteDraw,
} from "./flipbook";
import {
  ALPHA_LEVELS,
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
      const stats = (globalThis as { __boxyWaveStats?: Stats }).__boxyWaveStats;
      const s0 = stats ? performance.now() : 0;
      run(el, mode, options, cleanups, end);
      stats?.setup?.push(performance.now() - s0);
    } catch {
      end();
    }
  });
}

/**
 * The very first run costs several times a warm one (the code isn't
 * compiled yet, no canvas exists): do a tiny capture and frame while the
 * page is idle, so the first real one doesn't hold up a click.
 */
function warmUp() {
  try {
    if (!waveEnabled() || !document.body) return;
    const dpr = Math.max(1, devicePixelRatio || 1);
    const grid = gridFor(48 * dpr, 48 * dpr, 12 * dpr);
    captureBlocks(document.body, { left: 0, top: 0, width: 48, height: 48 }, grid, dpr, "bw-hint", 4);
    const canvas = document.createElement("canvas");
    canvas.width = 8;
    canvas.height = 8;
    const px = new Uint32Array(64);
    const frames = createFrames(warmPlan, true, 0);
    for (let k = 0; k < 4; k++) frames.draw(k / 4, px);
    canvas.getContext("2d")?.putImageData(new ImageData(new Uint8ClampedArray(px.buffer), 8, 8), 0, 0);
  } catch {
    // Only a head start.
  }
}
const warmPlan: Plan = {
  mode: "disappear",
  cols: 2,
  rows: 1,
  Wc: 8,
  Hc: 4,
  CW: 8,
  CH: 8,
  ox: 0,
  oy: 2,
  reach: 2,
  active: Int32Array.of(0, 1),
  color: Uint32Array.of(0x808080, 0x404040),
  sprite: new Uint8Array(2),
  base: Float32Array.of(1, 0.5),
  delays: Float32Array.of(0, 0.5),
  dirs: Float32Array.of(1, 0, 0, 1),
};
if (typeof window !== "undefined" && typeof document !== "undefined") {
  const idle = (window as { requestIdleCallback?: (cb: () => void, o?: { timeout: number }) => void })
    .requestIdleCallback;
  const later = () => (idle ? idle(warmUp, { timeout: 4000 }) : setTimeout(warmUp, 2500));
  if (document.readyState === "complete") later();
  else addEventListener("load", later, { once: true });
}

/** Blocks stop growing at this size (CSS pixels): bigger stop reading as pixels. */
const MAX_BLOCK_CSS = 14;
/**
 * 'appear': a block that has landed stays drawn this long (ms). The element
 * shows its own pixels there once the main thread has revealed them, which
 * may be a frame or two after the compositor showed the landing.
 */
const GRACE_MS = 3 * FRAME_MS;
/** 'appear': the element's pixels are revealed this far ahead, under blocks about to land. */
const LEAD_MS = FRAME_MS;
/**
 * A run's first frames are drawn before the page next paints: at least
 * this many (they cover the first 100 ms), and more while it takes less
 * than SYNC_BUDGET_MS. The rest are drawn in the next tasks, CHUNK_MS at a
 * time, well before they show.
 */
const SYNC_FRAMES = 6;
const SYNC_BUDGET_MS = 6;
const CHUNK_MS = 4;
/** Runs `fn` in a task of its own soon (a message is not throttled like a timer). */
const channel = typeof MessageChannel === "function" ? new MessageChannel() : undefined;
const laterQueue: (() => void)[] = [];
if (channel)
  channel.port1.onmessage = () => {
    for (const fn of laterQueue.splice(0)) fn();
  };
function later(fn: () => void) {
  if (!channel) {
    setTimeout(fn, 0);
    return;
  }
  laterQueue.push(fn);
  if (laterQueue.length === 1) channel.port2.postMessage(0);
}
/**
 * The element's mask is set at most this often (ms). Each change restyles
 * and repaints the whole element; the frames carry the motion, the mask
 * only moves the crisp part along behind them.
 */
const MASK_EVERY_MS = 30;

/**
 * Atlases (one canvas holding every frame of a run), kept at their size for
 * the next run: giving a canvas new pixels costs more than drawing them.
 * They are let go after a while without runs.
 */
const atlases: HTMLCanvasElement[] = [];
const ATLASES_KEPT = 3;
const ATLAS_IDLE_MS = 8000;
let atlasTimer: ReturnType<typeof setTimeout> | undefined;
function takeAtlas(width: number, height: number): HTMLCanvasElement {
  const i = atlases.findIndex((c) => c.width >= width && c.height >= height);
  if (i >= 0) return atlases.splice(i, 1)[0] as HTMLCanvasElement;
  const canvas = atlases.pop() ?? document.createElement("canvas");
  // A little larger than asked, so the next run of about this size fits.
  canvas.width = Math.ceil(width / 64) * 64;
  canvas.height = Math.ceil(height / 64) * 64;
  return canvas;
}
function giveBack(canvas: HTMLCanvasElement) {
  canvas.remove();
  if (atlases.length >= ATLASES_KEPT) {
    canvas.width = 0;
    canvas.height = 0;
    return;
  }
  atlases.push(canvas);
  clearTimeout(atlasTimer);
  atlasTimer = setTimeout(() => {
    for (const c of atlases.splice(0)) {
      c.width = 0;
      c.height = 0;
    }
  }, ATLAS_IDLE_MS);
}

/** A frame-sized canvas and a block-sized mask for sprite blocks in place, reused. */
let scratch:
  | {
      canvas: HTMLCanvasElement;
      ctx: CanvasRenderingContext2D;
      mask: HTMLCanvasElement;
      mctx: CanvasRenderingContext2D;
    }
  | undefined;
function spriteScratch(width: number, height: number) {
  if (!scratch) {
    const canvas = document.createElement("canvas");
    const mask = document.createElement("canvas");
    const ctx = canvas.getContext("2d");
    const mctx = mask.getContext("2d");
    if (!ctx || !mctx) return null;
    scratch = { canvas, ctx, mask, mctx };
  }
  const s = scratch;
  if (s.canvas.width < width || s.canvas.height < height) {
    s.canvas.width = Math.max(s.canvas.width, Math.ceil(width / 64) * 64);
    s.canvas.height = Math.max(s.canvas.height, Math.ceil(height / 64) * 64);
  }
  s.ctx.imageSmoothingEnabled = false;
  // (The mask is sized by the caller's putImageData area.)
  return s;
}

type Stats = {
  capture: number[];
  frame: number[];
  mask?: number[];
  maskMs?: number[];
  render?: number[];
  setup?: number[];
  runs?: unknown[];
};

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
  const asked = gridFor(
    W,
    H,
    Math.round((options.blockSize ?? DEFAULT_BLOCK) * dpr),
    undefined,
    Math.round(MAX_BLOCK_CSS * dpr),
  );
  // The frames have one pixel per cell (a quarter block); the page scales them up unsmoothed.
  const block = cellBlock(asked.block);
  const cell = block / CELLS;
  const cols = Math.ceil(W / block);
  const rows = Math.ceil(H / block);
  const grid = { block, cols, rows };
  const n = cols * rows;
  const area = { left: x0 / dpr, top: y0 / dpr, width: W / dpr, height: H / dpr };
  const colorMode = options.colorMode ?? "bw-hint";
  const duration = Math.max(50, options.duration ?? DEFAULT_DURATION);
  const appear = mode === "appear";
  const detached = mode === "disappear" && !!options.detached;

  // Timings for docs/PERFORMANCE.md, only when a measuring script asks (window.__boxyWaveStats).
  const stats = (globalThis as { __boxyWaveStats?: Stats }).__boxyWaveStats;
  const t0 = performance.now();
  const cap = captureBlocks(el, area, grid, dpr, colorMode);
  stats?.capture.push(performance.now() - t0);

  const rng = Math.random;
  const wave = pickWave(rng);
  const delays = waveDelays(wave, cols, rows, rng);
  const dirs = driftDirections(wave, cols, rows, rng);
  const ink = themeInk();

  // Each block's ash colour and opacity; empty blocks are left out.
  const color = new Uint32Array(n);
  const base = new Float32Array(n);
  const fromSprite = new Uint8Array(n);
  const activeList: number[] = [];
  const sprite = cap.sprite;
  for (let i = 0; i < n; i++) {
    if (sprite && cap.spriteMask?.[i]) {
      fromSprite[i] = 1;
      base[i] = 1;
      activeList.push(i);
      continue;
    }
    const a = (cap.data[i * 4 + 3] ?? 0) / 255;
    if (a < 0.06) continue;
    const rgb: Rgb = [cap.data[i * 4] ?? 0, cap.data[i * 4 + 1] ?? 0, cap.data[i * 4 + 2] ?? 0];
    const [r, g, b] = ashColor(rgb, colorMode, ink, hintAmount(rng), rng() * 2 - 1);
    color[i] = (b << 16) | (g << 8) | r;
    base[i] = a;
    activeList.push(i);
  }

  // The frames reach past the element (within the window) so drifting ash isn't cut off at its edge.
  // In cells from here on; the frames' cells line up with the element's blocks.
  const Wc = Math.ceil(W / cell);
  const Hc = Math.ceil(H / cell);
  const reach = DRIFT * CELLS;
  const margin = Math.ceil(reach * 1.25 + CELLS);
  const ox = Math.min(margin, Math.floor(x0 / cell));
  const oy = Math.min(margin, Math.floor(y0 / cell));
  const cx0 = x0 - ox * cell;
  const cy0 = y0 - oy * cell;
  const CW = Math.min(Math.floor((innerWidth * dpr - cx0) / cell), ox + Wc + margin);
  const CH = Math.min(Math.floor((innerHeight * dpr - cy0) / cell), oy + Hc + margin);
  if (CW < 1 || CH < 1) return end();
  const plan: Plan = {
    mode,
    cols,
    rows,
    Wc,
    Hc,
    CW,
    CH,
    ox,
    oy,
    reach,
    active: Int32Array.from(activeList),
    color,
    sprite: fromSprite,
    base,
    delays,
    dirs,
  };

  // Every frame in one canvas (an atlas, in columns of frames), moved
  // under a frame-sized box above everything: a manual popover sits in the
  // top layer, above modal dialogs; elsewhere the z-index does.
  const count = frameCount(duration);
  const perColumn = framesPerColumn(count, CH);
  const atlas = takeAtlas(CW * Math.ceil(count / perColumn), CH * perColumn);
  const ctx = atlas.getContext("2d");
  if (!ctx) {
    giveBack(atlas);
    return end();
  }
  const fw = (CW * cell) / dpr;
  const fh = (CH * cell) / dpr;
  const box = document.createElement("div");
  box.setAttribute("aria-hidden", "true");
  const bs = box.style;
  for (const [k, v] of [
    ["position", "fixed"],
    ["inset", "auto"],
    ["left", `${cx0 / dpr}px`],
    ["top", `${cy0 / dpr}px`],
    ["width", `${fw}px`],
    ["height", `${fh}px`],
    ["max-width", "none"],
    ["max-height", "none"],
    ["margin", "0"],
    ["padding", "0"],
    ["border", "0"],
    ["background", "transparent"],
    ["overflow", "hidden"],
    ["pointer-events", "none"],
    ["z-index", "2147483647"],
  ])
    bs.setProperty(k as string, v as string, "important");
  atlas.style.cssText = `position:absolute;left:0;top:0;width:${(atlas.width * cell) / dpr}px;height:${(atlas.height * cell) / dpr}px;margin:0;padding:0;border:0;max-width:none;max-height:none;image-rendering:pixelated;transform-origin:0 0`;
  box.append(atlas);
  if (canPopover()) box.setAttribute("popover", "manual");
  document.body.append(box);
  let over = false;
  let anim: Animation | undefined;
  cleanups.push(() => {
    over = true;
    anim?.cancel();
    try {
      if (box.matches(":popover-open")) box.hidePopover();
    } catch {
      // No popovers here.
    }
    box.remove();
    giveBack(atlas);
  });
  if (canPopover()) box.showPopover();

  // Where blocks aren't drawn the element shows itself, masked to those blocks.
  const pre = masks();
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
  if (appear) {
    const w = el.offsetWidth;
    const h = el.offsetHeight;
    const [gx0, gy0, gx1, gy1] = [lx(0), ly(0), lx(W), ly(H)];
    if (gy0 > 0) outside.push([solid, "0 0", `100% ${gy0}px`]);
    if (gy1 < h) outside.push([solid, `0 ${gy1}px`, `100% ${h - gy1}px`]);
    if (gx0 > 0) outside.push([solid, `0 ${gy0}px`, `${gx0}px ${gy1 - gy0}px`]);
    if (gx1 < w) outside.push([solid, `${gx1}px ${gy0}px`, `${w - gx1}px ${gy1 - gy0}px`]);
  }
  // Without masks the element hides for the whole run (opacity keeps it clickable).
  if (!crisp && appear) el.style.setProperty("opacity", "0", "important");
  if (!crisp && mode === "disappear" && !detached) el.style.setProperty("visibility", "hidden", "important");
  /** Whether the element is still on screen to show its own pixels. */
  const stillShown = () => el.isConnected && el.getClientRects().length > 0;

  /** Whether block `i` is in place (not yet gone, or landed) at time `t`. */
  const inPlace = (i: number, t: number) => {
    const p = blockProgress(t, delays[i] ?? 0);
    return appear ? p >= 1 : p <= 0;
  };
  let lastMask = "";
  /** One layer per row of blocks: a gradient with hard stops, opaque over each run of blocks. */
  const setMask = (t: number) => {
    const layers = [...outside];
    for (let r = 0; r < rows; r++) {
      const runs = rowRuns(cols, (c) => inPlace(r * cols + c, t));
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
  // An appearing element shows nothing of itself until its first blocks land.
  if (crisp && appear) setMask(0);

  // Every frame, up front. Sprite blocks (cross-origin pictures) can't be
  // written as pixels: on their way they are copied from the sprite one by
  // one, grouped by opacity; in place, the whole sprite is drawn behind the
  // frame through a mask of them.
  const image = new ImageData(CW, CH);
  const px = new Uint32Array(image.data.buffer);
  const grace = GRACE_MS / duration;
  const queued: number[][] = Array.from({ length: ALPHA_LEVELS + 1 }, () => []);
  const queueSprite: SpriteDraw = (col, row, x, y, w, h, level) => {
    queued[level]?.push(col, row, x, y, w, h);
  };
  /** Bumped by every render, so a superseded one stops drawing. */
  let generation = 0;
  const render = (still: boolean) => {
    const mine = ++generation;
    const r0 = performance.now();
    const frames = createFrames(plan, still, grace);
    const maskImage = frames.spriteStill
      ? new ImageData(new Uint8ClampedArray(frames.spriteStill.buffer as ArrayBuffer), cols, rows)
      : null;
    const scratch = maskImage ? spriteScratch(CW, CH) : null;
    const drawOne = (k: number) => {
      frames.draw((k + 1) / count, px, sprite ? queueSprite : undefined);
      const fx = Math.floor(k / perColumn) * CW;
      const fy = (k % perColumn) * CH;
      ctx.putImageData(image, fx, fy);
      if (!sprite) return;
      ctx.imageSmoothingEnabled = false;
      if (maskImage && scratch && frames.spriteStill?.some((w) => w !== 0)) {
        // The sprite where its blocks are in place, behind what the frame has.
        const { canvas: sc, ctx: sx, mask, mctx } = scratch;
        if (mask.width !== cols || mask.height !== rows) {
          mask.width = cols;
          mask.height = rows;
        }
        mctx.putImageData(maskImage, 0, 0);
        sx.globalCompositeOperation = "source-over";
        sx.clearRect(0, 0, CW, CH);
        sx.drawImage(sprite, 0, 0, cols, rows, ox, oy, cols * CELLS, rows * CELLS);
        sx.globalCompositeOperation = "destination-in";
        sx.drawImage(mask, 0, 0, cols, rows, ox, oy, cols * CELLS, rows * CELLS);
        ctx.save();
        ctx.beginPath();
        ctx.rect(fx, fy, CW, CH);
        ctx.clip();
        ctx.globalCompositeOperation = "destination-over";
        ctx.drawImage(sc, 0, 0, CW, CH, fx, fy, CW, CH);
        ctx.restore();
      }
      for (let level = 1; level <= ALPHA_LEVELS; level++) {
        const q = queued[level] as number[];
        if (q.length === 0) continue;
        ctx.globalAlpha = level / ALPHA_LEVELS;
        for (let j = 0; j < q.length; j += 6)
          ctx.drawImage(
            sprite,
            q[j] ?? 0,
            q[j + 1] ?? 0,
            1,
            1,
            fx + (q[j + 2] ?? 0),
            fy + (q[j + 3] ?? 0),
            q[j + 4] ?? 1,
            q[j + 5] ?? 1,
          );
        q.length = 0;
      }
      ctx.globalAlpha = 1;
    };
    // The first frames now (they show next); the rest, if that took long,
    // in the next tasks: they show 100 ms later at the earliest. Until drawn
    // they are blank, never a previous run's.
    let k = 0;
    while (k < count && (k < SYNC_FRAMES || performance.now() - r0 < SYNC_BUDGET_MS)) drawOne(k++);
    stats?.render?.push(performance.now() - r0);
    if (k === count) return;
    for (let j = k; j < count; j++)
      ctx.clearRect(Math.floor(j / perColumn) * CW, (j % perColumn) * CH, CW, CH);
    const more = () => {
      if (over || mine !== generation) return;
      const c0 = performance.now();
      while (k < count && performance.now() - c0 < CHUNK_MS) drawOne(k++);
      if (k < count) later(more);
    };
    later(more);
  };

  const begin = performance.now();
  let frameId = 0;
  let maskAt = Number.NEGATIVE_INFINITY;
  /** Main thread, each animation frame: the element's own part follows the frames on screen. */
  const tick = (now: number) => {
    try {
      // Closed while still appearing: nothing left to bring in.
      if (appear && !stillShown()) return end();
      if (crisp && !stillShown()) {
        // The caller removed or hid the element: the frames draw it from the capture now.
        crisp = false;
        restore();
        render(true);
      }
      if (crisp && now - maskAt >= MASK_EVERY_MS) {
        const f0 = stats ? performance.now() : 0;
        maskAt = now;
        const at = anim?.currentTime;
        const ms = (typeof at === "number" ? at : now - begin) + (appear ? LEAD_MS : 0);
        setMask(Math.min(1, ms / duration));
        if (stats) stats.frame.push(performance.now() - f0);
      }
      if (crisp || appear) frameId = requestAnimationFrame(tick);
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

  // Whether the caller removes the element is known once its code has run;
  // the frames are drawn and started then, before the page next paints.
  queueMicrotask(() => {
    if (over) return;
    try {
      if (crisp && mode === "disappear" && !stillShown()) {
        crisp = false;
        restore();
      }
      render(!crisp);
      anim = atlas.animate(atlasKeyframes(count, perColumn, fw, fh), {
        duration,
        easing: "linear",
        fill: "forwards",
      });
      anim.finished.then(end, () => {});
      stats?.runs?.push({
        mode,
        detached,
        crisp,
        count,
        CW,
        CH,
        n,
        active: activeList.length,
        sprite: !!sprite,
      });
      if (crisp || appear) frameId = requestAnimationFrame(tick);
    } catch {
      end();
    }
  });
}
