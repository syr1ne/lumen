import { describe, expect, it } from "vitest";
import type { Folder, Library, Subscription } from "../../api/client";
import { placeMenu } from "../../components/Menu";
import { folderSnapshots, intervalLabel, subscriptionSnapshot } from "./actions";
import { filterRows, managerRows, perWeekLabel } from "./manager";
import { clearSelection, selection, selectRange, toggleSelected } from "./sidebarState";
import {
  allUnread,
  buildTree,
  folderChoices,
  folderPath,
  folderSubtree,
  groupBySite,
  hiddenFromAll,
  inherited,
  isSiteGroup,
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
  ...over,
});
const folder = (id: number, parent: number | null, over: Partial<Folder> = {}): Folder => ({
  id,
  parent_id: parent,
  name: `F${id}`,
  sort_order: id,
  created_at: `2026-11-0${id}T00:00:00Z`,
  ...over,
});
const lib = (folders: Folder[], subscriptions: Subscription[]): Library => ({
  folders,
  subscriptions,
  lists: [],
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
    folder(1, null, { hide_from_all: true, refresh_interval_secs: 3600, default_view: 2 }),
    folder(2, 1, { hide_from_all: false }),
    folder(3, 2),
  ];

  it("takes the nearest folder's value", () => {
    const l = lib(folders, []);
    expect(inherited(l, 3, "refresh_interval_secs")).toBe(3600);
    expect(inherited(l, 3, "hide_from_all")).toBe(false);
    expect(inherited(l, 1, "hide_from_all")).toBe(true);
    expect(inherited(l, 3, "full_text")).toBeUndefined();
    expect(inherited(l, null, "default_view")).toBeUndefined();
  });

  it("leaves feeds hidden from All out of the All counts", () => {
    const l = lib(folders, [
      sub(1, { folder_id: 1, unread_count: 5, view_type: 1 }),
      sub(2, { folder_id: 3, unread_count: 2 }),
      sub(3, { unread_count: 1, hide_from_all: true }),
      sub(4, { folder_id: 1, unread_count: 4, hide_from_all: false }),
    ]);
    expect(l.subscriptions.map((s) => hiddenFromAll(l, s))).toEqual([true, false, true, false]);
    expect(allUnread(l)).toEqual({ total: 6, byView: [6, 0, 0, 0, 0, 0] });
    expect(buildTree(l).unread).toBe(6);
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
      hide_from_all: null,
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
      hide_from_all: null,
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
