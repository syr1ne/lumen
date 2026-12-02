import { describe, expect, it, vi } from "vitest";
import { reloadOnStaleBuild } from "./staleBuild";

function page(storage: () => Pick<Storage, "getItem" | "setItem">) {
  const target = new EventTarget();
  const reload = vi.fn();
  let now = 1_000_000;
  reloadOnStaleBuild({ target, storage, reload, now: () => now });
  return {
    reload,
    chunkFails: () => target.dispatchEvent(new Event("vite:preloadError", { cancelable: true })),
    later: (ms: number) => {
      now += ms;
    },
  };
}

function memory(): Pick<Storage, "getItem" | "setItem"> {
  const values = new Map<string, string>();
  return { getItem: (k) => values.get(k) ?? null, setItem: (k, v) => void values.set(k, v) };
}

describe("a lazy chunk of an older build", () => {
  it("reloads the page once, not in a loop", () => {
    const store = memory();
    const first = page(() => store);
    first.chunkFails();
    expect(first.reload).toHaveBeenCalledTimes(1);
    // The reloaded page fails again at once: it stays (the error shows).
    const second = page(() => store);
    second.chunkFails();
    expect(second.reload).not.toHaveBeenCalled();
    // A later upgrade, in the same tab: reloads again.
    second.later(61_000);
    second.chunkFails();
    expect(second.reload).toHaveBeenCalledTimes(1);
  });

  it("doesn't reload when it can't note it", () => {
    const blocked = page(() => {
      throw new DOMException("blocked", "SecurityError");
    });
    blocked.chunkFails();
    expect(blocked.reload).not.toHaveBeenCalled();
  });
});
