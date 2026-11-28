import { QueryClient } from "@tanstack/solid-query";
import { afterEach, describe, expect, it, vi } from "vitest";
import { setTransport } from "../../api/client";
import { hiddenUnlocked, noteHiddenUnlocked } from "./lock";
import { startHidden } from "./state";

describe("hidden feeds across tabs", () => {
  afterEach(() => vi.useRealTimers());

  it("an idle tab doesn't lock them while someone reads in another", async () => {
    vi.useFakeTimers({ toFake: ["setInterval", "clearInterval", "Date"] });
    const locks: string[] = [];
    setTransport(async (req) => {
      const path = new URL(req.url).pathname;
      if (path.endsWith("/hidden/lock")) locks.push(path);
      const status = { unlocked: false, separate_password: false, idle_secs: 600 };
      return new Response(JSON.stringify(status), {
        status: 200,
        headers: { "content-type": "application/json" },
      });
    });
    const stop = startHidden(new QueryClient());
    await new Promise((r) => setTimeout(r, 10));
    noteHiddenUnlocked();
    const other = new BroadcastChannel("lumen-hidden");
    vi.advanceTimersByTime(9 * 60_000);
    other.postMessage("active");
    await new Promise((r) => setTimeout(r, 20));
    // Eleven minutes without input here, two since the other tab's.
    vi.advanceTimersByTime(2 * 60_000);
    expect(hiddenUnlocked()).toBe(true);
    expect(locks).toEqual([]);
    // Nobody anywhere for ten minutes: locked.
    vi.advanceTimersByTime(10 * 60_000);
    expect(hiddenUnlocked()).toBe(false);
    other.close();
    stop();
  });
});

describe("the hidden feeds' own password", () => {
  it("is filed under a name of its own for password managers", async () => {
    const { render } = await import("solid-js/web");
    const { HiddenPasswordUser } = await import("./UnlockHost");
    const host = document.createElement("form");
    const dispose = render(() => HiddenPasswordUser(), host);
    const user = host.querySelector("input");
    expect(user?.getAttribute("autocomplete")).toBe("username");
    expect(user?.value).toBe("lumen-hidden-feeds");
    dispose();
  });
});
