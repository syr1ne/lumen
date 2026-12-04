// What the service worker caches, and which cached answers it drops when
// the cache is over its limits. Plain functions (no worker globals), so the
// unit tests run them.

/** Cache names. The shell cache is per build; the API and thumbnail caches are shared. */
export const API_CACHE = "lumen-api-v1";
export const THUMB_CACHE = "lumen-thumbs-v1";
export const SHELL_PREFIX = "lumen-shell-";
/** Where the API cache records whose data it holds. */
export const OWNER_KEY = "/__lumen/owner";

/** Limits for cached API answers (legacy's, sw.js:19-22). */
export const API_LIMITS = { count: 600, bytes: 32 * 1024 * 1024, itemBytes: 4 * 1024 * 1024 };
/**
 * Thumbnails from the image proxy (`?w=`): a few thousand small pictures,
 * so grids show at once on a revisit and offline. Bigger ones (a GIF passed
 * through as it is) aren't kept.
 */
export const THUMB_LIMITS = { count: 1500, bytes: 160 * 1024 * 1024, itemBytes: 2 * 1024 * 1024 };
/** Lazy chunks, fonts and other build files cached as they load. */
export const ASSET_LIMITS = { count: 300, bytes: 48 * 1024 * 1024, itemBytes: 8 * 1024 * 1024 };

/** Read-only API answers worth keeping for offline reading. */
const CACHEABLE: readonly RegExp[] = [
  /^\/api\/v1\/auth\/session$/,
  /^\/api\/v1\/meta$/,
  /^\/api\/v1\/library$/,
  /^\/api\/v1\/entries$/,
  /^\/api\/v1\/entries\/\d+$/,
  /^\/api\/v1\/account\/preferences$/,
  /^\/api\/v1\/playback$/,
];

/** Whether a GET to this path is kept for offline use. */
export function isCacheableApi(pathname: string): boolean {
  return CACHEABLE.some((r) => r.test(pathname));
}

/**
 * Whether an answer may be kept on the device. Never one that may hold
 * hidden feeds (ADR 0018): asked for them (`hidden_feeds`, `include_hidden`),
 * or answered to a session that unlocked them (`x-lumen-hidden`).
 */
export function mayKeep(url: URL, headers: Headers): boolean {
  // Hidden feeds' answers, and "not ready yet" answers to thumbnails.
  if (headers.has("x-lumen-hidden") || headers.has("x-lumen-pending")) return false;
  return !url.searchParams.has("hidden_feeds") && !url.searchParams.has("include_hidden");
}

/**
 * A thumbnail the server made (`/api/v1/proxy/image?url=…&w=…`): the same
 * address always answers the same picture. Full-size images (no `w`) and
 * downloads go to the network.
 */
export function isThumbnail(pathname: string, search: string): boolean {
  if (pathname !== "/api/v1/proxy/image") return false;
  const q = new URLSearchParams(search);
  return q.has("url") && /^[1-9]\d*$/.test(q.get("w") ?? "") && !q.has("download");
}

/** How the worker handles a same-origin request. */
type Route = "api-cache" | "thumb" | "pass" | "navigate" | "asset";

export function routeFor(method: string, pathname: string, mode: string, search = ""): Route {
  if (method !== "GET") return "pass";
  if (isThumbnail(pathname, search)) return "thumb";
  if (pathname.startsWith("/api/")) return isCacheableApi(pathname) ? "api-cache" : "pass";
  // The server's own pages (the desktop app's YouTube player) aren't the
  // app: kept as the shell, one would answer every offline navigation.
  if (pathname.startsWith("/embed/")) return "pass";
  if (mode === "navigate") return "navigate";
  if (pathname.startsWith("/assets/")) return "asset";
  return "pass";
}

/** The content types a build file may have, by its extension. */
const BUILD_FILE_TYPES: Readonly<Record<string, RegExp>> = {
  js: /^(text|application)\/javascript$/,
  mjs: /^(text|application)\/javascript$/,
  css: /^text\/css$/,
  woff2: /^(font\/woff2|application\/font-woff2)$/,
  woff: /^(font\/woff|application\/font-woff)$/,
  ttf: /^(font\/ttf|font\/sfnt|application\/x-font-ttf)$/,
  otf: /^(font\/otf|font\/sfnt|application\/x-font-otf)$/,
  svg: /^image\/svg\+xml$/,
  png: /^image\/png$/,
  jpg: /^image\/jpeg$/,
  jpeg: /^image\/jpeg$/,
  gif: /^image\/gif$/,
  webp: /^image\/webp$/,
  avif: /^image\/avif$/,
  ico: /^image\/(x-icon|vnd\.microsoft\.icon)$/,
};

/**
 * Whether an answer to a build file's address is that file, worth keeping:
 * a 200 of the type its extension names. Not the app shell an older server
 * answers in place of a chunk that is gone (kept under the chunk's address,
 * it would be refused as a script on every later load).
 */
export function isBuildFile(pathname: string, response: Response): boolean {
  if (response.status !== 200) return false;
  const ext = pathname.slice(pathname.lastIndexOf(".") + 1).toLowerCase();
  const type = (response.headers.get("content-type") ?? "").split(";")[0]?.trim().toLowerCase() ?? "";
  return BUILD_FILE_TYPES[ext]?.test(type) ?? false;
}

/** Answers that mean the server (or the proxy before it) is down: use the cache. */
export function isServerDown(status: number): boolean {
  return status === 502 || status === 503 || status === 504;
}

export interface CachedItem {
  key: string;
  /** Last stored or read (ms). */
  at: number;
  bytes: number;
}

/**
 * The least recently used items to drop so that what is left is within
 * `count` items and `bytes` bytes.
 */
export function evictions(items: readonly CachedItem[], limits: { count: number; bytes: number }): string[] {
  const sorted = [...items].sort((a, b) => a.at - b.at);
  let count = sorted.length;
  let bytes = sorted.reduce((n, i) => n + i.bytes, 0);
  const drop: string[] = [];
  for (const item of sorted) {
    if (count <= limits.count && bytes <= limits.bytes) break;
    drop.push(item.key);
    count--;
    bytes -= item.bytes;
  }
  return drop;
}

/** Notification click: the path to open, same origin only. */
export function notificationPath(url: unknown, origin: string): string {
  if (typeof url !== "string" || !url.startsWith("/") || url.startsWith("//")) return "/";
  try {
    const u = new URL(url, origin);
    return u.origin === origin ? u.pathname + u.search : "/";
  } catch {
    return "/";
  }
}
