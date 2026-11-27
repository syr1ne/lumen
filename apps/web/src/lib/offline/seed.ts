// Instant first paint: before the first render, the session, the server's
// meta and the library (sidebar) are read from the service worker's cache
// and put in the query cache as stale data, so the app paints at once and
// refreshes them from the network right after (stale-while-revalidate).
// Only answers stored under the cached session's own account are used.

import type { QueryClient } from "@tanstack/solid-query";
import { keys } from "../../api/queries";
import { API_CACHE, OWNER_KEY } from "../../sw/rules";
import { workerSupported } from "./worker";

/** Gives up after this long: the network may be faster. */
const BUDGET_MS = 150;

async function cachedJson(cache: Cache, path: string): Promise<unknown> {
  const hit = await cache.match(new URL(path, location.origin).href, { ignoreVary: true });
  return hit?.ok ? ((await hit.json()) as unknown) : undefined;
}

async function seed(qc: QueryClient): Promise<void> {
  if (!workerSupported() || !navigator.serviceWorker.controller || typeof caches === "undefined") return;
  if (!(await caches.has(API_CACHE))) return;
  const cache = await caches.open(API_CACHE);
  const owner = await (await cache.match(OWNER_KEY))?.text();
  const session = (await cachedJson(cache, "/api/v1/auth/session")) as { user?: { id?: number } } | undefined;
  if (!owner || session?.user?.id === undefined || String(session.user.id) !== owner) return;
  const [meta, library] = await Promise.all([
    cachedJson(cache, "/api/v1/meta"),
    cachedJson(cache, "/api/v1/library"),
  ]);
  // updatedAt 1: shown now, stale at once, so the queries refetch on mount.
  const stale = { updatedAt: 1 };
  qc.setQueryData(keys.session, session, stale);
  if (meta) qc.setQueryData(keys.meta, meta, stale);
  if (library) qc.setQueryData(keys.library, library, stale);
}

/** Seeds the query cache from the device; never throws, never waits long. */
export function seedFromDevice(qc: QueryClient): Promise<void> {
  return Promise.race([
    seed(qc).catch(() => {}),
    new Promise<void>((resolve) => setTimeout(resolve, BUDGET_MS)),
  ]);
}
