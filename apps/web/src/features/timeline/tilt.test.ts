import { describe, expect, it } from "vitest";
import { tiltVars } from "./tilt";

describe("card tilt", () => {
  it("is flat at the centre", () => {
    const v = tiltVars(100, 50, 200, 100);
    expect(v.rx === 0 && v.ry === 0 && v.px === 0 && v.py === 0).toBe(true);
    expect([v.gx, v.gy]).toEqual([50, 50]);
  });

  it("brings the corner under the pointer forward; the pull is toward it", () => {
    // Top left: the top edge and the left edge come forward.
    expect(tiltVars(0, 0, 200, 100)).toEqual({ rx: -7, ry: 9, px: -6, py: -6, gx: 0, gy: 0 });
    // Bottom right.
    expect(tiltVars(200, 100, 200, 100)).toEqual({ rx: 7, ry: -9, px: 6, py: 6, gx: 100, gy: 100 });
  });

  it("stays within its limits outside the card and on odd sizes", () => {
    expect(tiltVars(-50, 400, 200, 100)).toEqual(tiltVars(0, 100, 200, 100));
    expect(tiltVars(10, 10, 0, 0)).toEqual(tiltVars(100, 50, 200, 100));
  });
});
