import { describe, expect, it } from "vitest";
import {
  ATLAS_MAX_SIDE,
  atlasKeyframes,
  CELLS,
  cellBlock,
  createFrames,
  FRAME_MS,
  fillBlock,
  frameCount,
  framesPerColumn,
  type Plan,
  type SpriteDraw,
} from "./flipbook";
import { ALPHA_LEVELS, LIFE } from "./wave";

describe("frameCount", () => {
  it("has a frame per 60 Hz refresh, at least two", () => {
    expect(frameCount(250)).toBe(15);
    expect(frameCount(460)).toBe(28);
    expect(frameCount(10)).toBe(2);
    expect(frameCount(FRAME_MS * 20)).toBe(20);
  });
});

describe("cellBlock", () => {
  it("rounds a block up to whole cells", () => {
    for (const asked of [8, 10, 16, 20, 22, 24, 27, 28]) {
      const b = cellBlock(asked);
      expect(b % CELLS).toBe(0);
      expect(b).toBeGreaterThanOrEqual(asked);
      expect(b - asked).toBeLessThan(CELLS);
    }
    expect(cellBlock(20)).toBe(20);
    expect(cellBlock(22)).toBe(24);
    expect(cellBlock(1)).toBe(CELLS);
  });
});

describe("atlasKeyframes", () => {
  /** The transform a keyframe list gives at `x` (0–1): the last keyframe at or before it (all steps are cuts). */
  const at = (frames: Keyframe[], x: number) => {
    let value = frames[0]?.transform;
    for (const f of frames) if (Number(f.offset) <= x) value = f.transform;
    return value;
  };
  it("shows frame k during its slot, column by column", () => {
    const count = 15;
    const frames = atlasKeyframes(count, 4, 100, 50);
    for (let s = 0; s < 300; s++) {
      const x = s / 300;
      const k = Math.floor(x * count);
      const col = Math.floor(k / 4);
      expect(at(frames, x)).toBe(`translate(${-col * 100}px, ${-(k - col * 4) * 50}px)`);
    }
    expect(at(frames, 1)).toBe("translate(-300px, -100px)");
  });
  it("only cuts: between two offsets the transform never changes", () => {
    const frames = atlasKeyframes(6, 6, 10, 10);
    for (let i = 0; i < frames.length; i += 2) expect(frames[i]?.transform).toBe(frames[i + 1]?.transform);
    const offsets = frames.map((f) => Number(f.offset));
    expect(offsets).toEqual([...offsets].sort((a, b) => a - b));
    expect(offsets[0]).toBe(0);
    expect(offsets.at(-1)).toBe(1);
  });
  it("starts a new column before the atlas gets too tall", () => {
    expect(framesPerColumn(28, 254)).toBe(28);
    expect(framesPerColumn(28, 1000)).toBe(Math.floor(ATLAS_MAX_SIDE / 1000));
    expect(framesPerColumn(5, 100_000)).toBe(1);
  });
});

describe("fillBlock", () => {
  it("writes opaque words and blends see-through ones over what is there", () => {
    const px = new Uint32Array(4 * 4);
    fillBlock(px, 4, 4, 1, 1, 2, 2, 0x0000ff, 1);
    expect(px[5]).toBe(0xff0000ff);
    expect(px[0]).toBe(0);
    // Half-transparent blue over opaque red: an even mix, still opaque.
    fillBlock(px, 4, 4, 1, 1, 1, 1, 0xff0000, 0.5);
    const p = px[5] ?? 0;
    expect(p >>> 24).toBe(255);
    expect(p & 255).toBeGreaterThan(120);
    expect((p >> 16) & 255).toBeGreaterThan(120);
    // On an empty pixel it keeps its own colour and opacity.
    fillBlock(px, 4, 4, 0, 0, 1, 1, 0x00ff00, 0.5);
    expect(px[0]).toBe(((128 << 24) | 0x00ff00) >>> 0);
  });
  it("clips at the canvas edge", () => {
    const px = new Uint32Array(3 * 3);
    fillBlock(px, 3, 3, -1, 2, 3, 3, 0xffffff, 1);
    expect([...px].filter((w) => w !== 0)).toHaveLength(2);
  });
});

/** A 3 × 1 grid of blocks, no margin, all going at different times. */
function plan(mode: "appear" | "disappear", sprite = [0, 0, 0]): Plan {
  return {
    mode,
    cols: 3,
    rows: 1,
    Wc: 3 * CELLS,
    Hc: CELLS,
    CW: 3 * CELLS,
    CH: CELLS,
    ox: 0,
    oy: 0,
    reach: 0,
    active: Int32Array.of(0, 1, 2),
    color: Uint32Array.of(0x111111, 0x222222, 0x333333),
    sprite: Uint8Array.from(sprite),
    base: Float32Array.of(1, 1, 1),
    delays: Float32Array.of(0, 0.5, 1),
    dirs: new Float32Array(6),
  };
}
const blockAt = (px: Uint32Array, p: Plan, col: number) =>
  px[col * CELLS + CELLS / 2 + (CELLS / 2) * p.CW] ?? 0;

describe("createFrames", () => {
  const px = new Uint32Array(3 * CELLS * CELLS);
  it("disappear with still blocks: all in place at the start, all gone at the end", () => {
    const p = plan("disappear");
    const f = createFrames(p, true, 0);
    expect(f.draw(0, px)).toBe(3);
    expect(blockAt(px, p, 2) & 0xffffff).toBe(0x333333);
    expect(f.draw(1, px)).toBe(0);
    expect([...px].every((w) => w === 0)).toBe(true);
  });
  it("disappear without still blocks draws only the ones on their way", () => {
    const p = plan("disappear");
    const f = createFrames(p, false, 0);
    expect(f.draw(0, px)).toBe(0);
    // Early: the last block hasn't been reached (it leaves at 1 - LIFE), the middle one flies.
    f.draw(0.3, px);
    expect(blockAt(px, p, 2)).toBe(0);
    expect(blockAt(px, p, 1) >>> 24).toBeGreaterThan(0);
    // Past LIFE the first one (delay 0) has gone.
    f.draw(LIFE + 0.02, px);
    expect(blockAt(px, p, 0)).toBe(0);
  });
  it("appear keeps a landed block drawn for the grace time only", () => {
    const p = plan("appear");
    const landed = LIFE; // the first block (delay 0) lands at t = LIFE
    const f = createFrames(p, false, 0.05);
    f.draw(landed + 0.01, px);
    expect(blockAt(px, p, 0) & 0xffffff).toBe(0x111111);
    f.draw(landed + 0.1, px);
    expect(blockAt(px, p, 0)).toBe(0);
    // Drawn again from an earlier time, it starts over.
    f.draw(landed + 0.01, px);
    expect(blockAt(px, p, 0) & 0xffffff).toBe(0x111111);
    // With still blocks, landed blocks stay.
    createFrames(p, true, 0).draw(1, px);
    expect(blockAt(px, p, 0) & 0xffffff).toBe(0x111111);
    expect(blockAt(px, p, 2) & 0xffffff).toBe(0x333333);
  });
  it("keeps sprite blocks in place in a mask, and hands flying ones to the callback", () => {
    const p = plan("disappear", [0, 1, 0]);
    const calls: number[][] = [];
    const cb: SpriteDraw = (...args) => calls.push(args);
    const f = createFrames(p, true, 0);
    f.draw(0, px, cb);
    expect(calls).toEqual([]);
    expect([...(f.spriteStill ?? [])]).toEqual([0, 0xff000000, 0]);
    expect(blockAt(px, p, 1)).toBe(0);
    // The middle block (delay 0.5) is on its way at 0.4, at full size still.
    f.draw(0.4, px, cb);
    expect(f.spriteStill?.[1]).toBe(0);
    expect(calls).toHaveLength(1);
    expect(calls[0]?.slice(0, 2)).toEqual([1, 0]);
    expect(calls[0]?.[6]).toBeGreaterThan(0);
    expect(calls[0]?.[6]).toBeLessThanOrEqual(ALPHA_LEVELS);
  });
});
