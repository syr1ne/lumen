import { describe, expect, it } from "vitest";
import { createCalm, RAPID_MS } from "./calm";

describe("createCalm (the rapid-switch rule)", () => {
  const clock = () => {
    let t = 1000;
    return { now: () => t, at: (ms: number) => (t = ms) };
  };

  it("lets the first trigger of an area animate", () => {
    const c = clock();
    expect(createCalm(c.now)("list")).toBe(true);
  });

  it("shows a trigger within RAPID_MS of the previous one at once", () => {
    const c = clock();
    const calm = createCalm(c.now);
    calm("list");
    c.at(1000 + RAPID_MS - 1);
    expect(calm("list")).toBe(false);
  });

  it("animates again after a pause", () => {
    const c = clock();
    const calm = createCalm(c.now);
    calm("list");
    c.at(1000 + RAPID_MS);
    expect(calm("list")).toBe(true);
  });

  it("keeps a run of quick triggers instant until people pause", () => {
    const c = clock();
    const calm = createCalm(c.now);
    const seen = [0, 200, 400, 600, 800].map((dt) => {
      c.at(1000 + dt);
      return calm("tabs");
    });
    // Each came 200 ms after the one before: only the first animates,
    // although the last is far more than RAPID_MS after the first.
    expect(seen).toEqual([true, false, false, false, false]);
    c.at(1800 + RAPID_MS + 1);
    expect(calm("tabs")).toBe(true);
  });

  it("keeps areas apart", () => {
    const c = clock();
    const calm = createCalm(c.now);
    calm("menu");
    c.at(1050);
    expect(calm("timeline")).toBe(true);
    expect(calm("menu")).toBe(false);
  });

  it("takes another gap", () => {
    const c = clock();
    const calm = createCalm(c.now, 100);
    calm("a");
    c.at(1100);
    expect(calm("a")).toBe(true);
  });
});
