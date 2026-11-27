// The interface size zooms the app (CSS `zoom` on #root). Measurements
// (getBoundingClientRect, pointer coordinates, window size) are in window
// pixels; offsets, sizes and scroll positions set in CSS are in the zoomed
// app's pixels. Divide window pixels by `uiZoom(el)` before using them there.

/** Window pixels per CSS pixel at `el` (0.9 at a 90% interface size). */
export function uiZoom(el: HTMLElement | undefined): number {
  const w = el?.offsetWidth ?? 0;
  return el && w > 0 ? el.getBoundingClientRect().width / w : 1;
}
