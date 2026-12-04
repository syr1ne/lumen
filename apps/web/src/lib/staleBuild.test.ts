import { describe, expect, it, vi } from "vitest";
import { buildIsGone, failedFileOf, reloadOnStaleBuild } from "./staleBuild";

const CHUNK = "https://lumen.example/assets/Lightbox-abc123.js";

/** A server: what it answers for each address (a status), or no network at all. */
function server(answers: Record<string, number> | "down", page = "") {
  const asked: { url: string; method: string }[] = [];
  const fetch = vi.fn(async (url: string, init?: RequestInit) => {
    asked.push({ url, method: init?.method ?? "GET" });
    if (answers === "down") throw new TypeError("Failed to fetch");
    const status = answers[url] ?? 200;
    return { ok: status >= 200 && status < 300, status, text: async () => page };
  });
  return { fetch, asked };
}

function page(
  storage: () => Pick<Storage, "getItem" | "setItem">,
  opts: { online?: boolean; answers?: Record<string, number> | "down"; index?: string } = {},
) {
  const target = new EventTarget();
  const reload = vi.fn();
  let now = 1_000_000;
  const { fetch, asked } = server(opts.answers ?? { [CHUNK]: 404 }, opts.index);
  reloadOnStaleBuild({
    target,
    storage,
    reload,
    now: () => now,
    online: () => opts.online ?? true,
    fetch,
    origin: () => "https://lumen.example/feed/3",
    entry: () => "/assets/index-old111.js",
  });
  return {
    reload,
    asked,
    /** A lazy load fails; resolves once the page decided. */
    chunkFails: async (message = `Failed to fetch dynamically imported module: ${CHUNK}`) => {
      const event = Object.assign(new Event("vite:preloadError", { cancelable: true }), {
        payload: new TypeError(message),
      });
      target.dispatchEvent(event);
      // The check is a few promises: all settled by the next task.
      await new Promise((r) => setTimeout(r, 0));
      return event;
    },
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
  it("reloads the page once, not in a loop", async () => {
    const store = memory();
    const first = page(() => store);
    await first.chunkFails();
    expect(first.asked).toEqual([{ url: CHUNK, method: "HEAD" }]);
    expect(first.reload).toHaveBeenCalledTimes(1);
    // The reloaded page fails again at once: it stays (the error shows).
    const second = page(() => store);
    await second.chunkFails();
    expect(second.reload).not.toHaveBeenCalled();
    // A later upgrade, in the same tab: reloads again.
    second.later(61_000);
    await second.chunkFails();
    expect(second.reload).toHaveBeenCalledTimes(1);
  });

  it("doesn't reload when it can't note it", async () => {
    const blocked = page(() => {
      throw new DOMException("blocked", "SecurityError");
    });
    await blocked.chunkFails();
    expect(blocked.reload).not.toHaveBeenCalled();
  });

  it("leaves the error to the caller (Vite would otherwise answer the import with nothing)", async () => {
    const event = await page(memory).chunkFails();
    expect(event.defaultPrevented).toBe(false);
  });

  it("without the file's name (Safari), reloads when the server's page loads another build", async () => {
    const newer = page(memory, { index: '<script type="module" src="/assets/index-new222.js">' });
    await newer.chunkFails("Importing a module script failed.");
    expect(newer.asked).toEqual([{ url: "https://lumen.example/", method: "GET" }]);
    expect(newer.reload).toHaveBeenCalledTimes(1);
    const same = page(memory, { index: '<script type="module" src="/assets/index-old111.js">' });
    await same.chunkFails("Importing a module script failed.");
    expect(same.reload).not.toHaveBeenCalled();
  });
});

describe("a lazy chunk that failed for another reason (lu-z9d follow-up)", () => {
  it("offline: doesn't reload (nor ask the server)", async () => {
    const offline = page(memory, { online: false });
    await offline.chunkFails();
    expect(offline.asked).toEqual([]);
    expect(offline.reload).not.toHaveBeenCalled();
  });

  it("the network failing, or a 502: doesn't reload", async () => {
    const down = page(memory, { answers: "down" });
    await down.chunkFails();
    expect(down.reload).not.toHaveBeenCalled();
    const bad = page(memory, { answers: { [CHUNK]: 502 } });
    await bad.chunkFails();
    expect(bad.reload).not.toHaveBeenCalled();
    // The file is there: the connection dropped while it loaded.
    const there = page(memory, { answers: { [CHUNK]: 200 } });
    await there.chunkFails();
    expect(there.reload).not.toHaveBeenCalled();
  });

  it("only checks this server's files", async () => {
    const opts = {
      online: () => true,
      fetch: vi.fn(),
      origin: "https://lumen.example/",
      entry: () => undefined,
    };
    expect(await buildIsGone(new Error("Unable to preload CSS for https://cdn.example/a.css"), opts)).toBe(
      false,
    );
    expect(opts.fetch).not.toHaveBeenCalled();
  });

  it("finds the file the browser names", () => {
    expect(failedFileOf(new TypeError(`Failed to fetch dynamically imported module: ${CHUNK}`))).toBe(CHUNK);
    expect(failedFileOf(new TypeError(`error loading dynamically imported module: ${CHUNK}`))).toBe(CHUNK);
    expect(failedFileOf(new Error("Unable to preload CSS for /assets/Settings-x.css"))).toBe(
      "/assets/Settings-x.css",
    );
    expect(failedFileOf(new TypeError("Importing a module script failed."))).toBeUndefined();
  });
});
