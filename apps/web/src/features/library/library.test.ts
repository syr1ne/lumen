import { type InfiniteData, InfiniteQueryObserver, QueryClient } from "@tanstack/solid-query";
import { describe, expect, it } from "vitest";
import {
  type EntryPage,
  type EntrySummary,
  type Folder,
  type Library,
  type Subscription,
  setTransport,
} from "../../api/client";
import { entriesQuery, keys, showingList } from "../../api/queries";
import { placeMenu } from "../../components/Menu";
import { bulk, folderSnapshots, intervalLabel, subscriptionSnapshot } from "./actions";
import { filterRows, managerRows, perWeekLabel } from "./manager";
import { clearSelection, pruneSelection, selection, selectRange, toggleSelected } from "./sidebarState";
import {
  allUnread,
  buildTree,
  categoryLibrary,
  folderChoices,
  folderPath,
  folderSubtree,
  groupBySite,
  hiddenLibrary,
  inherited,
  isHiddenSub,
  isSiteGroup,
  visibleLibrary,
} from "./tree";

const sub = (id: number, over: Partial<Subscription> = {}): Subscription => ({
  id,
  feed_id: id * 10,
  folder_id: null,
  title: `S${id}`,
  url: `https://s${id}.example/feed`,
  view_type: 0,
  sort_order: id,
  created_at: `2026-11-0${id}T00:00:00Z`,
  unread_count: 0,
  error_count: 0,
  paused: false,
  mute_notifications: false,
  hidden: false,
  ...over,
});
const folder = (id: number, parent: number | null, over: Partial<Folder> = {}): Folder => ({
  id,
  parent_id: parent,
  name: `F${id}`,
  sort_order: id,
  created_at: `2026-11-0${id}T00:00:00Z`,
  category: 0,
  hidden: false,
  ...over,
});
const lib = (folders: Folder[], subscriptions: Subscription[]): Library => ({
  folders,
  subscriptions,
});

describe("tree options", () => {
  const library = lib(
    [folder(1, null, { name: "Zeta" }), folder(2, null, { name: "alpha" })],
    [
      sub(1, { title: "b", unread_count: 3 }),
      sub(2, { title: "A", unread_count: 0 }),
      sub(3, { title: "c", unread_count: 7, folder_id: 2 }),
    ],
  );

  it("sorts folders and feeds by name, unread or date", () => {
    expect(buildTree(library).folders.map((n) => n.folder.id)).toEqual([1, 2]);
    expect(buildTree(library, { sort: "name" }).folders.map((n) => n.folder.name)).toEqual(["alpha", "Zeta"]);
    expect(buildTree(library, { sort: "name" }).subscriptions.map((s) => s.title)).toEqual(["A", "b"]);
    expect(buildTree(library, { sort: "name-desc" }).subscriptions.map((s) => s.title)).toEqual(["b", "A"]);
    expect(buildTree(library, { sort: "unread" }).subscriptions.map((s) => s.id)).toEqual([1, 2]);
    expect(buildTree(library, { sort: "unread" }).folders.map((n) => n.folder.id)).toEqual([2, 1]);
    expect(buildTree(library, { sort: "unread-asc" }).subscriptions.map((s) => s.id)).toEqual([2, 1]);
    expect(buildTree(library, { sort: "added" }).subscriptions.map((s) => s.id)).toEqual([2, 1]);
  });

  it("hides read feeds and emptied folders, but keeps what is open", () => {
    const tree = buildTree(library, { hideRead: true });
    expect(tree.subscriptions.map((s) => s.id)).toEqual([1]);
    expect(tree.folders.map((n) => n.folder.id)).toEqual([2]);
    const kept = buildTree(library, { hideRead: true, keepFeedId: 20, keepFolderId: 1 });
    expect(kept.subscriptions.map((s) => s.id)).toEqual([1, 2]);
    expect(kept.folders.map((n) => n.folder.id)).toEqual([1, 2]);
  });
});

describe("inherited settings", () => {
  const folders = [
    folder(1, null, { refresh_interval_secs: 3600, full_text: true }),
    folder(2, 1, { full_text: false }),
    folder(3, 2),
  ];

  it("takes the nearest folder's value", () => {
    const l = lib(folders, []);
    expect(inherited(l, 3, "refresh_interval_secs")).toBe(3600);
    expect(inherited(l, 3, "full_text")).toBe(false);
    expect(inherited(l, 1, "full_text")).toBe(true);
    expect(inherited(l, 3, "entry_order")).toBeUndefined();
    expect(inherited(l, null, "refresh_interval_secs")).toBeUndefined();
  });
});

describe("category groups and hidden feeds", () => {
  // Articles: folder 1 (feed 1) and feed 2; Videos: folder 2 › 3 (feed 3),
  // hidden folder 4 (feed 4), hidden feed 5 at the top.
  const l = lib(
    [
      folder(1, null),
      folder(2, null, { category: 3 }),
      folder(3, 2, { category: 3 }),
      folder(4, null, { category: 3, hidden: true }),
    ],
    [
      sub(1, { folder_id: 1, unread_count: 5 }),
      sub(2, { unread_count: 1 }),
      sub(3, { folder_id: 3, view_type: 3, unread_count: 2 }),
      sub(4, { folder_id: 4, view_type: 3, unread_count: 7 }),
      sub(5, { view_type: 3, unread_count: 4, hidden: true }),
      sub(6, { folder_id: 3, view_type: 3, unread_count: 8, hidden: true }),
    ],
  );

  it("knows what is hidden: marked, or in a hidden folder", () => {
    expect(l.subscriptions.map((s) => isHiddenSub(l, s))).toEqual([false, false, false, true, true, true]);
  });

  it("the All and category tabs list everything but hidden feeds, one tree per category", () => {
    const shown = visibleLibrary(l);
    expect(shown.subscriptions.map((s) => s.id)).toEqual([1, 2, 3]);
    expect(shown.folders.map((f) => f.id)).toEqual([1, 2, 3]);
    expect(allUnread(shown)).toEqual({ total: 8, byView: [6, 0, 0, 2, 0, 0] });
    const articles = buildTree(categoryLibrary(shown, 0));
    expect(articles.folders.map((n) => n.folder.id)).toEqual([1]);
    expect(articles.subscriptions.map((s) => s.id)).toEqual([2]);
    expect(articles.unread).toBe(6);
    const videos = buildTree(categoryLibrary(shown, 3));
    expect(videos.folders.map((n) => n.folder.id)).toEqual([2]);
    expect(videos.folders[0]?.children[0]?.subscriptions.map((s) => s.id)).toEqual([3]);
    expect(buildTree(categoryLibrary(shown, 2)).folders).toEqual([]);
  });

  it("the Hidden tab lists hidden feeds with the folders they are in", () => {
    const hidden = hiddenLibrary(l);
    expect(hidden.subscriptions.map((s) => s.id)).toEqual([4, 5, 6]);
    // Folder 4 is hidden; 2 › 3 hold hidden feed 6.
    expect(hidden.folders.map((f) => f.id)).toEqual([2, 3, 4]);
    const videos = buildTree(categoryLibrary(hidden, 3));
    expect(videos.unread).toBe(19);
    expect(videos.subscriptions.map((s) => s.id)).toEqual([5]);
    expect(buildTree(categoryLibrary(hidden, 0)).subscriptions).toEqual([]);
  });

  it("folder pickers offer one category's folders", () => {
    expect(folderChoices(l, undefined, 3).map((c) => c.id)).toEqual([2, 3, 4]);
    expect(folderChoices(l, undefined, 0).map((c) => c.id)).toEqual([1]);
    expect(folderChoices(visibleLibrary(l), undefined, 3).map((c) => c.id)).toEqual([2, 3]);
  });
});

describe("folders", () => {
  const l = lib([folder(1, null), folder(2, 1), folder(3, 2), folder(4, null)], []);

  it("finds a subtree, its path, and keeps it out of its own parent picker", () => {
    expect([...folderSubtree(l, 2)].sort()).toEqual([2, 3]);
    expect(folderPath(l, 3)).toBe("F1 › F2 › F3");
    expect(folderPath(l, null)).toBe("");
    expect(folderChoices(l, 2).map((c) => c.id)).toEqual([1, 4]);
    expect(folderChoices(l).map((c) => c.id)).toEqual([1, 2, 3, 4]);
  });

  it("snapshots a subtree for undo", () => {
    const snaps = folderSnapshots(lib([folder(1, null, { icon: "🦀", color: "blue" }), folder(2, 1)], []), 1);
    expect(snaps.map((f) => [f.id, f.parent_id, f.icon ?? null, f.color ?? null])).toEqual([
      [1, null, "🦀", "blue"],
      [2, 1, null, null],
    ]);
  });
});

describe("subscription snapshots", () => {
  it("keeps every setting for restore", () => {
    const s = sub(1, {
      folder_id: 4,
      custom_title: "Mine",
      refresh_interval_secs: 900,
      paused: true,
      mute_notifications: true,
      full_text: true,
    });
    expect(subscriptionSnapshot(s)).toEqual({
      url: "https://s1.example/feed",
      folder_id: 4,
      title: "Mine",
      view_type: 0,
      sort_order: 1,
      refresh_interval_secs: 900,
      paused: true,
      full_text: true,
      hidden: false,
      mute_notifications: true,
    });
  });
});

describe("site groups", () => {
  it("groups two or more feeds from one website where the first was", () => {
    const subs = [
      sub(1, { site_url: "https://www.example.com/" }),
      sub(2, { url: "https://other.example/feed" }),
      sub(3, { url: "https://example.com/comments.xml", unread_count: 2 }),
      sub(4, { url: "rsshub://x/y" }),
    ];
    const rows = groupBySite(subs, "top");
    expect(rows.map((r) => (isSiteGroup(r) ? r.host : r.id))).toEqual(["example.com", 2, 4]);
    const group = rows[0];
    expect(group && isSiteGroup(group) && group.unread).toBe(2);
  });
});

describe("feed manager rows", () => {
  const l = lib(
    [folder(1, null, { name: "Tech" })],
    [
      sub(1, { title: "Busy", folder_id: 1 }),
      sub(2, { title: "Broken", error_count: 3 }),
      sub(3, { title: "Hub", url: "rsshub://a/b", paused: true }),
    ],
  );
  const rows = managerRows(l, [
    { subscription_id: 1, feed_id: 10, entries_30d: 60, latest_at: "2026-11-20T00:00:00Z" },
    { subscription_id: 2, feed_id: 20, entries_30d: 3 },
  ]);

  it("filters by text and status", () => {
    expect(rows[0]?.folder).toBe("Tech");
    expect(filterRows(rows, "tech", "all", "name", true).map((r) => r.sub.id)).toEqual([1]);
    expect(filterRows(rows, "", "failing", "name", true).map((r) => r.sub.id)).toEqual([2]);
    expect(filterRows(rows, "", "paused", "name", true).map((r) => r.sub.id)).toEqual([3]);
    expect(filterRows(rows, "", "rsshub", "name", true).map((r) => r.sub.id)).toEqual([3]);
    expect(filterRows(rows, "", "quiet", "name", true).map((r) => r.sub.id)).toEqual([3]);
  });

  it("sorts by any column, both ways", () => {
    expect(filterRows(rows, "", "all", "per_week", false).map((r) => r.sub.id)).toEqual([1, 2, 3]);
    expect(filterRows(rows, "", "all", "status", false).map((r) => r.sub.id)).toEqual([2, 3, 1]);
    expect(filterRows(rows, "", "all", "name", true).map((r) => r.sub.title)).toEqual([
      "Broken",
      "Busy",
      "Hub",
    ]);
    expect(perWeekLabel(14)).toBe("14");
    expect(perWeekLabel(0.7)).toBe("0.7");
  });
});

describe("selection", () => {
  it("toggles and selects ranges in visible order", () => {
    clearSelection();
    toggleSelected("s1");
    selectRange("s3", ["f1", "s1", "s2", "s3", "s4"]);
    expect([...selection()].sort()).toEqual(["s1", "s2", "s3"]);
    toggleSelected("s2");
    expect(selection().has("s2")).toBe(false);
    clearSelection();
    expect(selection().size).toBe(0);
  });

  it("starts a Shift-click range at the row clicked plainly before", () => {
    clearSelection("s2");
    selectRange("s4", ["f1", "s1", "s2", "s3", "s4"]);
    expect([...selection()].sort()).toEqual(["s2", "s3", "s4"]);
    clearSelection();
  });

  it("forgets rows that are no longer listed", () => {
    clearSelection();
    toggleSelected("s1");
    toggleSelected("f2");
    pruneSelection((key) => key !== "f2");
    expect([...selection()]).toEqual(["s1"]);
    clearSelection();
  });
});

describe("menu placement", () => {
  const viewport = { width: 1000, height: 800 };
  const size = { width: 200, height: 300 };

  it("opens at the pointer and flips to stay on screen", () => {
    expect(placeMenu({ x: 100, y: 100 }, size, viewport, false)).toEqual({ x: 100, y: 100 });
    expect(placeMenu({ x: 950, y: 700 }, size, viewport, false)).toEqual({ x: 750, y: 400 });
  });

  it("aligns to a row's inner edge, mirrored with the sidebar", () => {
    const row = new DOMRect(800, 100, 200, 38);
    expect(placeMenu(row, size, viewport, true)).toEqual({ x: 792, y: 138 });
    const left = new DOMRect(0, 100, 300, 38);
    expect(placeMenu(left, size, viewport, false)).toEqual({ x: 8, y: 138 });
  });
});

describe("interval labels", () => {
  it("uses the largest whole unit", () => {
    expect(intervalLabel(900)).toBe("Every 15 min");
    expect(intervalLabel(10_800)).toBe("Every 3 h");
    expect(intervalLabel(86_400)).toBe("Every 1 d");
  });
});

describe("bulk actions", () => {
  it("send at most 1000 ids a request (the server's limit)", async () => {
    const sizes: number[] = [];
    setTransport(async (req) => {
      const body = (await req.json()) as { ids: number[] };
      sizes.push(body.ids.length);
      return new Response(JSON.stringify({ count: body.ids.length }), {
        status: 200,
        headers: { "content-type": "application/json" },
      });
    });
    const ids = Array.from({ length: 2345 }, (_, i) => i + 1);
    expect(await bulk(new QueryClient(), ids, { op: "refresh" })).toBe(2345);
    expect(sizes).toEqual([1000, 1000, 345]);
  });

  it("Mark as read and Unsubscribe change the list on screen in place: all its pages stay (lu-luh follow-up)", async () => {
    const asked: string[] = [];
    setTransport(async (req) => {
      const url = new URL(req.url);
      if (url.pathname.endsWith("/entries")) asked.push(url.search);
      if (url.pathname.endsWith("/bulk")) return Response.json({ count: 1 });
      return Response.json(url.pathname.endsWith("/library") ? lib([], [sub(1), sub(2)]) : { entries: [] });
    });
    const qc = new QueryClient();
    const key = keys.entries({});
    const row = (id: number, feed: number): EntrySummary => ({
      id,
      feed_id: feed,
      feed_title: "F",
      sort_at: "2026-11-27T00:00:00Z",
      media: [],
      read_at: null,
    });
    qc.setQueryData(keys.library, lib([], [sub(1), sub(2)]));
    qc.setQueryData<InfiniteData<EntryPage>>(key, {
      pages: [{ entries: [row(1, 10), row(2, 20)] }, { entries: [row(3, 10), row(4, 20)] }],
      pageParams: [undefined, "b"],
    });
    const forget = showingList({ queryKey: () => key, atTop: () => false, toTop: () => {} });
    const stop = new InfiniteQueryObserver(qc, { ...entriesQuery({}), staleTime: Infinity }).subscribe(
      () => {},
    );
    const rows = () =>
      qc
        .getQueryData<InfiniteData<EntryPage>>(key)
        ?.pages.map((p) => p.entries.map((e) => [e.id, !!e.read_at]));

    await bulk(qc, [1], { op: "mark_read" });
    expect(rows()).toEqual([
      [
        [1, true],
        [2, false],
      ],
      [
        [3, true],
        [4, false],
      ],
    ]);
    await bulk(qc, [2], { op: "unsubscribe" });
    expect(rows()).toEqual([[[1, true]], [[3, true]]]);
    expect(asked).toEqual([]);
    stop();
    forget();
  });
});
