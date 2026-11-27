import { describe, expect, it } from "vitest";
import { clampWidth, keyWidth, LIST_SIZE, SIDEBAR_SIZE } from "./Resizer";

describe("pane widths", () => {
  it("stay within legacy's limits", () => {
    expect(clampWidth(SIDEBAR_SIZE, 100)).toBe(200);
    expect(clampWidth(SIDEBAR_SIZE, 999)).toBe(420);
    expect(clampWidth(LIST_SIZE, 450.4)).toBe(450);
  });
  it("follow the arrow keys, mirrored for a sidebar on the right", () => {
    expect(keyWidth(SIDEBAR_SIZE, 300, "ArrowRight", false, 1)).toBe(310);
    expect(keyWidth(SIDEBAR_SIZE, 300, "ArrowRight", true, 1)).toBe(340);
    expect(keyWidth(SIDEBAR_SIZE, 300, "ArrowRight", false, -1)).toBe(290);
    expect(keyWidth(SIDEBAR_SIZE, 300, "ArrowLeft", false, -1)).toBe(310);
    expect(keyWidth(SIDEBAR_SIZE, 415, "ArrowRight", true, 1)).toBe(420);
    expect(keyWidth(LIST_SIZE, 420, "Home", false, 1)).toBe(300);
    expect(keyWidth(LIST_SIZE, 420, "End", false, 1)).toBe(640);
    expect(keyWidth(LIST_SIZE, 420, "j", false, 1)).toBeUndefined();
  });
});
