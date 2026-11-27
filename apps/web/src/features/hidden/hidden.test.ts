import { afterEach, describe, expect, it } from "vitest";
import { hiddenUnlocked, noteHiddenLocked, noteHiddenUnlocked, onHiddenLocked } from "./lock";
import { bootDecision, idleExpired } from "./state";

describe("hidden feeds on this page", () => {
  afterEach(() => noteHiddenLocked());

  it("lock after ten minutes without input", () => {
    const idle = 600_000;
    expect(idleExpired(0, 599_999, idle)).toBe(false);
    expect(idleExpired(0, 600_000, idle)).toBe(true);
    expect(idleExpired(100_000, 650_000, idle)).toBe(false);
  });

  it("a restarted app or a new tab doesn't keep them unlocked", () => {
    // The server says locked: nothing to do.
    expect(bootDecision(false, true, true)).toBe("none");
    // This tab unlocked them (a reload), or another open tab still holds them.
    expect(bootDecision(true, true, false)).toBe("keep");
    expect(bootDecision(true, false, true)).toBe("keep");
    // Nobody here unlocked them: lock (the app was closed and opened again).
    expect(bootDecision(true, false, false)).toBe("lock");
  });

  it("locking tells whoever holds hidden data to forget it, once", () => {
    let forgot = 0;
    const stop = onHiddenLocked(() => forgot++);
    noteHiddenUnlocked();
    expect(hiddenUnlocked()).toBe(true);
    noteHiddenLocked();
    noteHiddenLocked();
    expect(hiddenUnlocked()).toBe(false);
    expect(forgot).toBe(1);
    stop();
  });
});
