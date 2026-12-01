import { describe, expect, it } from "vitest";
import {
  evictions,
  isCacheableApi,
  isServerDown,
  isThumbnail,
  mayKeep,
  notificationPath,
  routeFor,
  THUMB_LIMITS,
} from "./rules";

describe("what the service worker caches", () => {
  it("keeps the reading answers only", () => {
    for (const p of [
      "/api/v1/auth/session",
      "/api/v1/library",
      "/api/v1/entries",
      "/api/v1/entries/42",
      "/api/v1/playback",
      "/api/v1/account/preferences",
    ])
      expect(isCacheableApi(p), p).toBe(true);
    for (const p of [
      "/api/v1/events",
      "/api/v1/entries/42/fulltext",
      "/api/v1/proxy/image",
      "/api/v1/account/export",
      "/api/v1/push",
      "/api/v1/admin/users",
    ])
      expect(isCacheableApi(p), p).toBe(false);
  });

  it("routes requests", () => {
    expect(routeFor("GET", "/api/v1/library", "cors")).toBe("api-cache");
    expect(routeFor("POST", "/api/v1/entries/state", "cors")).toBe("pass");
    expect(routeFor("GET", "/api/v1/events", "cors")).toBe("pass");
    expect(routeFor("GET", "/feed/3", "navigate")).toBe("navigate");
    expect(routeFor("GET", "/assets/index-abc.js", "cors")).toBe("asset");
    expect(routeFor("GET", "/sw.js", "same-origin")).toBe("pass");
    // The server's YouTube page is no app shell: opened directly, it must
    // not become what every offline navigation answers.
    expect(routeFor("GET", "/embed/youtube/dQw4w9WgXcQ", "navigate")).toBe("pass");
  });

  it("keeps thumbnails, not full-size images or downloads", () => {
    const proxy = "/api/v1/proxy/image";
    const url = `url=${encodeURIComponent("https://cdn.example/a.jpg")}`;
    expect(routeFor("GET", proxy, "no-cors", `?${url}&w=480`)).toBe("thumb");
    expect(isThumbnail(proxy, `?${url}&w=480`)).toBe(true);
    expect(routeFor("GET", proxy, "no-cors", `?${url}`)).toBe("pass");
    expect(routeFor("GET", proxy, "no-cors", `?${url}&w=480&download=true`)).toBe("pass");
    expect(routeFor("GET", proxy, "no-cors", `?${url}&w=`)).toBe("pass");
    expect(routeFor("GET", proxy, "no-cors", `?${url}&w=0`)).toBe("pass");
    expect(routeFor("GET", proxy, "no-cors", "?w=480")).toBe("pass");
    expect(routeFor("HEAD", proxy, "no-cors", `?${url}&w=480`)).toBe("pass");
    expect(routeFor("GET", "/api/v1/proxy/imagex", "no-cors", `?${url}&w=480`)).toBe("pass");
  });

  it("caps the thumbnail cache by count, oldest first", () => {
    const items = Array.from({ length: THUMB_LIMITS.count + 2 }, (_, i) => ({
      key: `t${i}`,
      at: i,
      bytes: 20_000,
    }));
    expect(evictions(items, THUMB_LIMITS)).toEqual(["t0", "t1"]);
  });

  it("never keeps answers that may hold hidden feeds", () => {
    const url = (path: string) => new URL(path, "https://lumen.example");
    expect(mayKeep(url("/api/v1/library"), new Headers())).toBe(true);
    expect(mayKeep(url("/api/v1/library"), new Headers({ "x-lumen-hidden": "unlocked" }))).toBe(false);
    // A thumbnail's "not ready yet" answer is never kept.
    expect(mayKeep(url("/api/v1/proxy/image?url=x&w=160"), new Headers({ "x-lumen-pending": "1" }))).toBe(
      false,
    );
    expect(mayKeep(url("/api/v1/library?include_hidden=true"), new Headers())).toBe(false);
    expect(mayKeep(url("/api/v1/entries?hidden_feeds=true&view=2"), new Headers())).toBe(false);
  });

  it("treats a gateway error as the server being down", () => {
    expect([502, 503, 504].every(isServerDown)).toBe(true);
    expect([200, 401, 404, 500].some(isServerDown)).toBe(false);
  });
});

describe("cache eviction", () => {
  const item = (key: string, at: number, bytes = 10) => ({ key, at, bytes });

  it("drops the least recently used first, by count", () => {
    const items = [item("c", 3), item("a", 1), item("d", 4), item("b", 2)];
    expect(evictions(items, { count: 2, bytes: 1_000 })).toEqual(["a", "b"]);
    expect(evictions(items, { count: 10, bytes: 1_000 })).toEqual([]);
  });

  it("drops until under the size cap", () => {
    const items = [item("old", 1, 600), item("mid", 2, 300), item("new", 3, 300)];
    expect(evictions(items, { count: 10, bytes: 700 })).toEqual(["old"]);
    expect(evictions(items, { count: 10, bytes: 250 })).toEqual(["old", "mid", "new"]);
  });
});

describe("notification clicks", () => {
  const origin = "https://reader.example";
  it("open paths on this origin only", () => {
    expect(notificationPath("/feed/2?entry=5", origin)).toBe("/feed/2?entry=5");
    expect(notificationPath("//evil.example/x", origin)).toBe("/");
    // A backslash is a slash in http(s) URLs: `/\\host` leaves the site.
    expect(notificationPath("/\\evil.example/x", origin)).toBe("/");
    expect(notificationPath("https://evil.example/", origin)).toBe("/");
    expect(notificationPath(undefined, origin)).toBe("/");
  });
});
