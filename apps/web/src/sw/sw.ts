/// <reference lib="webworker" />
// Lumen's service worker (browsers only; the desktop app never registers
// it). Built on its own by vite.config.ts into dist/sw.js, scope `/`.
//
// - Thumbnails (`/api/v1/proxy/image?…&w=`): cache first, in their own
//   cache capped by count and size, so grids show at once on a revisit and
//   offline. Full-size images, media and everything else not listed here
//   go straight to the network.
// - Offline reading: the app shell (this build's files) and recent
//   read-only API answers (session, library, lists of entries, opened
//   entries, preferences, playback) are kept, network first. Whenever
//   the network fails (not only when the browser says it is offline), the
//   last stored answer is served, marked `x-lumen-offline: 1`. Caches are
//   capped by count and size; the least recently used answers go first.
// - Account safety: cached API answers and thumbnails are dropped on
//   sign-out (the page asks), on any 401, and when another account signs
//   in (owner marker). Neither keeps answers to a session that unlocked
//   hidden feeds.
// - Web Push: shows the server's notifications; a click focuses Lumen and
//   opens the entry.
//
// Read / star / read-later changes are not queued here: the page writes
// them to its own queue first (lib/offline/queue.ts), so they survive with
// or without this worker.

import {
  API_CACHE,
  API_LIMITS,
  ASSET_LIMITS,
  type CachedItem,
  evictions,
  isServerDown,
  mayKeep,
  notificationPath,
  OWNER_KEY,
  routeFor,
  SHELL_PREFIX,
  THUMB_CACHE,
  THUMB_LIMITS,
} from "./rules";

declare const self: ServiceWorkerGlobalScope;
/** Injected at build time: a hash of index.html, and the files it loads. */
declare const __SW_VERSION__: string;
declare const __SW_SHELL__: string[];

const SHELL = `${SHELL_PREFIX}${__SW_VERSION__}`;
const INDEX = "/";
const AT = "x-lumen-at";
const BYTES = "x-lumen-bytes";

self.addEventListener("install", (event) => {
  event.waitUntil(
    (async () => {
      const cache = await caches.open(SHELL);
      // Best effort: a file that fails now is cached when it next loads.
      await Promise.all(
        [INDEX, ...__SW_SHELL__].map((u) =>
          fetch(u, { credentials: "same-origin" })
            .then((r) => (r.ok ? cache.put(u, r) : undefined))
            .catch(() => undefined),
        ),
      );
      await self.skipWaiting();
    })(),
  );
});

self.addEventListener("activate", (event) => {
  event.waitUntil(
    (async () => {
      for (const name of await caches.keys()) {
        // Older builds' files; any other cache this origin's workers made.
        if (name !== SHELL && name !== API_CACHE && name !== THUMB_CACHE) await caches.delete(name);
      }
      await self.clients.claim();
    })(),
  );
});

/** Stores a copy with its size and time (re-storing moves it to the newest end). */
async function putSized(cache: Cache, key: Request | string, response: Response, itemBytes: number) {
  const body = await response.arrayBuffer();
  if (body.byteLength > itemBytes) return;
  const headers = new Headers(response.headers);
  headers.set(BYTES, String(body.byteLength));
  headers.set(AT, String(Date.now()));
  await cache.put(
    key,
    new Response(body, { status: response.status, statusText: response.statusText, headers }),
  );
}

/** Marks a cached answer as just used (least-recently-used order). */
async function touch(cache: Cache, key: Request, hit: Response) {
  const at = Number(hit.headers.get(AT)) || 0;
  // Once a minute is enough.
  if (Date.now() - at < 60_000) return;
  const headers = new Headers(hit.headers);
  headers.set(AT, String(Date.now()));
  await cache.put(key, new Response(await hit.clone().arrayBuffer(), { status: hit.status, headers }));
}

async function trim(name: string, limits: { count: number; bytes: number }) {
  const cache = await caches.open(name);
  const items: CachedItem[] = [];
  for (const req of await cache.keys()) {
    const path = new URL(req.url).pathname;
    // The marker, the shell page and this build's own files stay.
    if (path.startsWith("/__lumen/") || path === INDEX || __SW_SHELL__.includes(path)) continue;
    const hit = await cache.match(req);
    items.push({
      key: req.url,
      at: Number(hit?.headers.get(AT)) || 0,
      bytes: Number(hit?.headers.get(BYTES)) || 0,
    });
  }
  for (const key of evictions(items, limits)) await cache.delete(key);
}

const trimTimers = new Map<string, ReturnType<typeof setTimeout>>();
function trimSoon(name: string, limits: { count: number; bytes: number }) {
  if (trimTimers.has(name)) return;
  trimTimers.set(
    name,
    setTimeout(() => {
      trimTimers.delete(name);
      trim(name, limits).catch(() => {});
    }, 2_000),
  );
}

function offlineJson(): Response {
  return new Response(
    JSON.stringify({ error: "offline", message: "You're offline, and this isn't saved on this device yet." }),
    { status: 503, headers: { "content-type": "application/json", "x-lumen-offline": "1" } },
  );
}

/** The stored answer, marked as coming from the device. */
function fromDevice(hit: Response): Response {
  const headers = new Headers(hit.headers);
  headers.set("x-lumen-offline", "1");
  return new Response(hit.body, { status: hit.status, statusText: hit.statusText, headers });
}

async function apiNetworkFirst(event: FetchEvent): Promise<Response> {
  const req = event.request;
  const cache = await caches.open(API_CACHE);
  let response: Response | undefined;
  try {
    response = await fetch(req);
  } catch {
    // No connection: fall through to the cache.
  }
  if (response && !isServerDown(response.status)) {
    if (response.status === 401) {
      // Signed out on the server (expired, revoked, password changed):
      // forget this account's data. The page keeps its queued changes.
      event.waitUntil(forgetAccount());
    } else if (response.status === 200 && mayKeep(new URL(req.url), response.headers)) {
      event.waitUntil(
        putSized(cache, req, response.clone(), API_LIMITS.itemBytes).then(() =>
          trimSoon(API_CACHE, API_LIMITS),
        ),
      );
    }
    return response;
  }
  const hit = await cache.match(req, { ignoreVary: true });
  if (hit) {
    event.waitUntil(touch(cache, req, hit).catch(() => {}));
    return fromDevice(hit);
  }
  return response ?? offlineJson();
}

/** Drops everything kept for the signed-in account. */
async function forgetAccount() {
  await Promise.all([caches.delete(API_CACHE), caches.delete(THUMB_CACHE)]);
}

/** A thumbnail: the same address is always the same picture, so the stored copy is used. */
async function thumbnail(event: FetchEvent): Promise<Response> {
  const req = event.request;
  const cache = await caches.open(THUMB_CACHE);
  const hit = await cache.match(req);
  if (hit) {
    event.waitUntil(touch(cache, req, hit).catch(() => {}));
    return hit;
  }
  const response = await fetch(req);
  if (response.status === 401) event.waitUntil(forgetAccount());
  else if (response.status === 200 && mayKeep(new URL(req.url), response.headers)) {
    event.waitUntil(
      putSized(cache, req, response.clone(), THUMB_LIMITS.itemBytes).then(() =>
        trimSoon(THUMB_CACHE, THUMB_LIMITS),
      ),
    );
  }
  return response;
}

const OFFLINE_PAGE = `<!doctype html><meta charset="utf-8"><meta name="viewport" content="width=device-width">
<title>Lumen</title><style>body{font:16px system-ui,sans-serif;margin:0;display:grid;place-items:center;min-height:100vh;color:#222;background:#fafafa}
@media (prefers-color-scheme:dark){body{color:#ddd;background:#111}}a{color:inherit}</style>
<main><p>Lumen is offline, and isn't saved on this device yet.</p><p><a href="">Try again</a></p></main>`;

async function navigate(event: FetchEvent): Promise<Response> {
  const cache = await caches.open(SHELL);
  try {
    const response = await fetch(event.request);
    if (response.ok && (response.headers.get("content-type") ?? "").includes("text/html")) {
      // Every route answers with index.html: keep it as the shell.
      event.waitUntil(cache.put(INDEX, response.clone()));
      return response;
    }
    if (!isServerDown(response.status)) return response;
  } catch {
    // No connection.
  }
  const hit = await cache.match(INDEX);
  return (
    hit ??
    new Response(OFFLINE_PAGE, { status: 503, headers: { "content-type": "text/html; charset=utf-8" } })
  );
}

/** Build files have hashed names: the cached copy is always right. */
async function asset(event: FetchEvent): Promise<Response> {
  const cache = await caches.open(SHELL);
  const hit = await cache.match(event.request);
  if (hit) return hit;
  const response = await fetch(event.request);
  if (response.ok && response.status === 200) {
    event.waitUntil(
      putSized(cache, event.request, response.clone(), ASSET_LIMITS.itemBytes).then(() =>
        trimSoon(SHELL, ASSET_LIMITS),
      ),
    );
  }
  return response;
}

self.addEventListener("fetch", (event) => {
  const req = event.request;
  const url = new URL(req.url);
  if (url.origin !== self.location.origin) return;
  switch (routeFor(req.method, url.pathname, req.mode, url.search)) {
    case "api-cache":
      event.respondWith(apiNetworkFirst(event));
      return;
    case "thumb":
      event.respondWith(thumbnail(event));
      return;
    case "navigate":
      event.respondWith(navigate(event));
      return;
    case "asset":
      event.respondWith(asset(event));
      return;
    default:
      // The live stream, writes, full-size images, media: straight to the network.
      return;
  }
});

/** Drops cached API answers when another account's are there. */
async function claimOwner(id: number) {
  const cache = await caches.open(API_CACHE);
  const owner = await (await cache.match(OWNER_KEY))?.text();
  if (owner === String(id)) return;
  if (owner !== undefined) await forgetAccount();
  await (await caches.open(API_CACHE)).put(OWNER_KEY, new Response(String(id)));
}

self.addEventListener("message", (event) => {
  const msg = event.data as { type?: string; id?: number } | undefined;
  if (msg?.type === "clear-api") event.waitUntil(forgetAccount());
  if (msg?.type === "owner" && typeof msg.id === "number") event.waitUntil(claimOwner(msg.id));
});

interface PushData {
  title?: string;
  body?: string;
  url?: string;
  tag?: string;
}

self.addEventListener("push", (event) => {
  let data: PushData = {};
  try {
    data = (event.data?.json() as PushData) ?? {};
  } catch {
    data = { title: event.data?.text() ?? "Lumen" };
  }
  event.waitUntil(
    (async () => {
      const windows = await self.clients.matchAll({ type: "window", includeUncontrolled: true });
      // A focused Lumen shows it in the page already (a toast).
      if (windows.some((w) => w.focused && w.visibilityState === "visible")) return;
      await self.registration.showNotification(data.title || "Lumen", {
        body: data.body ?? "",
        ...(data.tag ? { tag: data.tag } : {}),
        data: { url: notificationPath(data.url, self.location.origin) },
      });
    })(),
  );
});

self.addEventListener("notificationclick", (event) => {
  event.notification.close();
  const path = notificationPath(
    (event.notification.data as { url?: unknown } | null)?.url,
    self.location.origin,
  );
  event.waitUntil(
    (async () => {
      const windows = await self.clients.matchAll({ type: "window", includeUncontrolled: true });
      const open = windows.find((w) => new URL(w.url).origin === self.location.origin);
      if (open) {
        // The page routes it without reloading (lib/offline/worker.ts).
        open.postMessage({ type: "navigate", url: path });
        await open.focus();
        return;
      }
      await self.clients.openWindow(path);
    })(),
  );
});
