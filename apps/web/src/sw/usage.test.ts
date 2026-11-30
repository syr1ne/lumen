import { describe, expect, it } from "vitest";
import { AT, BYTES, USAGE_KEY, UsageIndex } from "./usage";

const ORIGIN = "https://lumen.test";
const NAME = "lumen-thumbs-v1";
const url = (n: string) => `${ORIGIN}/api/v1/proxy/image?url=${n}&w=200`;
const abs = (key: RequestInfo | URL) =>
  new URL(typeof key === "string" ? key : key instanceof URL ? key.href : key.url, ORIGIN).href;

/** Just enough of the Cache API, counting what the index does to it. */
class FakeCache {
  entries = new Map<string, Response>();
  puts: string[] = [];
  matches: string[] = [];
  async put(key: RequestInfo | URL, response: Response) {
    this.puts.push(abs(key));
    this.entries.set(abs(key), response);
  }
  async match(key: RequestInfo | URL) {
    this.matches.push(abs(key));
    return this.entries.get(abs(key))?.clone();
  }
  async keys() {
    return [...this.entries.keys()].map((u) => new Request(u));
  }
  async delete(key: RequestInfo | URL) {
    return this.entries.delete(abs(key));
  }
}

class FakeStorage {
  caches = new Map<string, FakeCache>();
  async open(name: string) {
    let cache = this.caches.get(name);
    if (!cache) {
      cache = new FakeCache();
      this.caches.set(name, cache);
    }
    return cache;
  }
  async match(key: RequestInfo | URL, options?: MultiCacheQueryOptions) {
    return this.caches.get(options?.cacheName ?? "")?.match(key);
  }
  async delete(name: string) {
    return this.caches.delete(name);
  }
}

function setup() {
  const storage = new FakeStorage();
  const make = (saveDelay = 0) =>
    new UsageIndex(
      NAME,
      storage as unknown as CacheStorage,
      (path) => path.startsWith("/__lumen/"),
      saveDelay,
    );
  return { storage, make };
}

/** A copy stored the way the worker stores it (with its time and size headers). */
async function seed(storage: FakeStorage, name: string, at: number, bytes = 10) {
  const cache = await storage.open(NAME);
  await cache.put(
    url(name),
    new Response("x".repeat(bytes), { headers: { [AT]: String(at), [BYTES]: String(bytes) } }),
  );
}

const LIMITS = { count: 2, bytes: 1_000_000 };

describe("the service worker's usage index", () => {
  it("marks a use without re-storing or reading the body", async () => {
    const { storage, make } = setup();
    await seed(storage, "a", 1_000);
    const usage = make();
    const cache = await storage.open(NAME);
    cache.puts = [];
    cache.matches = [];
    await usage.used(url("a"), 10, 100_000);
    // Only the index itself is written; the picture isn't touched.
    expect(cache.puts).toEqual([abs(USAGE_KEY)]);
    expect(cache.matches).toEqual([abs(USAGE_KEY)]);
  });

  it("doesn't save again for a use within a minute of the last", async () => {
    const { storage, make } = setup();
    const usage = make();
    await usage.stored(url("a"), 10, 100_000);
    const cache = await storage.open(NAME);
    cache.puts = [];
    await usage.used(url("a"), 10, 130_000);
    expect(cache.puts).toEqual([]);
  });

  it("evicts the least recently used, from the index alone", async () => {
    const { storage, make } = setup();
    const usage = make();
    for (const [n, at] of [
      ["a", 1_000],
      ["b", 2_000],
      ["c", 3_000],
    ] as const) {
      await seed(storage, n, at);
      await usage.stored(url(n), 10, at);
    }
    await usage.used(url("a"), 10, 100_000);
    const cache = await storage.open(NAME);
    cache.matches = [];
    await usage.trim(LIMITS);
    expect([...cache.entries.keys()].filter((k) => k !== abs(USAGE_KEY)).sort()).toEqual([
      url("a"),
      url("c"),
    ]);
    expect(cache.matches).toEqual([]);
  });

  it("rebuilds a missing index once from the stored headers, and keeps it across restarts", async () => {
    const { storage, make } = setup();
    await seed(storage, "a", 3_000);
    await seed(storage, "b", 1_000);
    await seed(storage, "c", 2_000);
    const cache = await storage.open(NAME);
    await make().trim(LIMITS);
    expect(cache.entries.has(url("b"))).toBe(false);
    expect(cache.entries.has(abs(USAGE_KEY))).toBe(true);

    // A restarted worker reads the saved index, not every entry.
    const usage = make();
    await usage.used(url("c"), 10, 100_000);
    await seed(storage, "d", 4_000);
    await usage.stored(url("d"), 10, 4_000);
    cache.matches = [];
    await usage.trim(LIMITS);
    expect(cache.matches).toEqual([]);
    expect(cache.entries.has(url("a"))).toBe(false);
    expect(cache.entries.has(url("c"))).toBe(true);
    expect(cache.entries.has(url("d"))).toBe(true);
  });

  it("forgets entries the browser dropped, so they don't count against the limits", async () => {
    const { storage, make } = setup();
    const usage = make();
    for (const [n, at] of [
      ["a", 1_000],
      ["b", 2_000],
      ["c", 3_000],
    ] as const) {
      await seed(storage, n, at);
      await usage.stored(url(n), 10, at);
    }
    const cache = await storage.open(NAME);
    cache.entries.delete(url("c"));
    await usage.trim(LIMITS);
    expect(cache.entries.has(url("a"))).toBe(true);
    expect(cache.entries.has(url("b"))).toBe(true);
    const saved = (await (await cache.match(USAGE_KEY))?.json()) as [string][];
    expect(saved.map(([u]) => u).sort()).toEqual([url("a"), url("b")]);
  });

  it("doesn't bring back a deleted cache with the old index", async () => {
    const { storage, make } = setup();
    const usage = make(20);
    const pending = usage.stored(url("a"), 10, 1_000);
    await new Promise((resolve) => setTimeout(resolve, 0));
    // Signed out while the save waits.
    usage.forget();
    await storage.delete(NAME);
    await pending;
    expect(storage.caches.get(NAME)?.entries.has(abs(USAGE_KEY)) ?? false).toBe(false);
  });
});
