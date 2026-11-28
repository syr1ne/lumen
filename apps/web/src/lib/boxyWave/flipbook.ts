// The pixel dissolve as a flipbook: every frame of the run is drawn up front
// into its own small canvas, and the compositor shows them in turn (one
// opacity animation per frame, with hard cuts). Measured in the macOS app's
// WKWebView (docs/PERFORMANCE.md): with Low Power Mode on, WebKit gives the
// page only 30 animation frames a second, and a frame the main thread is
// busy for (a new list being built) never shows; the compositor runs
// opacity animations at the display's rate whatever the page is doing. So
// the ash moves at 60 frames a second and keeps moving while the app works.
//
// Frames are written as pixels (one canvas pixel per cell, a quarter of a
// block), not drawn rectangle by rectangle: in WebKit each canvas call goes
// to the GPU process, and a few thousand of them per frame cost more than
// the whole frame's pixels. Pure, so it is tested without a page.

import { ALPHA_LEVELS, alphaLevel, LIFE, SIZE_STEPS, type WaveMode } from "./wave";

/** One frame of the flipbook (ms): the display's usual 60 Hz. */
export const FRAME_MS = 1000 / 60;

/** Frames for a run of `duration` ms (at least two). */
export function frameCount(duration: number): number {
  return Math.max(2, Math.round(duration / FRAME_MS));
}

/** Cells per block side: blocks are drawn in quarters, so they shrink in quarters and drift in small steps. */
export const CELLS = 4;

/**
 * The block size (device pixels) the flipbook uses for an asked one: a
 * whole number of cells, so every block edge falls on a canvas pixel.
 */
export function cellBlock(block: number): number {
  return Math.max(CELLS, Math.ceil(block / CELLS) * CELLS);
}

/** The tallest an atlas of frames gets (canvas pixels) before it starts another column. */
export const ATLAS_MAX_SIDE = 8192;

/** How many frames go in each column of the atlas: as many as fit under ATLAS_MAX_SIDE. */
export function framesPerColumn(count: number, frameHeight: number): number {
  return Math.max(1, Math.min(count, Math.floor(ATLAS_MAX_SIDE / Math.max(1, frameHeight))));
}

/**
 * Transform keyframes that move an atlas of `count` frames (columns of
 * `perColumn`, each `w` × `h` CSS pixels) under a frame-sized window so that
 * frame k shows during its slot: hard cuts made of repeated offsets, with
 * linear easing, which the compositor runs by itself (steps() easing would
 * not be). The last frame stays at the end (with fill: forwards).
 */
export function atlasKeyframes(count: number, perColumn: number, w: number, h: number): Keyframe[] {
  const at = (k: number) => {
    const col = Math.floor(k / perColumn);
    const row = k - col * perColumn;
    return `translate(${-col * w}px, ${-row * h}px)`;
  };
  const frames: Keyframe[] = [];
  for (let k = 0; k < count; k++) {
    frames.push({ transform: at(k), offset: k / count });
    frames.push({ transform: at(k), offset: k === count - 1 ? 1 : (k + 1) / count });
  }
  return frames;
}

/** Everything a frame needs about the blocks, set once per run. */
export interface Plan {
  mode: WaveMode;
  cols: number;
  rows: number;
  /** The animated area in cells (the last column and row may be cut short). */
  Wc: number;
  Hc: number;
  /** The frame canvas in cells, and where the area starts in it. */
  CW: number;
  CH: number;
  ox: number;
  oy: number;
  /** How far a block drifts by the time it's gone, in cells. */
  reach: number;
  /** The blocks with ash (indices, row by row). */
  active: Int32Array;
  /** Each block's colour as an ImageData word without alpha (R in the low byte). */
  color: Uint32Array;
  /** 1 for blocks copied from the picture sprite (they can't be written as pixels). */
  sprite: Uint8Array;
  /** Each block's own opacity, 0–1. */
  base: Float32Array;
  delays: Float32Array;
  /** Drift direction per block (x, y pairs). */
  dirs: Float32Array;
}

/** A sprite block to copy: from column `col`, row `row` of the sprite to (x, y, w, h) cells, at opacity level `level`. */
export type SpriteDraw = (
  col: number,
  row: number,
  x: number,
  y: number,
  w: number,
  h: number,
  level: number,
) => void;

export interface Frames {
  /**
   * Draws the blocks at time `t` (0–1 of the run) into `px` (CW × CH
   * ImageData words). Sprite blocks on their way go to `onSprite`; sprite
   * blocks in place are in `spriteStill`. Returns how many blocks it drew.
   * Fastest called with `t` going up (each block in place is written once).
   */
  draw(t: number, px: Uint32Array, onSprite?: SpriteDraw): number;
  /**
   * One word per block (cols × rows ImageData), opaque where a sprite block
   * is in place at the last drawn time: a mask for the sprite, drawn behind
   * the frame. Null when there are no sprite blocks.
   */
  spriteStill: Uint32Array | null;
}

/**
 * The frames of a run. `still`: also draw the blocks in place (the element
 * can't show them itself). `grace` (shares of the run, 'appear' only): a
 * block that has landed stays drawn this long, so the element's own pixels
 * (revealed by the main thread, which may be late) never leave a hole.
 */
export function createFrames(plan: Plan, still: boolean, grace: number): Frames {
  const { mode, cols, Wc, Hc, CW, CH, ox, oy, reach, active, color, sprite, base, delays, dirs } = plan;
  const appear = mode === "appear";
  const m = active.length;
  // Each block's own trip: it leaves (or starts flying in) at `start` and is gone (or lands) at `start + LIFE`.
  const start = new Float32Array(m);
  for (let k = 0; k < m; k++) start[k] = (delays[active[k] ?? 0] ?? 0) * (1 - LIFE);
  // By start time, so the blocks on their way at any time are a run of this list.
  const order = Int32Array.from({ length: m }, (_, k) => k).sort((a, b) => (start[a] ?? 0) - (start[b] ?? 0));
  // Per block (by its place in `active`): where it sits in the frame, its size, colour, opacity, drift.
  const xs = new Int32Array(m);
  const ys = new Int32Array(m);
  const bws = new Int32Array(m);
  const bhs = new Int32Array(m);
  const words = new Uint32Array(m);
  const alpha = new Float32Array(m);
  const dxs = new Float32Array(m);
  const dys = new Float32Array(m);
  const spr = new Uint8Array(m);
  for (let k = 0; k < m; k++) {
    const i = active[k] ?? 0;
    const col = i % cols;
    const row = (i - col) / cols;
    xs[k] = ox + col * CELLS;
    ys[k] = oy + row * CELLS;
    bws[k] = Math.min(CELLS, Wc - col * CELLS);
    bhs[k] = Math.min(CELLS, Hc - row * CELLS);
    words[k] = color[i] ?? 0;
    alpha[k] = base[i] ?? 1;
    dxs[k] = dirs[i * 2] ?? 0;
    dys[k] = dirs[i * 2 + 1] ?? 0;
    spr[k] = sprite[i] ?? 0;
  }
  /** Blocks before this in `order` are gone for good. */
  let first = 0;
  const stillPx = new Uint32Array(CW * CH);
  const anySprite = sprite.some((s) => s === 1);
  const spriteStill = anySprite ? new Uint32Array(cols * plan.rows) : null;
  const shown = new Uint8Array(m);
  let lastT = Number.NEGATIVE_INFINITY;

  const place = (k: number, on: boolean) => {
    if ((shown[k] === 1) === on) return;
    shown[k] = on ? 1 : 0;
    const i = active[k] ?? 0;
    if (sprite[i]) {
      if (spriteStill) spriteStill[i] = on ? 0xff000000 : 0;
      return;
    }
    const col = i % cols;
    const row = (i - col) / cols;
    const bx = col * CELLS;
    const by = row * CELLS;
    const w = Math.min(CELLS, Wc - bx);
    const h = Math.min(CELLS, Hc - by);
    const level = alphaLevel(0, base[i] ?? 1);
    const word =
      on && level > 0 ? ((Math.round((level / ALPHA_LEVELS) * 255) << 24) | (color[i] ?? 0)) >>> 0 : 0;
    for (let y = 0; y < h; y++)
      stillPx.fill(word, (oy + by + y) * CW + ox + bx, (oy + by + y) * CW + ox + bx + w);
  };
  /** Whether block k is drawn in place at `t`. */
  const inPlace = (k: number, t: number) => {
    const s = start[k] ?? 0;
    if (!appear) return still && t <= s;
    const landed = s + LIFE;
    return t >= landed && (still || t - landed < grace);
  };

  return {
    spriteStill,
    draw(t, px, onSprite) {
      // Blocks in place, kept from frame to frame: only the ones that changed are written.
      if (t < lastT) {
        first = 0;
        stillPx.fill(0);
        shown.fill(0);
        spriteStill?.fill(0);
        for (let k = 0; k < m; k++) if (inPlace(k, t)) place(k, true);
      } else {
        for (let k = 0; k < m; k++) {
          const on = inPlace(k, t);
          if ((shown[k] === 1) !== on) place(k, on);
        }
      }
      px.set(stillPx);
      let drawn = 0;
      // On their way: start < t < start + LIFE, a run of `order` (sorted by start).
      for (let j = first; j < m; j++) {
        const k = order[j] as number;
        const s = start[k] as number;
        if (s >= t) break;
        const p = (t - s) / LIFE;
        if (p >= 1) {
          // Gone for good (t only goes up while drawing in order): skip it next time.
          if (j === first && t >= lastT) first++;
          continue;
        }
        const q = appear ? 1 - p : p;
        const level = Math.round((1 - q * q) * (alpha[k] as number) * ALPHA_LEVELS);
        if (level <= 0) continue;
        const bw = bws[k] as number;
        const bh = bhs[k] as number;
        const scale = SIZE_STEPS[
          Math.min(SIZE_STEPS.length - 1, Math.floor(q * SIZE_STEPS.length))
        ] as number;
        const sw = Math.max(1, Math.round(bw * scale));
        const sh = Math.max(1, Math.round(bh * scale));
        const go = q * q * reach;
        const x = (xs[k] as number) + ((bw - sw) >> 1) + Math.round((dxs[k] as number) * go);
        const y = (ys[k] as number) + ((bh - sh) >> 1) + Math.round((dys[k] as number) * go);
        drawn++;
        if (spr[k]) {
          const i = active[k] as number;
          const col = i % cols;
          onSprite?.(col, (i - col) / cols, x, y, sw, sh, level);
        } else fillBlock(px, CW, CH, x, y, sw, sh, words[k] as number, level / ALPHA_LEVELS);
      }
      for (let k = 0; k < m; k++) if (shown[k]) drawn++;
      lastT = t;
      return drawn;
    },
  };
}

/** Paints a w × h block of `rgb` at opacity `a` over what is in `px` (source-over, unpremultiplied words). */
export function fillBlock(
  px: Uint32Array,
  CW: number,
  CH: number,
  x: number,
  y: number,
  w: number,
  h: number,
  rgb: number,
  a: number,
): void {
  const x0 = Math.max(0, x);
  const y0 = Math.max(0, y);
  const x1 = Math.min(CW, x + w);
  const y1 = Math.min(CH, y + h);
  if (x1 <= x0 || y1 <= y0) return;
  const sa = Math.round(a * 255);
  const word = ((sa << 24) | (rgb & 0xffffff)) >>> 0;
  const sr = rgb & 255;
  const sg = (rgb >> 8) & 255;
  const sb = (rgb >> 16) & 255;
  for (let yy = y0; yy < y1; yy++) {
    let o = yy * CW + x0;
    for (let xx = x0; xx < x1; xx++, o++) {
      const d = px[o] ?? 0;
      const da = d >>> 24;
      if (da === 0 || sa === 255) {
        px[o] = word;
        continue;
      }
      // Source over: out alpha, then each channel weighted by its share.
      const keep = (da * (255 - sa)) / 255;
      const oa = sa + keep;
      const r = (sr * sa + (d & 255) * keep) / oa;
      const g = (sg * sa + ((d >> 8) & 255) * keep) / oa;
      const b = (sb * sa + ((d >> 16) & 255) * keep) / oa;
      px[o] = ((Math.round(oa) << 24) | (Math.round(b) << 16) | (Math.round(g) << 8) | Math.round(r)) >>> 0;
    }
  }
}
