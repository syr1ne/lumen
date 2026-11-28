// The pure half of the pixel dissolve (index.ts draws it): the block grid,
// the random wave that decides when each block goes, how a block moves,
// shrinks and fades on its way, and the ash colours. No DOM here, and every
// random choice takes the random source as an argument, so tests can pin it.

export type WaveMode = "appear" | "disappear";
/** `bw-hint`: grey ash with a little of the real colour; `bw`: grey only. */
export type ColorMode = "bw-hint" | "bw" | "true-color";
/** Returns a number in [0, 1), like Math.random. */
export type Rng = () => number;
export type Rgb = readonly [number, number, number];

/**
 * Blocks grow to keep the count under this (a reader pane at 1440 × 900
 * gets 12–14 px blocks instead of 10); more cost capture, drawing and mask
 * time on every frame. Blocks stop growing at `maxBlock`, so a window-sized
 * area may have more.
 */
export const MAX_BLOCKS = 4500;
/** Each block's own trip takes this share of the whole animation. */
export const LIFE = 0.55;
/** How much of a block's start is random rather than set by the wave. */
export const JITTER = 0.22;
/** Sizes a block snaps through on its way out (shares of a full block). */
export const SIZE_STEPS = [1, 0.75, 0.5, 0.25] as const;
/** Opacity snaps to this many levels: stepped like the sizes, and fewer canvas state changes. */
export const ALPHA_LEVELS = 6;
/** How far a block drifts by the time it is gone, in blocks. */
export const DRIFT = 2.6;

export interface Grid {
  /** The block's side, in device pixels. */
  block: number;
  cols: number;
  rows: number;
}

/**
 * The block grid over `width` × `height` device pixels. Blocks start at
 * `block` and grow until the grid has at most `max` blocks, but not past
 * `maxBlock` (big blocks stop reading as pixels); the last column and row
 * may be cut short by the edge.
 */
export function gridFor(
  width: number,
  height: number,
  block: number,
  max = MAX_BLOCKS,
  maxBlock = Number.POSITIVE_INFINITY,
): Grid {
  const w = Math.max(1, Math.round(width));
  const h = Math.max(1, Math.round(height));
  const asked = Math.max(1, Math.round(block));
  const cap = Math.max(asked, Math.floor(maxBlock));
  let b = Math.min(cap, Math.max(asked, Math.ceil(Math.sqrt((w * h) / max))));
  while (b < cap && Math.ceil(w / b) * Math.ceil(h / b) > max) b++;
  return { block: b, cols: Math.ceil(w / b), rows: Math.ceil(h / b) };
}

export type Wave =
  /** A straight front crossing at `angle` (radians; 0 moves right, π/2 down). */
  | { kind: "sweep"; angle: number }
  /** A ring growing from (`x`, `y`), in shares of the grid's width and height. */
  | { kind: "radial"; x: number; y: number }
  /** Patches going in a random order; `cells` sets how big they are; ash blows towards `angle`. */
  | { kind: "noise"; cells: number; angle: number };

/** A fresh wave: the kind, its angle or origin, all random. */
export function pickWave(rng: Rng): Wave {
  const kind = Math.floor(rng() * 3);
  if (kind === 0) return { kind: "sweep", angle: rng() * Math.PI * 2 };
  if (kind === 1) return { kind: "radial", x: -0.1 + rng() * 1.2, y: -0.1 + rng() * 1.2 };
  return { kind: "noise", cells: 2 + Math.floor(rng() * 4), angle: rng() * Math.PI * 2 };
}

const smooth = (t: number) => t * t * (3 - 2 * t);

/** Value noise in [0, 1]: random heights on a lattice, smoothly blended between. */
function noiseField(cols: number, rows: number, cells: number, rng: Rng): Float32Array {
  const step = Math.max(cols, rows) / cells;
  const lw = Math.ceil(cols / step) + 2;
  const lh = Math.ceil(rows / step) + 2;
  const lattice = Float32Array.from({ length: lw * lh }, rng);
  const at = (x: number, y: number) => lattice[y * lw + x] ?? 0;
  const out = new Float32Array(cols * rows);
  for (let r = 0; r < rows; r++) {
    for (let c = 0; c < cols; c++) {
      const fx = (c + 0.5) / step;
      const fy = (r + 0.5) / step;
      const x = Math.floor(fx);
      const y = Math.floor(fy);
      const tx = smooth(fx - x);
      const ty = smooth(fy - y);
      const top = at(x, y) + (at(x + 1, y) - at(x, y)) * tx;
      const bottom = at(x, y + 1) + (at(x + 1, y + 1) - at(x, y + 1)) * tx;
      out[r * cols + c] = top + (bottom - top) * ty;
    }
  }
  return out;
}

/** Rescales `v` in place to fill [0, 1] (all zero when flat). */
function normalise(v: Float32Array): Float32Array {
  let lo = Number.POSITIVE_INFINITY;
  let hi = Number.NEGATIVE_INFINITY;
  for (const x of v) {
    if (x < lo) lo = x;
    if (x > hi) hi = x;
  }
  const span = hi - lo;
  for (let i = 0; i < v.length; i++) v[i] = span > 1e-9 ? ((v[i] ?? 0) - lo) / span : 0;
  return v;
}

/**
 * When each block (row by row) goes, in [0, 1]: where the wave puts it,
 * mixed with `jitter` of randomness so the front is ragged.
 */
export function waveDelays(wave: Wave, cols: number, rows: number, rng: Rng, jitter = JITTER): Float32Array {
  let v: Float32Array;
  if (wave.kind === "noise") {
    v = noiseField(cols, rows, wave.cells, rng);
  } else {
    v = new Float32Array(cols * rows);
    const dx = Math.cos(wave.kind === "sweep" ? wave.angle : 0);
    const dy = Math.sin(wave.kind === "sweep" ? wave.angle : 0);
    const ox = wave.kind === "radial" ? wave.x * cols : 0;
    const oy = wave.kind === "radial" ? wave.y * rows : 0;
    for (let r = 0; r < rows; r++) {
      for (let c = 0; c < cols; c++) {
        const x = c + 0.5;
        const y = r + 0.5;
        v[r * cols + c] = wave.kind === "sweep" ? x * dx + y * dy : Math.hypot(x - ox, y - oy);
      }
    }
  }
  normalise(v);
  for (let i = 0; i < v.length; i++) v[i] = (1 - jitter) * (v[i] ?? 0) + jitter * rng();
  return v;
}

/**
 * Which way each block drifts (x, y pairs; roughly unit length, longer for
 * some): along the wave, spread a little so the ash doesn't move as a sheet.
 */
export function driftDirections(wave: Wave, cols: number, rows: number, rng: Rng): Float32Array {
  const out = new Float32Array(cols * rows * 2);
  const ox = wave.kind === "radial" ? wave.x * cols : 0;
  const oy = wave.kind === "radial" ? wave.y * rows : 0;
  for (let i = 0; i < cols * rows; i++) {
    let a: number;
    if (wave.kind === "radial") {
      const x = (i % cols) + 0.5 - ox;
      const y = Math.floor(i / cols) + 0.5 - oy;
      a = x === 0 && y === 0 ? rng() * Math.PI * 2 : Math.atan2(y, x);
    } else {
      a = wave.angle;
    }
    a += (rng() - 0.5) * 0.9;
    const len = 0.45 + rng() * 0.75;
    out[i * 2] = Math.cos(a) * len;
    out[i * 2 + 1] = Math.sin(a) * len;
  }
  return out;
}

/**
 * Where a block is in its own trip at overall time `t` (both in [0, 1]):
 * below 0 the wave hasn't reached it yet, above 1 it is done.
 */
export function blockProgress(t: number, delay: number, life = LIFE): number {
  return (t - delay * (1 - life)) / life;
}

/** The size step a leaving block is at, `q` in [0, 1] of its trip: an index into SIZE_STEPS. */
export function sizeStep(q: number): number {
  return Math.min(SIZE_STEPS.length - 1, Math.max(0, Math.floor(q * SIZE_STEPS.length)));
}

/** A leaving block's opacity level (0 to ALPHA_LEVELS) at `q`, times its own opacity `base`. */
export function alphaLevel(q: number, base = 1): number {
  const p = Math.min(1, Math.max(0, q));
  return Math.round((1 - p * p) * base * ALPHA_LEVELS);
}

/** Share of DRIFT a leaving block has travelled at `q`: slowly at first, like ash catching the wind. */
export function travel(q: number): number {
  const p = Math.min(1, Math.max(0, q));
  return p * p;
}

/**
 * How a leaving block looks at `q` (0: in place, 1: gone): it snaps smaller
 * in steps, fades in steps and drifts. An appearing block runs the same trip
 * backwards (`1 - q`), so it slows as it lands.
 */
export function blockLook(q: number): { scale: number; alpha: number; travel: number } {
  return { scale: SIZE_STEPS[sizeStep(q)] ?? 1, alpha: alphaLevel(q), travel: travel(q) };
}

/** Perceived brightness, 0 to 255. */
export function luma(r: number, g: number, b: number): number {
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
}

/**
 * The theme's darkest and lightest ink, from its background and text
 * colours: grey ash is drawn between the two, so it matches light and dark.
 */
export function inkRange(bg: Rgb, fg: Rgb): { lo: Rgb; hi: Rgb } {
  return luma(...bg) <= luma(...fg) ? { lo: bg, hi: fg } : { lo: fg, hi: bg };
}

/** How much real colour bw-hint ash keeps: a little, and more in a few blocks. */
export function hintAmount(rng: Rng): number {
  return rng() < 0.14 ? 0.55 : 0.16;
}

/**
 * Ash colours are rounded so many blocks share one fill: brightness to
 * LIGHT_STEPS levels and the colour's offset from grey to steps of
 * TINT_STEP. Rounding each channel on its own would tint greys (pink or
 * green specks on a plain background).
 */
const LIGHT_STEPS = 48;
const TINT_STEP = 6;
const clamp255 = (v: number) => Math.min(255, Math.max(0, Math.round(v)));
const tint = (v: number) => Math.round(v / TINT_STEP) * TINT_STEP;

/**
 * A block's ash colour from its sampled colour. Grey modes place the
 * colour's brightness between the theme's inks (`grain`, -1 to 1, shifts it
 * a little for texture); bw-hint then mixes `hint` of the real colour back.
 */
export function ashColor(
  rgb: Rgb,
  mode: ColorMode,
  ink: { lo: Rgb; hi: Rgb },
  hint = 0.16,
  grain = 0,
): [number, number, number] {
  const own = luma(...rgb) / 255;
  const l = Math.round(Math.min(1, Math.max(0, own + grain * 0.012)) * LIGHT_STEPS) / LIGHT_STEPS;
  const keep = mode === "true-color" ? 1 : mode === "bw" ? 0 : hint;
  const out: [number, number, number] = [0, 0, 0];
  for (let i = 0; i < 3; i++) {
    const lo = ink.lo[i] ?? 0;
    const base = mode === "true-color" ? l * 255 : lo + ((ink.hi[i] ?? 0) - lo) * l;
    // The colour's offset from its own grey: bw-hint adds a little hue, not brightness.
    out[i] = clamp255(base + tint(((rgb[i] ?? 0) - own * 255) * keep));
  }
  return out;
}

/** Ease for an element's whole run, so the wave front doesn't start or stop abruptly. */
export function easeInOut(t: number): number {
  const x = Math.min(1, Math.max(0, t));
  return x < 0.5 ? 2 * x * x : 1 - (-2 * x + 2) ** 2 / 2;
}

/**
 * Runs of blocks in one row for which `keep(col)` holds, as [start, end)
 * pairs: the element's own pixels are clipped to these, so a row of 100
 * blocks usually needs only a few rectangles.
 */
export function rowRuns(cols: number, keep: (col: number) => boolean): number[] {
  const runs: number[] = [];
  let start = -1;
  for (let c = 0; c <= cols; c++) {
    const k = c < cols && keep(c);
    if (k && start < 0) start = c;
    else if (!k && start >= 0) {
      runs.push(start, c);
      start = -1;
    }
  }
  return runs;
}
