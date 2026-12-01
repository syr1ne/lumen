// Zoom and pan of the image in the lightbox. `scale` 1 is fitted to the
// screen; `x` / `y` move the image (CSS pixels) from its centred position.

export interface Zoom {
  scale: number;
  x: number;
  y: number;
}

export const FIT: Zoom = { scale: 1, x: 0, y: 0 };
/** Largest zoom: 8× the fitted size. */
export const ZOOM_MAX = 8;
/** One button press or `+` / `-` key. */
export const ZOOM_STEP = 1.5;
/** A double click or double tap zooms to this. */
export const ZOOM_DOUBLE = 2.5;

export const isFit = (z: Zoom) => z.scale <= 1 + 1e-3;

/**
 * Keeps the image covering the centre: it can move at most half of its
 * extra size each way. `w` / `h` are the fitted (unzoomed) size.
 */
export function clamp(z: Zoom, w: number, h: number): Zoom {
  const mx = ((z.scale - 1) * w) / 2;
  const my = ((z.scale - 1) * h) / 2;
  return { scale: z.scale, x: Math.min(mx, Math.max(-mx, z.x)), y: Math.min(my, Math.max(-my, z.y)) };
}

/**
 * Zooms by `factor`, keeping the point (`px`, `py`), measured from the
 * image's on-screen centre, under the pointer.
 */
export function zoomAt(z: Zoom, factor: number, px: number, py: number, w: number, h: number): Zoom {
  const scale = Math.min(ZOOM_MAX, Math.max(1, z.scale * factor));
  if (scale <= 1 + 1e-3) return FIT;
  const k = 1 - scale / z.scale;
  return clamp({ scale, x: z.x + px * k, y: z.y + py * k }, w, h);
}

/** Moves a zoomed image; a fitted one doesn't pan. */
export function pan(z: Zoom, dx: number, dy: number, w: number, h: number): Zoom {
  if (isFit(z)) return z;
  return clamp({ scale: z.scale, x: z.x + dx, y: z.y + dy }, w, h);
}

/** The CSS transform for the image. */
export function transform(z: Zoom): string {
  if (isFit(z)) return "";
  return `translate(${z.x.toFixed(1)}px, ${z.y.toFixed(1)}px) scale(${z.scale.toFixed(3)})`;
}

/** Wheel movement (any delta mode) to a zoom factor; a trackpad pinch comes with Ctrl. */
export function wheelFactor(deltaY: number, deltaMode: number, ctrl: boolean): number {
  const dy = deltaMode === 1 ? deltaY * 16 : deltaMode === 2 ? deltaY * 400 : deltaY;
  return Math.exp(-dy * (ctrl ? 0.01 : 0.0015));
}

/**
 * A horizontal swipe between slides: far enough, more sideways than
 * down, and not on a zoomed image (that pans). 1 = next, -1 = previous.
 */
export function swipeStep(dx: number, dy: number, zoomed: boolean): -1 | 0 | 1 {
  if (zoomed || Math.abs(dx) < 60 || Math.abs(dx) < Math.abs(dy) * 1.2) return 0;
  return dx < 0 ? 1 : -1;
}

/** A swipe down on a fitted picture closes the viewer: far enough, and more down than sideways. */
export function swipeClose(dx: number, dy: number, zoomed: boolean): boolean {
  return !zoomed && dy >= 90 && dy > Math.abs(dx) * 1.5;
}
