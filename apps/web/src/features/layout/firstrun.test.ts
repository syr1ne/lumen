import { describe, expect, it } from "vitest";
import { versionNews } from "./FirstRun";
import { currentReadStyle, type ReadStyle, readStylePrefs, STARTER_FEEDS } from "./Welcome";

describe("versionNews", () => {
  it("records the first version quietly and announces changes", () => {
    expect(versionNews("", "0.2.0")).toBe("record");
    expect(versionNews("0.1.0", "0.2.0")).toBe("announce");
    expect(versionNews("0.2.0", "0.2.0")).toBe("none");
    expect(versionNews("0.2.0", undefined)).toBe("none");
  });
});

describe("reading styles", () => {
  it("round-trips through the mark-read preferences", () => {
    for (const style of ["open", "scroll", "screen"] as ReadStyle[]) {
      const p = readStylePrefs(style);
      expect(currentReadStyle(p.open, p.scroll, p.render)).toBe(style);
    }
  });
  it("matches no style for other combinations", () => {
    expect(currentReadStyle(false, false, false)).toBeUndefined();
    expect(currentReadStyle(true, false, true)).toBeUndefined();
  });
});

describe("starter feeds", () => {
  it("are https and distinct", () => {
    expect(STARTER_FEEDS).toHaveLength(8);
    expect(new Set(STARTER_FEEDS.map((f) => f.url)).size).toBe(8);
    for (const f of STARTER_FEEDS) expect(f.url.startsWith("https://")).toBe(true);
  });
});
