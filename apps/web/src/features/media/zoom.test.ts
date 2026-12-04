import { describe, expect, it } from "vitest";
import {
  clamp,
  FIT,
  isFit,
  pan,
  swipeClose,
  swipeStep,
  transform,
  wheelFactor,
  ZOOM_MAX,
  zoomAt,
} from "./zoom";

describe("lightbox zoom", () => {
  it("zooms at the pointer and keeps the image on screen", () => {
    const z = zoomAt(FIT, 2, 100, 0, 800, 600);
    expect(z.scale).toBe(2);
    // The point 100 px right of the centre stays under the pointer.
    expect(z.x).toBe(-100);
    expect(z.y).toBe(0);
    // Never more than 8×, never less than fitted.
    expect(zoomAt(z, 100, 0, 0, 800, 600).scale).toBe(ZOOM_MAX);
    expect(zoomAt(z, 0.1, 0, 0, 800, 600)).toEqual(FIT);
  });

  it("pans only a zoomed image, within its extra size", () => {
    expect(pan(FIT, 50, 50, 800, 600)).toEqual(FIT);
    const z = { scale: 2, x: 0, y: 0 };
    expect(pan(z, 1000, -1000, 800, 600)).toEqual({ scale: 2, x: 400, y: -300 });
    expect(clamp({ scale: 1.5, x: -999, y: 10 }, 800, 600)).toEqual({ scale: 1.5, x: -200, y: 10 });
  });

  it("writes the transform, empty when fitted", () => {
    expect(transform(FIT)).toBe("");
    expect(transform({ scale: 2, x: -100, y: 5 })).toBe("translate(-100.0px, 5.0px) scale(2.000)");
    expect(isFit({ scale: 1.0001, x: 0, y: 0 })).toBe(true);
  });

  it("turns wheel and pinch movement into a factor", () => {
    expect(wheelFactor(-100, 0, false)).toBeGreaterThan(1);
    expect(wheelFactor(100, 0, false)).toBeLessThan(1);
    // A trackpad pinch (Ctrl) zooms faster per pixel; lines count as 16 px.
    expect(wheelFactor(-10, 0, true)).toBeCloseTo(wheelFactor(-10 * (0.01 / 0.0015), 0, false));
    expect(wheelFactor(-1, 1, false)).toBeCloseTo(wheelFactor(-16, 0, false));
  });

  it("swipes sideways between slides, not when zoomed or mostly vertical", () => {
    expect(swipeStep(-120, 10, false)).toBe(1);
    expect(swipeStep(120, -10, false)).toBe(-1);
    expect(swipeStep(-40, 0, false)).toBe(0);
    expect(swipeStep(-120, 200, false)).toBe(0);
    expect(swipeStep(-120, 0, true)).toBe(0);
  });

  it("closes on a swipe down, not sideways, short or zoomed", () => {
    expect(swipeClose(10, 120, false)).toBe(true);
    expect(swipeClose(0, 60, false)).toBe(false);
    expect(swipeClose(100, 120, false)).toBe(false);
    expect(swipeClose(0, -200, false)).toBe(false);
    expect(swipeClose(0, 200, true)).toBe(false);
  });
});
