// Samples an element's look at one colour per block, without a capture
// library. At 8–14 px blocks a block's colour is all that shows, so this
// repaints the element roughly (backgrounds, borders, text lines as their
// colour at partial coverage, images drawn as they are) into a canvas with
// one pixel per block, reading only computed styles and boxes. It runs
// synchronously in a few milliseconds, so the caller can remove the element
// right after; html2canvas or html-to-image would cost tens of KB, take
// longer on big articles (html-to-image also fetches every image and font
// again) and be asynchronous.
//
// Images from other sites would taint the sample (the canvas could no longer
// be read), so they go to a second canvas, `sprite`, that is only ever drawn
// from, never read: those blocks are copied from it as they are.

import type { ColorMode, Grid, Rgb } from "./wave";

/** The animated part of the element, in window pixels, aligned to device pixels. */
export interface Area {
  left: number;
  top: number;
  width: number;
  height: number;
}

export interface Capture {
  /** Red, green, blue and alpha (0–255) per block, row by row. */
  data: Uint8ClampedArray;
  /** Cross-origin images, one pixel per block, already in `colorMode`. */
  sprite?: HTMLCanvasElement | undefined;
  /** 1 for blocks to copy from `sprite`. */
  spriteMask?: Uint8Array | undefined;
  /** The walk ran out of time or failed, so the sample is partial. */
  partial: boolean;
}

/** How a replaced element's picture sits in its box (object-fit). */
export function fitBox(
  natural: { w: number; h: number },
  box: { x: number; y: number; w: number; h: number },
  fit: string,
): { sx: number; sy: number; sw: number; sh: number; dx: number; dy: number; dw: number; dh: number } {
  const whole = { sx: 0, sy: 0, sw: natural.w, sh: natural.h };
  if (fit === "contain" || fit === "scale-down" || fit === "none") {
    let s = Math.min(box.w / natural.w, box.h / natural.h);
    if (fit === "none") s = 1;
    if (fit === "scale-down") s = Math.min(1, s);
    const dw = natural.w * s;
    const dh = natural.h * s;
    return { ...whole, dx: box.x + (box.w - dw) / 2, dy: box.y + (box.h - dh) / 2, dw, dh };
  }
  if (fit === "cover") {
    const s = Math.max(box.w / natural.w, box.h / natural.h);
    const sw = box.w / s;
    const sh = box.h / s;
    return {
      sx: (natural.w - sw) / 2,
      sy: (natural.h - sh) / 2,
      sw,
      sh,
      dx: box.x,
      dy: box.y,
      dw: box.w,
      dh: box.h,
    };
  }
  return { ...whole, dx: box.x, dy: box.y, dw: box.w, dh: box.h };
}

/** A CSS colour as RGB and alpha 0–1, for the formats computed styles and custom properties use. */
export function parseColor(text: string): { rgb: Rgb; a: number } | undefined {
  const s = text.trim().toLowerCase();
  const hex = /^#([0-9a-f]{3,8})$/.exec(s)?.[1];
  if (hex) {
    const full =
      hex.length <= 4
        ? hex
            .split("")
            .map((c) => c + c)
            .join("")
        : hex;
    const n = (i: number) => Number.parseInt(full.slice(i, i + 2), 16);
    if (full.length !== 6 && full.length !== 8) return undefined;
    return { rgb: [n(0), n(2), n(4)], a: full.length === 8 ? n(6) / 255 : 1 };
  }
  const fn = /^(rgba?|color)\((.*)\)$/.exec(s);
  if (!fn) return s === "transparent" ? { rgb: [0, 0, 0], a: 0 } : undefined;
  const parts = (fn[2] ?? "").split(/[\s,/]+/).filter(Boolean);
  if (fn[1] === "color") {
    // color(srgb r g b / a), channels 0–1: what Chrome gives for color-mix().
    if (parts.shift() !== "srgb") return undefined;
    const [r = 0, g = 0, b = 0, a = 1] = parts.map((p) =>
      p.endsWith("%") ? Number.parseFloat(p) / 100 : Number.parseFloat(p),
    );
    return { rgb: [r * 255, g * 255, b * 255], a };
  }
  const [r = 0, g = 0, b = 0] = parts
    .slice(0, 3)
    .map((p) => (p.endsWith("%") ? Number.parseFloat(p) * 2.55 : Number.parseFloat(p)));
  const alpha = parts[3];
  const a =
    alpha === undefined ? 1 : alpha.endsWith("%") ? Number.parseFloat(alpha) / 100 : Number.parseFloat(alpha);
  return [r, g, b, a].some(Number.isNaN) ? undefined : { rgb: [r, g, b], a };
}

const isClear = (c: string) => c === "transparent" || /(?:,|\/)\s*0\)$/.test(c);

/** Same origin (or data: / blob:), so drawing it leaves the canvas readable. */
function readable(src: string): boolean {
  if (/^(data|blob):/i.test(src)) return true;
  try {
    return new URL(src, location.href).origin === location.origin;
  } catch {
    return false;
  }
}

interface Rect {
  left: number;
  top: number;
  right: number;
  bottom: number;
}
const overlaps = (a: Rect, b: Rect) =>
  a.left < b.right && a.right > b.left && a.top < b.bottom && a.bottom > b.top;
const clips = (s: CSSStyleDeclaration) => s.overflowX !== "visible" || s.overflowY !== "visible";

/** Stops walking after this many nodes or milliseconds: the rest keeps the colours already drawn. */
const MAX_NODES = 2500;
/**
 * The default time budget. A capture runs in the event that starts the wave
 * (a click, a key): it must stay well inside one frame.
 */
const BUDGET_MS = 8;

/** The sample canvas, reused: read back every time, so it keeps `willReadFrequently`. */
let sampleCanvas: HTMLCanvasElement | undefined;
let sampleCtx: CanvasRenderingContext2D | null = null;
function sampler(cols: number, rows: number) {
  if (!sampleCanvas) {
    sampleCanvas = document.createElement("canvas");
    sampleCtx = sampleCanvas.getContext("2d", { willReadFrequently: true });
  }
  // Resizing clears it and resets its state.
  sampleCanvas.width = cols;
  sampleCanvas.height = rows;
  return { canvas: sampleCanvas, ctx: sampleCtx };
}

/**
 * Samples `el` over `area` into `grid` (`dpr` device pixels per window
 * pixel). Gives up walking after `budgetMs`; on any failure the sample
 * falls back to the element's background colour.
 */
export function captureBlocks(
  el: HTMLElement,
  area: Area,
  grid: Grid,
  dpr: number,
  colorMode: ColorMode,
  budgetMs = BUDGET_MS,
): Capture {
  const { cols, rows } = grid;
  const { canvas, ctx } = sampler(cols, rows);
  if (!ctx) return { data: new Uint8ClampedArray(cols * rows * 4), partial: true };
  // Window pixels → sample pixels (one per block).
  const scale = dpr / grid.block;
  const toSample = (c: CanvasRenderingContext2D) =>
    c.setTransform(scale, 0, 0, scale, -area.left * scale, -area.top * scale);
  toSample(ctx);
  ctx.imageSmoothingEnabled = true;
  ctx.imageSmoothingQuality = "high";

  let sprite: HTMLCanvasElement | undefined;
  let sctx: CanvasRenderingContext2D | null = null;
  const spriteRects: Rect[] = [];
  const view: Rect = {
    left: area.left,
    top: area.top,
    right: area.left + area.width,
    bottom: area.top + area.height,
  };

  const started = performance.now();
  let nodes = 0;
  let partial = false;
  const rootStyle = getComputedStyle(el);
  // An element about to appear may be hidden by its caller; its children inherit that.
  const ignoreVisibility = rootStyle.visibility !== "visible";

  const fill = (
    color: string,
    r: { left: number; top: number; width: number; height: number },
    alpha: number,
  ) => {
    if (isClear(color) || r.width <= 0 || r.height <= 0) return;
    ctx.globalAlpha = alpha;
    ctx.fillStyle = color;
    ctx.fillRect(r.left, r.top, r.width, r.height);
  };

  const picture = (
    source: CanvasImageSource,
    natural: { w: number; h: number },
    r: DOMRect,
    fit: string,
    alpha: number,
    clean: boolean,
    clip: Rect,
  ) => {
    if (natural.w <= 0 || natural.h <= 0) return;
    const f = fitBox(natural, { x: r.left, y: r.top, w: r.width, h: r.height }, fit);
    if (clean) {
      ctx.globalAlpha = alpha;
      ctx.drawImage(source, f.sx, f.sy, f.sw, f.sh, f.dx, f.dy, f.dw, f.dh);
      return;
    }
    if (!sctx) {
      sprite = document.createElement("canvas");
      sprite.width = cols;
      sprite.height = rows;
      sctx = sprite.getContext("2d");
      if (!sctx) return;
      toSample(sctx);
      sctx.imageSmoothingEnabled = true;
      sctx.imageSmoothingQuality = "high";
    }
    sctx.save();
    sctx.beginPath();
    sctx.rect(clip.left, clip.top, clip.right - clip.left, clip.bottom - clip.top);
    sctx.clip();
    sctx.globalAlpha = alpha;
    sctx.drawImage(source, f.sx, f.sy, f.sw, f.sh, f.dx, f.dy, f.dw, f.dh);
    sctx.restore();
    spriteRects.push({
      left: Math.max(f.dx, r.left, clip.left),
      top: Math.max(f.dy, r.top, clip.top),
      right: Math.min(f.dx + f.dw, r.right, clip.right),
      bottom: Math.min(f.dy + f.dh, r.bottom, clip.bottom),
    });
  };

  const range = document.createRange();

  const walk = (node: Element, opacity: number, clip: Rect, isRoot: boolean) => {
    if (partial) return;
    if (++nodes > MAX_NODES || (nodes % 32 === 0 && performance.now() - started > budgetMs)) {
      partial = true;
      return;
    }
    // The box first: most of a long list is off screen, and its styles
    // needn't be computed at all (a box with no size may be display:
    // contents, whose children can still show).
    const r = node.getBoundingClientRect();
    if (!isRoot && (r.width > 0 || r.height > 0) && !overlaps(r, clip)) return;
    const s = isRoot ? rootStyle : getComputedStyle(node);
    if (s.display === "none") return;
    const boxed = s.display !== "contents";
    // Off screen (or scrolled out of a clipping parent): nothing of it shows.
    if (boxed && !isRoot && !overlaps(r, clip)) return;
    const own = isRoot ? 1 : Number.parseFloat(s.opacity);
    const alpha = opacity * (Number.isNaN(own) ? 1 : own);
    if (alpha <= 0.02) return;
    const shown = ignoreVisibility || s.visibility === "visible";

    if (boxed && shown) {
      fill(s.backgroundColor, r, alpha);
      // Most boxes have no border: one read says so (each style read costs).
      const sides =
        s.borderWidth === "0px"
          ? []
          : ([
              ["Top", r.left, r.top, r.width, 0],
              ["Bottom", r.left, r.bottom, r.width, -1],
              ["Left", r.left, r.top, 0, r.height],
              ["Right", r.right, r.top, -1, r.height],
            ] as const);
      for (const [side, x, y, bw, bh] of sides) {
        const width = Number.parseFloat(s.getPropertyValue(`border-${side.toLowerCase()}-width`));
        if (!width) continue;
        const style = s.getPropertyValue(`border-${side.toLowerCase()}-style`);
        if (style === "none" || style === "hidden") continue;
        const color = s.getPropertyValue(`border-${side.toLowerCase()}-color`);
        // Width 0 / -1 mark the side's own direction: the border's thickness goes there.
        fill(
          color,
          {
            left: bw === 0 ? x : bw === -1 ? x - width : x,
            top: bh === 0 ? y : bh === -1 ? y - width : y,
            width: bw > 0 ? bw : width,
            height: bh > 0 ? bh : width,
          },
          alpha,
        );
      }
    }

    const tag = node.tagName;
    if (shown && tag === "IMG") {
      const img = node as HTMLImageElement;
      if (img.complete && img.naturalWidth > 0) {
        picture(
          img,
          { w: img.naturalWidth, h: img.naturalHeight },
          r,
          s.objectFit,
          alpha,
          readable(img.currentSrc || img.src),
          clip,
        );
      }
      return;
    }
    if (shown && tag === "VIDEO") {
      const v = node as HTMLVideoElement;
      if (v.readyState >= 2 && v.videoWidth > 0)
        picture(
          v,
          { w: v.videoWidth, h: v.videoHeight },
          r,
          s.objectFit,
          alpha,
          readable(v.currentSrc),
          clip,
        );
      else fill("rgb(16 16 16)", r, alpha);
      return;
    }
    if (shown && tag === "CANVAS") {
      const c = node as HTMLCanvasElement;
      // A canvas may be tainted already: never mix it into the readable sample.
      picture(c, { w: c.width, h: c.height }, r, s.objectFit, alpha, false, clip);
      return;
    }
    if (tag === "IFRAME" || tag === "OBJECT" || tag === "EMBED") {
      if (shown) fill("rgb(16 16 16)", r, alpha);
      return;
    }
    // Icons: their colour over part of the box.
    if (node instanceof SVGElement) {
      if (shown) fill(s.color, r, alpha * 0.4);
      return;
    }

    let inner = clip;
    let clipped = false;
    if (boxed && !isRoot && clips(s)) {
      inner = {
        left: Math.max(clip.left, r.left),
        top: Math.max(clip.top, r.top),
        right: Math.min(clip.right, r.right),
        bottom: Math.min(clip.bottom, r.bottom),
      };
      if (inner.right <= inner.left || inner.bottom <= inner.top) return;
      ctx.save();
      ctx.beginPath();
      ctx.rect(inner.left, inner.top, inner.right - inner.left, inner.bottom - inner.top);
      ctx.clip();
      clipped = true;
    }
    // Text: each line box in the text colour, at about the share of it ink covers.
    const ink = (Number.parseInt(s.fontWeight, 10) || 400) >= 600 ? 0.45 : 0.32;
    for (let child = node.firstChild; child && !partial; child = child.nextSibling) {
      if (child.nodeType === Node.TEXT_NODE) {
        if (!shown || !child.nodeValue || !/\S/.test(child.nodeValue)) continue;
        range.selectNodeContents(child);
        for (const line of range.getClientRects()) {
          if (overlaps(line, inner)) fill(s.color, line, alpha * ink);
        }
      } else if (child.nodeType === Node.ELEMENT_NODE) {
        walk(child as Element, alpha, inner, false);
      }
    }
    if (clipped) ctx.restore();
  };

  let data: Uint8ClampedArray;
  try {
    walk(el, 1, view, true);
    ctx.setTransform(1, 0, 0, 1, 0, 0);
    data = ctx.getImageData(0, 0, cols, rows).data;
  } catch {
    // Something tainted the sample after all, or the walk failed: the background alone.
    partial = true;
    const plain = canvas.getContext("2d");
    data = new Uint8ClampedArray(cols * rows * 4);
    const bg = parseColor(rootStyle.backgroundColor);
    if (plain && bg && bg.a > 0) {
      for (let i = 0; i < cols * rows; i++) data.set([...bg.rgb, bg.a * 255], i * 4);
    }
  }

  let spriteMask: Uint8Array | undefined;
  if (sprite && sctx && spriteRects.length > 0) {
    spriteMask = new Uint8Array(cols * rows);
    const px = grid.block / dpr;
    for (const s of spriteRects) {
      // Blocks at least half covered by the picture are copied from it.
      const c0 = Math.max(0, Math.round((s.left - area.left) / px));
      const c1 = Math.min(cols, Math.round((s.right - area.left) / px));
      const r0 = Math.max(0, Math.round((s.top - area.top) / px));
      const r1 = Math.min(rows, Math.round((s.bottom - area.top) / px));
      for (let rr = r0; rr < r1; rr++) for (let cc = c0; cc < c1; cc++) spriteMask[rr * cols + cc] = 1;
    }
    tintSprite(sctx, cols, rows, colorMode);
  }
  return { data, sprite, spriteMask, partial };
}

/**
 * Greys the cross-origin pictures with a blend instead of per-pixel maths
 * (their pixels can't be read): `saturation` keeps each pixel's brightness
 * and takes the grey's (zero) saturation.
 */
function tintSprite(ctx: CanvasRenderingContext2D, cols: number, rows: number, mode: ColorMode) {
  if (mode === "true-color") return;
  // The blend paints grey where there is no picture too: keep a copy whose
  // alpha cuts it back to the pictures afterwards.
  const mask = document.createElement("canvas");
  mask.width = cols;
  mask.height = rows;
  mask.getContext("2d")?.drawImage(ctx.canvas, 0, 0);
  ctx.save();
  ctx.setTransform(1, 0, 0, 1, 0, 0);
  ctx.globalCompositeOperation = "saturation";
  ctx.globalAlpha = mode === "bw" ? 1 : 0.84;
  ctx.fillStyle = "rgb(128 128 128)";
  ctx.fillRect(0, 0, cols, rows);
  ctx.globalAlpha = 1;
  ctx.globalCompositeOperation = "destination-in";
  ctx.drawImage(mask, 0, 0);
  ctx.restore();
}
