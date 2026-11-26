// Lumen service worker:
// - push notifications sent by the server (click opens the entry);
// - a read-only offline cache (M7): the app itself, and recent read-only
//   API answers (subscriptions, lists, opened entries, settings), always
//   network-first; read/star changes made offline are queued and sent when
//   the connection is back.
// - instant first paint: the page reads this same API cache to show the
//   last known tree, list and article at once, then refreshes them from the
//   network (stale-while-revalidate; see `offline.rs`). The cache is capped
//   by size and entry count, oldest answers dropped first.
// Cached API data is cleared on sign-in and sign-out (the page posts
// "clear-api") and on a 401, and the page only reads answers stored under
// its own account marker (`/__lumen/owner`), so a shared browser never shows
// one account's data to another.

const SHELL = "lumen-shell-v1";
const API = "lumen-api-v1";
const QUEUE = "lumen-queue-v1";
const API_LIMIT = 600;
// Size cap for cached API answers; single answers above ITEM_LIMIT aren't kept.
const API_BYTES = 32 * 1024 * 1024;
const ITEM_LIMIT = 4 * 1024 * 1024;

// Read-only API answers worth keeping for offline reading.
const CACHEABLE = [
  /^\/api\/tree$/,
  /^\/api\/entries$/,
  /^\/api\/entries\/\d+$/,
  /^\/api\/entries\/\d+\/highlights$/,
  /^\/api\/feeds$/,
  /^\/api\/lists$/,
  /^\/api\/inboxes$/,
  /^\/api\/smart-folders$/,
  /^\/api\/settings\/(ui|ai|media)$/,
  /^\/api\/auth\/status$/,
  /^\/api\/account$/,
  /^\/api\/ai\/providers$/,
];

self.addEventListener("install", () => self.skipWaiting());
self.addEventListener("activate", (event) => {
  event.waitUntil(
    (async () => {
      const keep = [SHELL, API, QUEUE];
      for (const k of await caches.keys()) if (!keep.includes(k)) await caches.delete(k);
      await self.clients.claim();
    })(),
  );
});

function offlineJson(message, status = 503) {
  return new Response(JSON.stringify({ error: "offline", message }), {
    status,
    headers: { "content-type": "application/json" },
  });
}

const isMarker = (req) => new URL(req.url).pathname.startsWith("/__lumen/");

// Store an answer with its size and time; re-storing moves it to the end, so
// the oldest answers come first when trimming.
async function putSized(cache, request, response) {
  const body = await response.arrayBuffer();
  if (body.byteLength > ITEM_LIMIT) return;
  const headers = new Headers(response.headers);
  headers.set("x-lumen-bytes", String(body.byteLength));
  headers.set("x-lumen-at", String(Date.now()));
  await cache.delete(request);
  await cache.put(request, new Response(body, { status: response.status, statusText: response.statusText, headers }));
}

// Drop the oldest answers until the cache is under both limits.
async function trim(cache, limit, bytes) {
  const keys = (await cache.keys()).filter((k) => !isMarker(k));
  const sizes = [];
  let total = 0;
  for (const k of keys) {
    const hit = bytes ? await cache.match(k) : null;
    const n = (hit && Number(hit.headers.get("x-lumen-bytes"))) || 0;
    sizes.push(n);
    total += n;
  }
  let count = keys.length;
  for (let i = 0; i < keys.length && (count > limit || (bytes && total > bytes)); i++) {
    await cache.delete(keys[i]);
    total -= sizes[i];
    count--;
  }
}

let trimTimer = null;
function trimSoon(cache, limit, bytes) {
  if (trimTimer) return;
  trimTimer = setTimeout(() => {
    trimTimer = null;
    trim(cache, limit, bytes).catch(() => {});
  }, 2000);
}

async function networkFirst(request, cacheName, limit) {
  const cache = await caches.open(cacheName);
  try {
    const response = await fetch(request);
    // Signed out on the server (expired, password changed, disabled): forget
    // that account's cached data.
    if (response.status === 401) {
      await Promise.all([caches.delete(API), caches.delete(QUEUE)]);
      return response;
    }
    if (response.ok && response.status === 200) {
      if (cacheName === API) {
        // Stored in the background: the page gets the answer straight away.
        putSized(cache, request, response.clone())
          .then(() => trimSoon(cache, limit, API_BYTES))
          .catch(() => {});
      } else {
        await cache.put(request, response.clone());
      }
      replay();
    }
    return response;
  } catch (_) {
    const hit = await cache.match(request);
    if (hit) return hit;
    throw _;
  }
}

// Offline read/star changes: kept in order, sent when back online.
async function queueWrite(request) {
  const body = await request.text();
  const cache = await caches.open(QUEUE);
  const key = new Request(`/__queue/${Date.now()}-${Math.random().toString(36).slice(2)}`);
  await cache.put(key, new Response(body, { headers: { "content-type": "application/json" } }));
  return new Response(JSON.stringify({ affected: 0, queued: true }), {
    status: 200,
    headers: { "content-type": "application/json" },
  });
}

let replaying = false;
async function replay() {
  if (replaying) return;
  replaying = true;
  try {
    const cache = await caches.open(QUEUE);
    const keys = (await cache.keys()).sort((a, b) => (a.url < b.url ? -1 : 1));
    for (const key of keys) {
      const body = await (await cache.match(key)).text();
      let res;
      try {
        res = await fetch("/api/entries/state", {
          method: "POST",
          credentials: "same-origin",
          headers: { "content-type": "application/json" },
          body,
        });
      } catch (_) {
        return; // still offline
      }
      // Sent, or refused for good (e.g. signed out): either way, done with it.
      if (res.ok || (res.status >= 400 && res.status < 500)) await cache.delete(key);
      else return;
    }
  } finally {
    replaying = false;
  }
}

self.addEventListener("fetch", (event) => {
  const req = event.request;
  const url = new URL(req.url);
  if (url.origin !== self.location.origin) return;

  if (url.pathname.startsWith("/api/")) {
    if (url.pathname === "/api/events") return; // live stream
    if (req.method === "POST" && url.pathname === "/api/entries/state") {
      event.respondWith(
        fetch(req.clone()).catch(() => queueWrite(req)),
      );
      return;
    }
    // Other writes: send them from here, so a save made while the page is
    // unloading (a keepalive request) still completes.
    if (req.method !== "GET" && req.method !== "HEAD") {
      event.respondWith(fetch(req));
      return;
    }
    if (req.method === "GET" && CACHEABLE.some((r) => r.test(url.pathname))) {
      event.respondWith(
        networkFirst(req, API, API_LIMIT).catch(() =>
          offlineJson("You're offline, and this isn't saved on this device yet."),
        ),
      );
    }
    return;
  }
  if (req.method !== "GET" || url.pathname.startsWith("/public/")) return;

  // The app: pages fall back to the cached index (client-side routes).
  if (req.mode === "navigate") {
    event.respondWith(
      networkFirst(new Request("/", { credentials: "same-origin" }), SHELL)
        .then((res) => {
          event.waitUntil(cacheShellAssets(res.clone()));
          return res;
        })
        .catch(
          () => new Response("Lumen is offline.", { status: 503, headers: { "content-type": "text/plain" } }),
        ),
    );
    return;
  }
  // App files are only answered from the cache when offline; online, the
  // browser loads them as usual (intercepting them interferes with media).
  if (!self.navigator.onLine && (/\.(wasm|js|css|svg|woff2?)$/.test(url.pathname) || url.pathname.startsWith("/locales/"))) {
    event.respondWith(
      caches.open(SHELL).then((c) => c.match(req)).then((hit) => hit || fetch(req)),
    );
  }
});

// Keep this build's files (named in index.html) for offline use: fetched
// once per new build, older builds' files dropped.
async function cacheShellAssets(indexResponse) {
  try {
    const html = await indexResponse.text();
    const urls = new Set(["/favicon.svg", "/locales/zh-CN.json", "/locales/ja.json"]);
    for (const m of html.matchAll(/(?:href|src)="(\/[^"]+\.(?:wasm|js|css|svg))"/g)) urls.add(m[1]);
    for (const m of html.matchAll(/["'](\/[^"']+\.wasm)["']/g)) urls.add(m[1]);
    const cache = await caches.open(SHELL);
    for (const req of await cache.keys()) {
      const p = new URL(req.url).pathname;
      if (p !== "/" && !urls.has(p)) await cache.delete(req);
    }
    for (const u of urls) {
      if (!(await cache.match(u))) {
        try {
          const r = await fetch(u, { credentials: "same-origin" });
          if (r.ok) await cache.put(u, r);
        } catch (_) {}
      }
    }
  } catch (_) {}
}

self.addEventListener("message", (event) => {
  const msg = event.data;
  if (msg === "replay") event.waitUntil(replay());
  if (msg === "clear-api")
    event.waitUntil(Promise.all([caches.delete(API), caches.delete(QUEUE)]));
});

self.addEventListener("push", (event) => {
  let data = {};
  try {
    data = event.data ? event.data.json() : {};
  } catch (_) {
    data = { title: event.data ? event.data.text() : "Lumen" };
  }
  event.waitUntil(
    self.registration.showNotification(data.title || "Lumen", {
      body: data.body || "",
      tag: data.tag,
      icon: "/favicon.svg",
      data: { url: data.url || "/" },
    }),
  );
});

self.addEventListener("notificationclick", (event) => {
  event.notification.close();
  const url = new URL((event.notification.data && event.notification.data.url) || "/", self.location.origin).href;
  event.waitUntil(
    self.clients.matchAll({ type: "window", includeUncontrolled: true }).then((windows) => {
      for (const w of windows) {
        if (w.url.startsWith(self.location.origin) && "focus" in w) {
          return w.navigate(url).then((c) => (c || w).focus());
        }
      }
      return self.clients.openWindow(url);
    }),
  );
});
