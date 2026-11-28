import { describe, expect, it } from "vitest";
import { fitBox, parseColor } from "./capture";
import {
  ALPHA_LEVELS,
  alphaLevel,
  ashColor,
  blockLook,
  blockProgress,
  driftDirections,
  gridFor,
  inkRange,
  LIFE,
  MAX_BLOCKS,
  pickWave,
  type Rng,
  rowRuns,
  SIZE_STEPS,
  sizeStep,
  travel,
  waveDelays,
} from "./wave";

/** A seeded random source (Park–Miller), so the "random" waves are repeatable here. */
function seeded(seed: number): Rng {
  let s = seed;
  return () => {
    s = (s * 16807) % 2147483647;
    return (s - 1) / 2147483646;
  };
}

describe("gridFor", () => {
  it("covers the area with blocks of the asked size, the last ones cut short", () => {
    expect(gridFor(105, 40, 10)).toEqual({ block: 10, cols: 11, rows: 4 });
  });
  it("grows the blocks to stay under the cap", () => {
    const g = gridFor(2880, 1800, 20);
    expect(g.cols * g.rows).toBeLessThanOrEqual(MAX_BLOCKS);
    expect(g.block).toBeGreaterThan(20);
    expect(g.cols * g.block).toBeGreaterThanOrEqual(2880);
    expect(g.rows * g.block).toBeGreaterThanOrEqual(1800);
  });
  it("keeps small areas at the asked size", () => {
    expect(gridFor(300, 80, 12).block).toBe(12);
  });
  it("stops growing at maxBlock, even past the cap", () => {
    const g = gridFor(2880, 1800, 20, MAX_BLOCKS, 32);
    expect(g.block).toBe(32);
    expect(g.cols * g.rows).toBeGreaterThan(MAX_BLOCKS);
  });
  it("never goes below the asked size for maxBlock", () => {
    expect(gridFor(300, 80, 12, MAX_BLOCKS, 8).block).toBe(12);
  });
  it("gives a reader pane 12–14 px blocks at 2× (10 px asked), a list pane 10–11", () => {
    // At 1440 × 900 the reader is about 1015 × 830 CSS pixels, the list 590 × 830.
    const reader = gridFor(2030, 1660, 20, MAX_BLOCKS, 28);
    expect(reader.block / 2).toBeGreaterThanOrEqual(12);
    expect(reader.block / 2).toBeLessThanOrEqual(14);
    const list = gridFor(1180, 1660, 20, MAX_BLOCKS, 28);
    expect(list.block / 2).toBeLessThanOrEqual(11);
  });
});

describe("pickWave", () => {
  it("picks every kind, with angles and origins in range", () => {
    const rng = seeded(1);
    const kinds = new Set<string>();
    for (let i = 0; i < 60; i++) {
      const w = pickWave(rng);
      kinds.add(w.kind);
      if (w.kind === "sweep") expect(w.angle).toBeGreaterThanOrEqual(0);
      if (w.kind === "radial") expect(Math.abs(w.x - 0.5)).toBeLessThanOrEqual(0.6);
      if (w.kind === "noise") expect(w.cells).toBeGreaterThanOrEqual(2);
    }
    expect(kinds).toEqual(new Set(["sweep", "radial", "noise"]));
  });
  it("differs between runs (fresh random source)", () => {
    const a = waveDelays(pickWave(seeded(3)), 20, 10, seeded(3));
    const b = waveDelays(pickWave(seeded(4)), 20, 10, seeded(4));
    expect([...a]).not.toEqual([...b]);
  });
});

describe("waveDelays", () => {
  it("sweeps left to right at angle 0", () => {
    const d = waveDelays({ kind: "sweep", angle: 0 }, 10, 3, seeded(1), 0);
    for (let c = 1; c < 10; c++) expect(d[c] ?? 0).toBeGreaterThan(d[c - 1] ?? 0);
    expect(d[0]).toBeCloseTo(0);
    expect(d[9]).toBeCloseTo(1);
    // Same column, same delay without jitter.
    expect(d[10]).toBeCloseTo(d[0] ?? 0);
  });
  it("starts a radial wave at its origin", () => {
    const d = waveDelays({ kind: "radial", x: 0.5, y: 0.5 }, 9, 9, seeded(1), 0);
    const centre = d[4 * 9 + 4] ?? 1;
    expect(centre).toBeCloseTo(0);
    expect(Math.max(...d)).toBeCloseTo(1);
    expect(d[0] ?? 0).toBeGreaterThan(centre);
  });
  it("keeps every delay in [0, 1], jitter included, for every kind", () => {
    const rng = seeded(9);
    for (const wave of [
      { kind: "sweep", angle: 2.2 },
      { kind: "radial", x: 1.1, y: -0.1 },
      { kind: "noise", cells: 3, angle: 1 },
    ] as const) {
      const d = waveDelays(wave, 37, 23, rng);
      expect(d).toHaveLength(37 * 23);
      for (const v of d) {
        expect(v).toBeGreaterThanOrEqual(0);
        expect(v).toBeLessThanOrEqual(1);
      }
    }
  });
  it("jitters with the given random source only", () => {
    const wave = { kind: "noise", cells: 4, angle: 0 } as const;
    expect([...waveDelays(wave, 12, 8, seeded(5))]).toEqual([...waveDelays(wave, 12, 8, seeded(5))]);
  });
});

describe("driftDirections", () => {
  it("drifts along a sweep", () => {
    const d = driftDirections({ kind: "sweep", angle: 0 }, 6, 4, seeded(2));
    for (let i = 0; i < 24; i++) expect(d[i * 2] ?? 0).toBeGreaterThan(0);
  });
  it("drifts away from a radial origin", () => {
    const d = driftDirections({ kind: "radial", x: 0, y: 0 }, 6, 6, seeded(2));
    const last = 35;
    expect(d[last * 2] ?? 0).toBeGreaterThan(0);
    expect(d[last * 2 + 1] ?? 0).toBeGreaterThan(0);
  });
});

describe("a block's trip", () => {
  it("starts with the wave and lasts LIFE of the run", () => {
    expect(blockProgress(0, 0)).toBe(0);
    expect(blockProgress(LIFE, 0)).toBeCloseTo(1);
    expect(blockProgress(1 - LIFE, 1)).toBeCloseTo(0);
    expect(blockProgress(1, 1)).toBeCloseTo(1);
    expect(blockProgress(0.1, 0.8)).toBeLessThan(0);
  });
  it("snaps through the size steps and fades in levels", () => {
    expect(sizeStep(0)).toBe(0);
    expect(sizeStep(0.999)).toBe(SIZE_STEPS.length - 1);
    expect(sizeStep(2)).toBe(SIZE_STEPS.length - 1);
    expect(alphaLevel(0)).toBe(ALPHA_LEVELS);
    expect(alphaLevel(1)).toBe(0);
    expect(alphaLevel(0, 0.5)).toBe(ALPHA_LEVELS / 2);
    let last = { ...blockLook(0) };
    for (let q = 0.05; q <= 1; q += 0.05) {
      const look = blockLook(q);
      expect(SIZE_STEPS).toContain(look.scale);
      expect(Number.isInteger(look.alpha)).toBe(true);
      expect(look.scale).toBeLessThanOrEqual(last.scale);
      expect(look.alpha).toBeLessThanOrEqual(last.alpha);
      expect(look.travel).toBeGreaterThanOrEqual(last.travel);
      last = look;
    }
    // Slow at first: ash catching the wind.
    expect(travel(0.5)).toBeLessThan(0.5);
  });
});

describe("ash colours", () => {
  const light = inkRange([244, 243, 238], [23, 23, 26]);
  const neutral = { lo: [0, 0, 0], hi: [255, 255, 255] } as const;

  it("orders the theme's inks dark to light in both themes", () => {
    expect(light.lo).toEqual([23, 23, 26]);
    expect(inkRange([15, 15, 16], [236, 235, 230]).lo).toEqual([15, 15, 16]);
  });
  it("greys in bw, between the theme's inks", () => {
    const [r, g, b] = ashColor([200, 30, 30], "bw", neutral);
    expect(r).toBe(g);
    expect(g).toBe(b);
    const white = ashColor([255, 255, 255], "bw", light);
    expect(white).toEqual([244, 243, 238]);
    const black = ashColor([0, 0, 0], "bw", light);
    expect(black).toEqual([23, 23, 26]);
  });
  it("keeps a hint of colour in bw-hint, more with a bigger hint", () => {
    const red = (hint: number) => {
      const [r, , b] = ashColor([220, 40, 40], "bw-hint", neutral, hint);
      return r - b;
    };
    expect(red(0.16)).toBeGreaterThan(0);
    expect(red(0.55)).toBeGreaterThan(red(0.16));
  });
  it("doesn't tint greys while rounding (no pink specks on a plain background)", () => {
    for (const v of [17, 101, 237, 251]) {
      for (const mode of ["bw-hint", "true-color", "bw"] as const) {
        const [r, g, b] = ashColor([v, v, v], mode, neutral, 0.55, 0.7);
        expect(r).toBe(g);
        expect(g).toBe(b);
      }
    }
  });
  it("stays close to the real colour in true-color", () => {
    const [r, g, b] = ashColor([30, 120, 210], "true-color", light);
    expect(Math.abs(r - 30)).toBeLessThanOrEqual(8);
    expect(Math.abs(g - 120)).toBeLessThanOrEqual(8);
    expect(Math.abs(b - 210)).toBeLessThanOrEqual(8);
  });
});

describe("rowRuns", () => {
  it("merges neighbouring blocks into runs", () => {
    const on = new Set([0, 1, 2, 5, 7, 8]);
    expect(rowRuns(9, (c) => on.has(c))).toEqual([0, 3, 5, 6, 7, 9]);
    expect(rowRuns(4, () => false)).toEqual([]);
    expect(rowRuns(4, () => true)).toEqual([0, 4]);
  });
});

describe("parseColor", () => {
  it("reads the formats computed styles and tokens use", () => {
    expect(parseColor("#f4f3ee")).toEqual({ rgb: [244, 243, 238], a: 1 });
    expect(parseColor("#fff")).toEqual({ rgb: [255, 255, 255], a: 1 });
    expect(parseColor(" rgb(23, 23, 26) ")).toEqual({ rgb: [23, 23, 26], a: 1 });
    expect(parseColor("rgba(0, 0, 0, 0.5)")).toEqual({ rgb: [0, 0, 0], a: 0.5 });
    expect(parseColor("rgb(11 117 96 / 9%)")?.a).toBeCloseTo(0.09);
    expect(parseColor("color(srgb 1 0.5 0)")).toEqual({ rgb: [255, 127.5, 0], a: 1 });
    expect(parseColor("transparent")?.a).toBe(0);
    expect(parseColor("oklch(0.7 0.1 200)")).toBeUndefined();
  });
});

describe("fitBox", () => {
  const box = { x: 0, y: 0, w: 100, h: 100 };
  it("crops a wide picture to cover", () => {
    const f = fitBox({ w: 200, h: 100 }, box, "cover");
    expect(f).toMatchObject({ sx: 50, sw: 100, sh: 100, dw: 100, dh: 100 });
  });
  it("letterboxes a wide picture to contain", () => {
    const f = fitBox({ w: 200, h: 100 }, box, "contain");
    expect(f).toMatchObject({ sx: 0, sw: 200, dx: 0, dy: 25, dw: 100, dh: 50 });
  });
  it("stretches by default (fill)", () => {
    expect(fitBox({ w: 200, h: 100 }, box, "fill")).toMatchObject({ dw: 100, dh: 100, sw: 200 });
  });
});

describe("cellFor (the canvas's pixel)", () => {
  it("is a whole divisor of the block, about a quarter of it", async () => {
    const { cellFor } = await import(".");
    for (const block of [8, 10, 12, 16, 20, 22, 24, 28]) {
      const c = cellFor(block);
      expect(block % c).toBe(0);
      expect(c).toBeLessThanOrEqual(block / 4);
    }
    expect(cellFor(20)).toBe(5);
    expect(cellFor(28)).toBe(7);
    expect(cellFor(10)).toBe(2);
    // No divisor that small: full resolution.
    expect(cellFor(7)).toBe(1);
  });
});
