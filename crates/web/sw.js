// Lumen service worker:
// - push notifications sent by the server (click opens the entry);
// - a read-only offline cache (M7): the app itself, and recent read-only
//   API answers (subscriptions, lists, opened entries, settings), always
//   network-first; read/star changes made offline are queued and sent when
//   the connection is back.
// Cached API data is cleared on sign-in and sign-out (the page posts
// "clear-api"), so a shared browser never shows one account's data to another.

const SHELL = "lumen-shell-v1";
const API = "lumen-api-v1";
const QUEUE = "lumen-queue-v1";
const API_LIMIT = 400;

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

async function trim(cache, limit) {
  const keys = await cache.keys();
  for (let i = 0; i < keys.length - limit; i++) await cache.delete(keys[i]);
}

async function networkFirst(request, cacheName, limit) {
  const cache = await caches.open(cacheName);
  try {
    const response = await fetch(request);
    if (response.ok && response.status === 200) {
      await cache.put(request, response.clone());
      if (limit) trim(cache, limit);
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
      networkFirst(new Request("/", { credentials: "same-origin" }), SHELL).catch(
        () => new Response("Lumen is offline.", { status: 503, headers: { "content-type": "text/plain" } }),
      ),
    );
    return;
  }
  if (/\.(wasm|js|css|svg|woff2?)$/.test(url.pathname) || url.pathname.startsWith("/locales/")) {
    event.respondWith(networkFirst(req, SHELL, 60));
  }
});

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
