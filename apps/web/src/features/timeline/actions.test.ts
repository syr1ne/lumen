import { type InfiniteData, QueryClient } from "@tanstack/solid-query";
import { describe, expect, it } from "vitest";
import { type EntryPage, type EntrySummary, setTransport } from "../../api/client";
import { keys } from "../../api/queries";
import { markAll } from "./actions";

const entry = (id: number): EntrySummary => ({
  id,
  feed_id: 10,
  feed_title: "F",
  sort_at: "2026-12-01T00:00:00Z",
  media: [],
  read_at: null,
});

describe("Mark all read (lu-82n follow-up)", () => {
  it("marks the later pages' entries stored after page 1 loaded too: they were on screen", async () => {
    const requests: { path: string; body: unknown }[] = [];
    setTransport(async (req) => {
      const path = new URL(req.url).pathname;
      const body = req.method === "POST" ? await req.json() : undefined;
      requests.push({ path, body });
      // The server marks up to page 1's mark: 1 and 2, not 3 (stored later).
      if (path.endsWith("/mark-read")) return Response.json({ count: 2, ids: [1, 2] });
      if (path.endsWith("/entries/state")) return Response.json({ ids: [3], hidden_locked: false });
      return Response.json({ folders: [], subscriptions: [] });
    });
    const qc = new QueryClient();
    const pages: EntryPage[] = [{ entries: [entry(1)], stored_up_to: 7 }, { entries: [entry(3), entry(2)] }];
    qc.setQueryData<InfiniteData<EntryPage>>(keys.entries({ feedId: 10 }), {
      pages,
      pageParams: [undefined, "b"],
    });
    await markAll({
      qc,
      scope: { kind: "feed", feedId: 10 },
      searching: false,
      oldestFirst: false,
      loaded: pages.flatMap((p) => p.entries),
      mark: { storedUpTo: 7, loadedAt: 0 },
    });
    expect(requests.filter((r) => r.path.includes("/entries/")).map((r) => [r.path, r.body])).toEqual([
      ["/api/v1/entries/mark-read", { scope: "feed", id: 10, stored_up_to: 7 }],
      ["/api/v1/entries/state", { ids: [3], read: true }],
    ]);
    const shown = qc.getQueryData<InfiniteData<EntryPage>>(keys.entries({ feedId: 10 }));
    expect(shown?.pages.flatMap((p) => p.entries).every((e) => e.read_at)).toBe(true);
  });

  it("sends nothing more when the server marked every entry shown", async () => {
    const paths: string[] = [];
    setTransport(async (req) => {
      paths.push(new URL(req.url).pathname);
      return Response.json(
        req.url.includes("mark-read") ? { count: 1, ids: [1] } : { folders: [], subscriptions: [] },
      );
    });
    await markAll({
      qc: new QueryClient(),
      scope: { kind: "all" },
      searching: false,
      oldestFirst: false,
      loaded: [entry(1)],
      mark: { storedUpTo: 7, loadedAt: 0 },
    });
    expect(paths.filter((p) => p.includes("/entries/"))).toEqual(["/api/v1/entries/mark-read"]);
  });
});
