import { type InfiniteData, InfiniteQueryObserver, QueryClient, QueryObserver } from "@tanstack/solid-query";
import { describe, expect, it, vi } from "vitest";
import { hiddenUnlocked, noteHiddenLocked, noteHiddenUnlocked } from "../features/hidden/lock";
import { t } from "../i18n";
import { errorText } from "../lib/errors";
import { noteResponse, takeMissed } from "../lib/offline/network";
import { ApiError, type EntryPage, type EntrySummary, type Library, setTransport } from "./client";
import { connectLiveEvents, detailIds, targetsFor } from "./events";
import {
  dropFeedsFromLists,
  entriesQuery,
  fetchEntries,
  fetchLibrary,
  keys,
  listMark,
  markBound,
  markReadIds,
  patchEntriesInCache,
  refreshFromTop,
  refreshLists,
  refreshReading,
  rememberFeedTitle,
  setEntryState,
  showingList,
  type TimelineFilter,
  withProvisionalTitles,
} from "./queries";
import { shellTransport } from "./transport";

function entry(id: number, feed: number, read = false): EntrySummary {
  return {
    id,
    feed_id: feed,
    feed_title: "F",
    sort_at: "2026-11-27T00:00:00Z",
    media: [],
    read_at: read ? "2026-11-27T00:00:00Z" : null,
  };
}

function library(unread: number, view = 0): Library {
  return {
    folders: [],
    subscriptions: [
      {
        id: 1,
        feed_id: 10,
        title: "F",
        url: "https://f.example/feed",
        view_type: view,
        sort_order: 1,
        created_at: "2026-11-27T00:00:00Z",
        unread_count: unread,
        error_count: 0,
        hidden: false,
        paused: false,
        mute_notifications: false,
      },
    ],
  };
}

describe("patchEntriesInCache", () => {
  it("updates every cached list and the unread counts once per entry", () => {
    const qc = new QueryClient();
    const page: EntryPage = { entries: [entry(1, 10), entry(2, 10)] };
    qc.setQueryData<InfiniteData<EntryPage>>(keys.entries({}), { pages: [page], pageParams: [undefined] });
    qc.setQueryData<InfiniteData<EntryPage>>(keys.entries({ feedId: 10 }), {
      pages: [page],
      pageParams: [undefined],
    });
    qc.setQueryData(keys.library, library(2));

    patchEntriesInCache(qc, [1], { read: true, starred: true });

    for (const f of [{}, { feedId: 10 }]) {
      const e = qc.getQueryData<InfiniteData<EntryPage>>(keys.entries(f))?.pages[0]?.entries[0];
      expect(e?.read_at).toBeTruthy();
      expect(e?.starred_at).toBeTruthy();
    }
    // Two cached copies of entry 1, but the count drops by one.
    expect(qc.getQueryData<Library>(keys.library)?.subscriptions[0]?.unread_count).toBe(1);

    patchEntriesInCache(qc, [1], { read: false });
    expect(qc.getQueryData<Library>(keys.library)?.subscriptions[0]?.unread_count).toBe(2);
  });

  it("a Pictures feed's count follows only entries with a picture", () => {
    const qc = new QueryClient();
    const pictured = { ...entry(2, 10), media: [{ kind: "image", url: "https://x/a.jpg" }] } as never;
    qc.setQueryData<InfiniteData<EntryPage>>(keys.entries({}), {
      pages: [{ entries: [entry(1, 10), pictured] }],
      pageParams: [undefined],
    });
    qc.setQueryData(keys.library, library(1, 2));

    patchEntriesInCache(qc, [1], { read: true });
    expect(qc.getQueryData<Library>(keys.library)?.subscriptions[0]?.unread_count).toBe(1);
    patchEntriesInCache(qc, [2], { read: true });
    expect(qc.getQueryData<Library>(keys.library)?.subscriptions[0]?.unread_count).toBe(0);
  });

  it("leaves pages and lists without the entry untouched", () => {
    const qc = new QueryClient();
    const other = { pages: [{ entries: [entry(5, 10)] }], pageParams: [undefined] };
    const page2 = { entries: [entry(3, 10)] };
    qc.setQueryData<InfiniteData<EntryPage>>(keys.entries({}), {
      pages: [{ entries: [entry(1, 10)] }, page2],
      pageParams: [undefined, "c"],
    });
    qc.setQueryData<InfiniteData<EntryPage>>(keys.entries({ feedId: 11 }), other);

    patchEntriesInCache(qc, [1], { read: true });

    const list = qc.getQueryData<InfiniteData<EntryPage>>(keys.entries({}));
    expect(list?.pages[0]?.entries[0]?.read_at).toBeTruthy();
    expect(list?.pages[1]).toBe(page2);
    expect(qc.getQueryData(keys.entries({ feedId: 11 }))).toBe(other);
  });

  it("puts the server's state back when the request fails", async () => {
    const qc = new QueryClient();
    const invalidate = vi.spyOn(qc, "invalidateQueries");
    setTransport(
      async () => new Response(JSON.stringify({ error: "internal", message: "x" }), { status: 500 }),
    );
    await expect(setEntryState(qc, [1], { read: true })).rejects.toBeInstanceOf(ApiError);
    expect(invalidate).toHaveBeenCalled();
  });
});

describe("refreshFromTop", () => {
  it("refetches only the first page", async () => {
    const qc = new QueryClient();
    const key = keys.entries({});
    const fetched: unknown[] = [];
    qc.setQueryDefaults(key, {
      queryFn: async ({ pageParam }: { pageParam?: unknown }) => {
        fetched.push(pageParam);
        return { entries: [entry(9, 10)] };
      },
    } as never);
    qc.setQueryData<InfiniteData<EntryPage>>(key, {
      pages: [{ entries: [entry(1, 10)] }, { entries: [entry(2, 10)] }, { entries: [entry(3, 10)] }],
      pageParams: [undefined, "b", "c"],
    });
    // An infinite query is needed for the refetch to page: observe it.
    const { InfiniteQueryObserver } = await import("@tanstack/solid-query");
    const stop = new InfiniteQueryObserver(qc, {
      queryKey: key,
      initialPageParam: undefined,
      getNextPageParam: () => undefined,
      staleTime: Number.POSITIVE_INFINITY,
    } as never).subscribe(() => {});
    await refreshFromTop(qc, key);
    stop();
    expect(fetched).toEqual([undefined]);
    expect(qc.getQueryData<InfiniteData<EntryPage>>(key)?.pages).toHaveLength(1);
  });
});

describe("refetching a list scrolled through many pages (lu-luh)", () => {
  /** A list holding three pages, and the cursor each /entries request asked for. */
  function threePages() {
    const asked: (string | null)[] = [];
    setTransport(async (req) => {
      const url = new URL(req.url);
      if (url.pathname.endsWith("/entries")) asked.push(url.searchParams.get("cursor"));
      return Response.json({ entries: [entry(9, 10)], next_cursor: "e" });
    });
    const qc = new QueryClient();
    qc.setQueryData<InfiniteData<EntryPage>>(keys.entries({}), {
      pages: [
        { entries: [entry(1, 10)], next_cursor: "b" },
        { entries: [entry(2, 10)], next_cursor: "c" },
        { entries: [entry(3, 10)], next_cursor: "d" },
      ],
      pageParams: [undefined, "b", "c"],
    });
    const pages = () => qc.getQueryData<InfiniteData<EntryPage>>(keys.entries({}))?.pages.length;
    const settled = () => vi.waitFor(() => expect(qc.isFetching()).toBe(0));
    return { qc, asked, pages, settled };
  }

  /** The list on screen, scrolled down to row 300 (or shown from the top). */
  function onScreen(qc: QueryClient, atTop = false) {
    const toTop = vi.fn();
    const forget = showingList({ queryKey: () => keys.entries({}), atTop: () => atTop, toTop });
    const stop = new InfiniteQueryObserver(qc, { ...entriesQuery({}), staleTime: Infinity }).subscribe(
      () => {},
    );
    return {
      toTop,
      stop: () => {
        stop();
        forget();
      },
    };
  }

  it("Refresh takes the list on screen to the top and asks for its first page only", async () => {
    const { qc, asked, pages } = threePages();
    const list = onScreen(qc);
    await refreshReading(qc, { fromTop: true });
    list.stop();
    expect(list.toTop).toHaveBeenCalled();
    expect(asked).toEqual([null]);
    expect(pages()).toBe(1);
  });
  it("a change made elsewhere leaves the list on screen with all its pages and its place (lu-luh follow-up)", async () => {
    const { qc, asked, pages } = threePages();
    const list = onScreen(qc);
    // A rule run, Undo, unsubscribing, a failed send: refreshReading.
    await refreshReading(qc);
    // A feed's or folder's settings saved.
    await refreshLists(qc);
    list.stop();
    expect(list.toTop).not.toHaveBeenCalled();
    expect(asked).toEqual([]);
    expect(pages()).toBe(3);
    // Out of date: back to the window at the top, or Refresh, loads it again.
    expect(qc.getQueryState(keys.entries({}))?.isInvalidated).toBe(true);
  });
  it("the sidebar's Mark as read turns the rows on screen read in place, on every page", async () => {
    const { qc, asked, pages } = threePages();
    setTransport(async (req) => {
      const url = new URL(req.url);
      if (url.pathname.endsWith("/mark-read")) return Response.json({ count: 2, ids: [2, 3] });
      if (url.pathname.endsWith("/entries")) asked.push(url.searchParams.get("cursor"));
      return Response.json({ entries: [entry(9, 10)], next_cursor: "e" });
    });
    const list = onScreen(qc);
    await markReadIds(qc, { scope: "feed", id: 10 }, {});
    list.stop();
    expect(asked).toEqual([]);
    expect(pages()).toBe(3);
    const read = qc
      .getQueryData<InfiniteData<EntryPage>>(keys.entries({}))
      ?.pages.map((p) => !!p.entries[0]?.read_at);
    expect(read).toEqual([false, true, true]);
  });
  it("shown from the top, the list on screen is refetched (its first page)", async () => {
    const { qc, asked, pages } = threePages();
    const list = onScreen(qc, true);
    await refreshReading(qc);
    list.stop();
    expect(list.toTop).not.toHaveBeenCalled();
    expect(asked).toEqual([null]);
    expect(pages()).toBe(1);
  });
  it("a list not on screen is refetched from its first page only when it opens again", async () => {
    const { qc, asked, pages, settled } = threePages();
    await refreshReading(qc);
    expect(asked).toEqual([]);
    const stop = new InfiniteQueryObserver(qc, { ...entriesQuery({}), staleTime: Infinity }).subscribe(
      () => {},
    );
    await settled();
    stop();
    expect(asked).toEqual([null]);
    expect(pages()).toBe(1);
  });
  it("unsubscribed or hidden feeds leave the lists in place; hidden ones join the Hidden tab's", () => {
    const qc = new QueryClient();
    const two = (a: number, b: number) => ({
      pages: [{ entries: [entry(1, a)] }, { entries: [entry(2, b), entry(3, a)] }],
      pageParams: [undefined, "b"],
    });
    qc.setQueryData(keys.entries({}), two(10, 11));
    qc.setQueryData(keys.entries({ hidden: true }), two(12, 12));
    dropFeedsFromLists(qc, new Set([11]), (f) => !f.hidden);
    dropFeedsFromLists(qc, new Set([12]), (f) => !f.hidden);
    const ids = (f: TimelineFilter) =>
      qc.getQueryData<InfiniteData<EntryPage>>(keys.entries(f))?.pages.map((p) => p.entries.map((e) => e.id));
    expect(ids({})).toEqual([[1], [3]]);
    expect(ids({ hidden: true })).toEqual([[1], [2, 3]]);
  });
  it("opening a stale list again asks for its first page only", async () => {
    const { qc, asked, pages, settled } = threePages();
    const stop = new InfiniteQueryObserver(qc, entriesQuery({})).subscribe(() => {});
    await settled();
    stop();
    expect(asked).toEqual([null]);
    expect(pages()).toBe(1);
  });
  it("fetching a stale list ahead (prefetch) asks for its first page only", async () => {
    const { qc, asked, pages } = threePages();
    await qc.prefetchInfiniteQuery(entriesQuery({}));
    expect(asked).toEqual([null]);
    expect(pages()).toBe(1);
  });
  it("scrolling on still loads the next page after the last one", async () => {
    const { qc, asked, pages } = threePages();
    const observer = new InfiniteQueryObserver(qc, { ...entriesQuery({}), staleTime: Infinity });
    const stop = observer.subscribe(() => {});
    await observer.fetchNextPage();
    stop();
    expect(asked).toEqual(["d"]);
    expect(pages()).toBe(4);
  });
});

describe("a list's mark (lu-82n)", () => {
  /** A server whose first pages carry the mark `seq()`; the mark-read bodies it got. */
  function server(seq: () => number) {
    const marked: unknown[] = [];
    setTransport(async (req) => {
      const url = new URL(req.url);
      if (url.pathname.endsWith("/mark-read")) {
        marked.push(await req.json());
        return Response.json({ count: 0, ids: [] });
      }
      const first = !url.searchParams.has("cursor");
      return Response.json({
        entries: [entry(first ? 1 : 2, 10)],
        next_cursor: first ? "b" : null,
        ...(first && { stored_up_to: seq() }),
      });
    });
    return marked;
  }

  it("is page 1's: read patches and later pages keep it, a refetch from the top replaces it", async () => {
    let seq = 7;
    const marked = server(() => seq);
    const qc = new QueryClient();
    const key = keys.entries({});
    const observer = new InfiniteQueryObserver(qc, { ...entriesQuery({}), staleTime: Infinity });
    const stop = observer.subscribe(() => {});
    await vi.waitFor(() => expect(observer.getCurrentResult().isSuccess).toBe(true));
    const mark = () => listMark(qc.getQueryData<InfiniteData<EntryPage>>(key), 0);
    expect(mark()).toEqual({ storedUpTo: 7, loadedAt: 0 });

    // Refreshes store entries meanwhile; the list scrolls on and reads.
    seq = 9;
    await observer.fetchNextPage();
    patchEntriesInCache(qc, [1, 2], { read: true });
    expect(qc.getQueryData<InfiniteData<EntryPage>>(key)?.pages).toHaveLength(2);
    expect(mark().storedUpTo).toBe(7);
    await markReadIds(qc, { scope: "all" }, markBound(mark()), false);
    expect(marked).toEqual([{ scope: "all", stored_up_to: 7 }]);

    await refreshFromTop(qc, key);
    expect(mark().storedUpTo).toBe(9);
    stop();
  });

  it("falls back to when the list loaded, for servers without marks", () => {
    const data = { pages: [{ entries: [] }], pageParams: [undefined] };
    expect(listMark(data, 1_000)).toEqual({ loadedAt: 1_000 });
    expect(markBound(listMark(data, 1_000))).toEqual({ until: new Date(1_000).toISOString() });
  });

  it("patching keeps when lists were fetched, and leaves lists without the entry alone", () => {
    const qc = new QueryClient();
    const holding = keys.entries({ feedId: 10 });
    const other = keys.entries({ starred: true });
    const page = (id: number) => ({ pages: [{ entries: [entry(id, 10)] }], pageParams: [undefined] });
    qc.setQueryData(holding, page(1), { updatedAt: 1_000 });
    qc.setQueryData(other, page(2), { updatedAt: 2_000 });
    void qc.invalidateQueries({ queryKey: other, refetchType: "none" });
    patchEntriesInCache(qc, [1], { read: true });
    expect(qc.getQueryData<InfiniteData<EntryPage>>(holding)?.pages[0]?.entries[0]?.read_at).toBeTruthy();
    expect(qc.getQueryState(holding)?.dataUpdatedAt).toBe(1_000);
    expect(qc.getQueryState(other)?.dataUpdatedAt).toBe(2_000);
    expect(qc.getQueryState(other)?.isInvalidated).toBe(true);
  });

  it("patching a list that new entries made out of date leaves it out of date (lu-82n follow-up)", async () => {
    const qc = new QueryClient();
    const key = keys.entries({ feedId: 10 });
    qc.setQueryData(key, { pages: [{ entries: [entry(1, 10)] }], pageParams: [undefined] });
    // entries_added for a list not on screen.
    await qc.invalidateQueries({ queryKey: key, refetchType: "none" });
    patchEntriesInCache(qc, [1], { read: true });
    expect(qc.getQueryData<InfiniteData<EntryPage>>(key)?.pages[0]?.entries[0]?.read_at).toBeTruthy();
    expect(qc.getQueryState(key)?.isInvalidated).toBe(true);
    // Reopened within staleTime: it is fetched again, with the new entries.
    expect(qc.getQueryCache().find({ queryKey: key })?.isStaleByTime(Infinity)).toBe(true);
    dropFeedsFromLists(qc, new Set([10]));
    expect(qc.getQueryState(key)?.isInvalidated).toBe(true);
  });
});

describe("fetchEntries", () => {
  it("sends only the filters that are set", async () => {
    let url = "";
    setTransport(async (req) => {
      url = req.url;
      return Response.json({ entries: [], next_cursor: null });
    });
    await fetchEntries({ folderId: 3, unread: true }, "123_4");
    const q = new URL(url).searchParams;
    expect(q.get("folder_id")).toBe("3");
    expect(q.get("unread")).toBe("true");
    expect(q.get("cursor")).toBe("123_4");
    expect(q.has("feed_id")).toBe(false);
    expect(q.has("with_pictures")).toBe(false);
    expect(q.has("with_videos")).toBe(false);
    await fetchEntries({ view: 2, pictures: true }, undefined);
    expect(new URL(url).searchParams.get("with_pictures")).toBe("true");
    await fetchEntries({ view: 3, videos: true, noShorts: true }, undefined);
    expect(new URL(url).searchParams.get("with_videos")).toBe("true");
    expect(new URL(url).searchParams.get("no_shorts")).toBe("true");
  });
});

describe("local changes and lists not on screen", () => {
  it("marks lists not on screen stale; the one on screen keeps its rows", async () => {
    setTransport(async () => new Response(JSON.stringify({ ids: [5] }), { status: 200 }));
    const qc = new QueryClient();
    const page = { pages: [{ entries: [entry(5, 10)] }], pageParams: [undefined] };
    const onScreen = keys.entries({ feedId: 10 });
    const elsewhere = keys.entries({ starred: true });
    qc.setQueryData(onScreen, page);
    qc.setQueryData(elsewhere, page);
    const observer = new QueryObserver(qc, {
      queryKey: onScreen,
      queryFn: async () => page,
      staleTime: Infinity,
    });
    const stop = observer.subscribe(() => {});
    await setEntryState(qc, [5], { starred: true });
    expect(qc.getQueryState(elsewhere)?.isInvalidated).toBe(true);
    expect(qc.getQueryState(onScreen)?.isInvalidated).toBe(false);
    stop();
  });
});

describe("live events", () => {
  it("refetches counts but only marks lists stale", () => {
    expect(targetsFor({ type: "entries_added", feed_id: 1, count: 2, stored_seq: 3 })).toEqual([
      "lists",
      "library",
    ]);
    expect(targetsFor({ type: "library_changed" })).toEqual(["library"]);
    expect(targetsFor({ type: "resync" })).toContain("details");
    expect(targetsFor({ type: "highlights_changed", entry_id: 3 })).toEqual(["highlights"]);
  });
  it("doesn't refetch the article this page just changed when the server echoes it", async () => {
    setTransport(async () => new Response(JSON.stringify({ ids: [41] }), { status: 200 }));
    const qc = new QueryClient();
    await setEntryState(qc, [41], { read: true });
    const now = Date.now();
    // Another device's change (42) refetches; the echo of this page's (41) doesn't.
    expect(detailIds({ type: "entries_changed", ids: [41, 42] }, now)).toEqual([42]);
    expect(targetsFor({ type: "entries_changed", ids: [41] })).toEqual(["lists", "library"]);
    // Long after, a change to 41 comes from somewhere else.
    expect(detailIds({ type: "entries_changed", ids: [41] }, now + 60_000)).toEqual([41]);
  });
  it("refetches the library at most once a second, and once after the last event", () => {
    vi.useFakeTimers();
    const sources: { listeners: Map<string, (e: MessageEvent) => void> }[] = [];
    class FakeSource {
      listeners = new Map<string, (e: MessageEvent) => void>();
      readyState = 1;
      onopen?: () => void;
      onerror?: () => void;
      constructor() {
        sources.push(this);
      }
      addEventListener(name: string, fn: (e: MessageEvent) => void) {
        this.listeners.set(name, fn);
      }
      close() {}
    }
    vi.stubGlobal("EventSource", FakeSource);
    const qc = new QueryClient();
    const invalidate = vi.spyOn(qc, "invalidateQueries").mockResolvedValue();
    const stop = connectLiveEvents(qc);
    const send = () =>
      sources[0]?.listeners.get("feed_refreshed")?.({ data: '{"type":"feed_refreshed"}' } as MessageEvent);
    const libraryCalls = () =>
      invalidate.mock.calls.filter(([f]) => JSON.stringify(f?.queryKey) === JSON.stringify(keys.library))
        .length;
    // A refresh of many feeds: an event every 100 ms for 2.5 s.
    for (let i = 0; i < 25; i++) {
      send();
      vi.advanceTimersByTime(100);
    }
    expect(libraryCalls()).toBeLessThanOrEqual(3);
    vi.advanceTimersByTime(2_000);
    const total = libraryCalls();
    expect(total).toBeGreaterThanOrEqual(3);
    expect(total).toBeLessThanOrEqual(4);
    stop();
    vi.unstubAllGlobals();
    vi.useRealTimers();
  });
  it("doesn't refetch for the echo of this page's own change", async () => {
    setTransport(async () => new Response(JSON.stringify({ ids: [77] }), { status: 200 }));
    const qc = new QueryClient();
    await setEntryState(qc, [77], { read: true });
    vi.useFakeTimers();
    const sources: { listeners: Map<string, (e: MessageEvent) => void> }[] = [];
    vi.stubGlobal(
      "EventSource",
      class {
        listeners = new Map<string, (e: MessageEvent) => void>();
        readyState = 1;
        constructor() {
          sources.push(this);
        }
        addEventListener(name: string, fn: (e: MessageEvent) => void) {
          this.listeners.set(name, fn);
        }
        close() {}
      },
    );
    const invalidate = vi.spyOn(qc, "invalidateQueries").mockResolvedValue();
    const stop = connectLiveEvents(qc);
    sources[0]?.listeners.get("entries_changed")?.({
      data: '{"type":"entries_changed","ids":[77]}',
    } as MessageEvent);
    vi.advanceTimersByTime(2_000);
    expect(invalidate).not.toHaveBeenCalled();
    stop();
    vi.unstubAllGlobals();
    vi.useRealTimers();
  });
  it("loads everything again when the stream first opens after the page had only the device's copies", () => {
    vi.useFakeTimers();
    const sources: { onopen?: () => void }[] = [];
    vi.stubGlobal(
      "EventSource",
      class {
        readyState = 1;
        onopen?: () => void;
        constructor() {
          sources.push(this);
        }
        addEventListener() {}
        close() {}
      },
    );
    const qc = new QueryClient();
    const invalidate = vi.spyOn(qc, "invalidateQueries").mockResolvedValue();
    const refetched = () =>
      invalidate.mock.calls.some(([f]) => JSON.stringify(f?.queryKey) === '["library"]');
    try {
      // Online from the start: the first connection reloads nothing.
      takeMissed();
      let stop = connectLiveEvents(qc);
      sources[0]?.onopen?.();
      vi.advanceTimersByTime(2_000);
      expect(refetched()).toBe(false);
      stop();
      // Opened offline: the sidebar and lists came from the device.
      noteResponse(new Response("{}", { headers: { "x-lumen-offline": "1" } }));
      stop = connectLiveEvents(qc);
      sources[1]?.onopen?.();
      vi.advanceTimersByTime(2_000);
      expect(refetched()).toBe(true);
      stop();
    } finally {
      vi.unstubAllGlobals();
      vi.useRealTimers();
    }
  });
  it("refetches everything for events this client doesn't know", () => {
    expect(targetsFor({ type: "something_new" } as unknown as Parameters<typeof targetsFor>[0])).toEqual([
      "lists",
      "details",
      "library",
      "highlights",
    ]);
  });
});

describe("shellTransport", () => {
  it("forwards path, method, headers and body to the desktop shell", async () => {
    const invoke = vi.fn(async () => ({
      status: 200,
      headers: { "content-type": "application/json" },
      body: '{"ok":1}',
    }));
    const send = shellTransport(invoke);
    const res = await send(
      new Request("http://localhost/api/v1/entries/state?x=1", {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: '{"ids":[1]}',
      }),
    );
    expect(await res.json()).toEqual({ ok: 1 });
    expect(invoke).toHaveBeenCalledWith("api_request", {
      request: {
        method: "POST",
        path: "/api/v1/entries/state?x=1",
        headers: { "content-type": "application/json" },
        body: '{"ids":[1]}',
      },
    });
  });

  it("handles empty 204 answers", async () => {
    const send = shellTransport(async () => ({ status: 204, headers: {}, body: "" }));
    const res = await send(new Request("http://localhost/api/v1/auth/logout", { method: "POST" }));
    expect(res.status).toBe(204);
  });
});

describe("errorText", () => {
  it("translates known codes and wraps validation details", () => {
    expect(errorText(new ApiError(401, "bad_credentials", "wrong"))).toMatch(/password/i);
    expect(errorText(new ApiError(422, "invalid", "name too long"))).toContain("name too long");
    expect(errorText(new Error("boom"))).toMatch(/went wrong/);
  });
  it("explains RSSHub failures with RSSHub's own words", () => {
    const notFound = errorText(new ApiError(422, "rsshub_not_found", "Instagram user @nobody not found"));
    expect(notFound).toContain("Instagram user @nobody not found");
    expect(notFound).toMatch(/check the username or link/i);
    expect(errorText(new ApiError(422, "rsshub_needs_setup", "HTTP 403 Forbidden"))).toMatch(/isn't set up/);
    expect(errorText(new ApiError(422, "rsshub_failed", "Failed to fetch thread data"))).toMatch(
      /try again later/,
    );
  });
  it("shows why an address couldn't be fetched under the generic line (lu-tdu)", () => {
    const text = errorText(new ApiError(422, "fetch_failed", "couldn't fetch it: HTTP 403 Forbidden"));
    expect(text).toBe(`${t("error.fetch_failed")}\nHTTP 403 Forbidden`);
    const long = errorText(
      new ApiError(422, "fetch_failed", `couldn't fetch it: HTTP 503: ${"x".repeat(500)}`),
    );
    expect(long.split("\n")[1]).toHaveLength(200);
    expect(long.endsWith("…")).toBe(true);
    expect(errorText(new ApiError(422, "fetch_failed", ""))).toBe(t("error.fetch_failed"));
    expect(errorText(new ApiError(422, "rsshub_blocked", "HTTP 403 Forbidden"))).toMatch(
      /rsshub\.app refuses feed readers \(HTTP 403 Forbidden\).*your own RSSHub instance/,
    );
  });
});

describe("provisional feed titles (lu-chd)", () => {
  it("shows the preview's title until the feed is named", () => {
    const lib = library(0);
    const sub = lib.subscriptions[0];
    if (!sub) throw new Error("no subscription");
    sub.title = sub.url;
    rememberFeedTitle(10, " Gazette ");
    expect(withProvisionalTitles(lib).subscriptions[0]?.title).toBe("Gazette");
    // The first fetch named it: the server's title wins, for good.
    sub.title = "The Gazette";
    expect(withProvisionalTitles(lib).subscriptions[0]?.title).toBe("The Gazette");
    sub.title = sub.url;
    expect(withProvisionalTitles(lib).subscriptions[0]?.title).toBe(sub.url);
  });
  it("ignores blank titles", () => {
    const lib = library(0);
    const sub = lib.subscriptions[0];
    if (!sub) throw new Error("no subscription");
    sub.title = sub.url;
    rememberFeedTitle(10, "  ");
    expect(withProvisionalTitles(lib).subscriptions[0]?.title).toBe(sub.url);
  });
});

describe("the library and the hidden-feeds lock (lu-7tx)", () => {
  /** The library as the server answers it: the hidden feed only when asked for. */
  function answer(req: Request): Response {
    const lib = library(0);
    const hidden = new URL(req.url).searchParams.get("include_hidden") === "true";
    const [sub] = lib.subscriptions;
    if (hidden && sub) lib.subscriptions.push({ ...sub, id: 2, feed_id: 20, title: "Secret", hidden: true });
    return Response.json(lib);
  }

  it("a page that learns it's unlocked while the first library loads ends up with the hidden feeds", async () => {
    noteHiddenLocked();
    expect(hiddenUnlocked()).toBe(false);
    const asked: string[] = [];
    let release: () => void = () => {};
    const held = new Promise<void>((resolve) => {
      release = resolve;
    });
    setTransport(async (req) => {
      asked.push(new URL(req.url).search);
      if (asked.length === 1) await held;
      return answer(req);
    });
    const qc = new QueryClient();
    const observer = new QueryObserver(qc, { queryKey: keys.library, queryFn: fetchLibrary });
    const settled = new Promise<Library | undefined>((resolve) => {
      const stop = observer.subscribe((r) => {
        if (r.isSuccess && r.fetchStatus === "idle") {
          stop();
          resolve(r.data);
        }
      });
    });
    await vi.waitFor(() => expect(asked).toHaveLength(1));
    // What startHidden's adopt() does when the server says "unlocked": the
    // invalidation joins the fetch under way (the query has no data yet).
    noteHiddenUnlocked();
    void qc.invalidateQueries({ queryKey: keys.library });
    release();
    const lib = await settled;
    expect(lib?.subscriptions.map((s) => s.title)).toEqual(["F", "Secret"]);
    expect(asked).toEqual(["", "?include_hidden=true"]);
    noteHiddenLocked();
  });

  it("asks once when the lock doesn't change meanwhile", async () => {
    noteHiddenLocked();
    const asked: string[] = [];
    setTransport(async (req) => {
      asked.push(new URL(req.url).search);
      return answer(req);
    });
    expect((await fetchLibrary()).subscriptions).toHaveLength(1);
    noteHiddenUnlocked();
    expect((await fetchLibrary()).subscriptions).toHaveLength(2);
    expect(asked).toEqual(["", "?include_hidden=true"]);
    noteHiddenLocked();
  });
});
