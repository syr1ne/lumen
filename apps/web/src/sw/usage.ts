// When each cached answer was last used, and its size: the service worker
// evicts the least recently used by this index instead of reading every
// entry (or re-storing a body just to mark it used). Kept in memory, saved
// as one JSON entry in the same cache a few seconds after it changes, and
// checked against the cache's keys on each trim: entries the browser
// dropped leave the index, and entries it doesn't know (a lost or old
// index) are read once from their stored headers.

import { type CachedItem, evictions } from "./rules";

/** Headers stored with each kept copy: when it was stored (ms) and its body's size. */
export const AT = "x-lumen-at";
export const BYTES = "x-lumen-bytes";
/** Where a cache keeps its index. */
export const USAGE_KEY = "/__lumen/usage";
/** A use this soon after the last one doesn't change the order enough to save. */
const TOUCH_EVERY = 60_000;

interface Use {
  at: number;
  bytes: number;
}

export class UsageIndex {
  readonly #name: string;
  readonly #caches: CacheStorage;
  /** Paths never tracked nor evicted. */
  readonly #keep: (path: string) => boolean;
  readonly #saveDelay: number;
  #uses: Map<string, Use> | undefined;
  #loading: Promise<Map<string, Use>> | undefined;
  #dirty = false;
  #saving: Promise<void> | undefined;

  constructor(name: string, caches: CacheStorage, keep: (path: string) => boolean, saveDelay = 5_000) {
    this.#name = name;
    this.#caches = caches;
    this.#keep = keep;
    this.#saveDelay = saveDelay;
  }

  /** A copy was just stored (or re-stored). Resolves once the index is saved. */
  async stored(url: string, bytes: number, now = Date.now()): Promise<void> {
    (await this.#load()).set(url, { at: now, bytes });
    return this.#changed();
  }

  /** A stored copy was just used; `bytes` is its size, should the index not know it. */
  async used(url: string, bytes: number, now = Date.now()): Promise<void> {
    const uses = await this.#load();
    const use = uses.get(url);
    if (use && now - use.at < TOUCH_EVERY) return;
    uses.set(url, { at: now, bytes: use?.bytes ?? bytes });
    return this.#changed();
  }

  /** Drops the least recently used entries until the cache is within `limits`. */
  async trim(limits: { count: number; bytes: number }): Promise<void> {
    const uses = await this.#load();
    const cache = await this.#caches.open(this.#name);
    const started = Date.now();
    const present = new Set<string>();
    let changed = false;
    for (const req of await cache.keys()) {
      if (this.#untracked(req.url)) continue;
      present.add(req.url);
      if (uses.has(req.url)) continue;
      const hit = await cache.match(req);
      if (!hit || uses.has(req.url)) continue;
      uses.set(req.url, { at: Number(hit.headers.get(AT)) || 0, bytes: Number(hit.headers.get(BYTES)) || 0 });
      changed = true;
    }
    // Gone from the cache (the browser cleared it), unless stored since the keys were read.
    for (const [url, use] of uses) {
      if (!present.has(url) && use.at < started) {
        uses.delete(url);
        changed = true;
      }
    }
    const items: CachedItem[] = [];
    for (const [key, use] of uses) items.push({ key, at: use.at, bytes: use.bytes });
    for (const key of evictions(items, limits)) {
      await cache.delete(key);
      uses.delete(key);
      changed = true;
    }
    if (changed) {
      this.#dirty = true;
      await this.#save();
    }
  }

  /** The cache was deleted: start an empty index (and don't save the old one). */
  forget() {
    this.#uses = new Map();
    this.#loading = undefined;
    this.#dirty = false;
  }

  #untracked(url: string): boolean {
    const path = new URL(url).pathname;
    return path === USAGE_KEY || this.#keep(path);
  }

  #load(): Promise<Map<string, Use>> {
    if (this.#uses) return Promise.resolve(this.#uses);
    this.#loading ??= (async () => {
      const uses = new Map<string, Use>();
      try {
        const saved: unknown = await (await this.#caches.match(USAGE_KEY, { cacheName: this.#name }))?.json();
        if (Array.isArray(saved)) {
          for (const row of saved) {
            if (!Array.isArray(row)) continue;
            const [url, at, bytes] = row as unknown[];
            if (typeof url === "string" && typeof at === "number" && typeof bytes === "number")
              uses.set(url, { at, bytes });
          }
        }
      } catch {
        // Missing or unreadable: rebuilt from the cache on the next trim.
      }
      this.#loading = undefined;
      // forget() while loading: its empty index wins.
      this.#uses ??= uses;
      return this.#uses;
    })();
    return this.#loading;
  }

  /** Saves the index a little later, once for a burst of changes. */
  #changed(): Promise<void> {
    this.#dirty = true;
    this.#saving ??= new Promise<void>((resolve) => setTimeout(resolve, this.#saveDelay))
      .then(() => {
        this.#saving = undefined;
        return this.#save();
      })
      .catch(() => {});
    return this.#saving;
  }

  async #save() {
    const uses = this.#uses;
    if (!this.#dirty || !uses) return;
    this.#dirty = false;
    const rows = [...uses].map(([url, use]) => [url, use.at, use.bytes]);
    const cache = await this.#caches.open(this.#name);
    // forget() meanwhile: the cache was deleted; don't recreate it with old data.
    if (uses !== this.#uses) return;
    await cache.put(
      USAGE_KEY,
      new Response(JSON.stringify(rows), { headers: { "content-type": "application/json" } }),
    );
  }
}
