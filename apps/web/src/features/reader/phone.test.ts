import { describe, expect, it } from "vitest";
import { barAfterScroll, inSideScroller, progressOf, swipeAxis } from "./phone";

describe("phone reader: the bottom bar while scrolling", () => {
  const at = (top: number, last: number) => barAfterScroll({ top, last, height: 5000, view: 600 });
  it("hides scrolling down, shows scrolling up", () => {
    expect(at(400, 300)).toBe(true);
    expect(at(300, 400)).toBe(false);
  });
  it("stays as it is for small moves", () => {
    expect(at(405, 400)).toBeUndefined();
  });
  it("shows near the top and at the end", () => {
    expect(at(60, 20)).toBe(false);
    expect(at(4390, 4000)).toBe(false);
  });
  it("progress runs from 0 to 1", () => {
    expect(progressOf(0, 2000, 500)).toBe(0);
    expect(progressOf(750, 2000, 500)).toBe(0.5);
    expect(progressOf(1600, 2000, 500)).toBe(1);
    expect(progressOf(0, 400, 500)).toBe(1);
  });
});

describe("phone reader: swipes", () => {
  it("waits until the move says which way", () => {
    expect(swipeAxis(5, 3)).toBeUndefined();
    expect(swipeAxis(40, 10)).toBe("x");
    expect(swipeAxis(-40, 10)).toBe("x");
    // Diagonal is a scroll, not a swipe.
    expect(swipeAxis(30, 20)).toBe("y");
    expect(swipeAxis(2, 30)).toBe("y");
  });
  it("leaves swipes on sideways scrollers to them", () => {
    document.body.innerHTML = `<div id="scroller"><p><span id="text">a</span></p><pre id="pre"><code id="code">x</code></pre></div>`;
    const pre = document.getElementById("pre") as HTMLElement;
    pre.style.overflowX = "auto";
    Object.defineProperty(pre, "scrollWidth", { value: 900 });
    Object.defineProperty(pre, "clientWidth", { value: 300 });
    const stop = document.getElementById("scroller");
    expect(inSideScroller(document.getElementById("code"), stop)).toBe(true);
    expect(inSideScroller(document.getElementById("text"), stop)).toBe(false);
  });
});
