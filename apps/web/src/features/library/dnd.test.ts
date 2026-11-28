import { describe, expect, it } from "vitest";
import type { Folder, Library, Subscription } from "../../api/client";
import {
  applyMoves,
  dragItems,
  dragText,
  dropAt,
  invertMoves,
  type Move,
  movedToCategory,
  planDrop,
  spread,
  zoneAt,
} from "./dnd";
import { buildTree } from "./tree";

const sub = (id: number, over: Partial<Subscription> = {}): Subscription => ({
  id,
  feed_id: id * 10,
  folder_id: null,
  title: `S${id}`,
  url: `https://s${id}.example/feed`,
  view_type: 0,
  sort_order: id,
  created_at: "2026-11-01T00:00:00Z",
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
  created_at: "2026-11-01T00:00:00Z",
  category: 0,
  hidden: false,
  ...over,
});

// F1 ⊃ F2 ⊃ F3, F4 at the top, F5 in Pictures; S1-S3 at the top, S4 in F1.
const library: Library = {
  folders: [folder(1, null), folder(2, 1), folder(3, 2), folder(4, null), folder(5, null, { category: 2 })],
  subscriptions: [sub(1), sub(2), sub(3), sub(4, { folder_id: 1 }), sub(6, { view_type: 2 })],
};

const moves = (drop: Parameters<typeof planDrop>[2], items: Parameters<typeof planDrop>[1]): Move[] => {
  const plan = planDrop(library, items, drop);
  if (!plan.ok) throw new Error(plan.reason);
  return plan.moves;
};

describe("zoneAt", () => {
  it("splits a folder row in quarters and a feed row in halves (legacy zone_for)", () => {
    expect(zoneAt(5, 40, true, true)).toBe("before");
    expect(zoneAt(20, 40, true, true)).toBe("into");
    expect(zoneAt(35, 40, true, true)).toBe("after");
    expect(zoneAt(19, 40, false, true)).toBe("before");
    expect(zoneAt(21, 40, false, true)).toBe("after");
  });

  it("is always inside when not reordering", () => {
    expect(zoneAt(1, 40, true, false)).toBe("into");
    expect(zoneAt(39, 40, false, false)).toBe("into");
  });
});

describe("dropAt", () => {
  it("reorders rows of the dragged kind under the manual sort", () => {
    expect(dropAt(library, ["s1"], "s2", 30, 40, true)).toEqual({ kind: "after", row: "s2" });
    expect(dropAt(library, ["f4"], "f1", 2, 40, true)).toEqual({ kind: "before", row: "f1" });
    expect(dropAt(library, ["s1"], "f1", 2, 40, true)).toEqual({ kind: "into", folder: 1, category: 0 });
  });

  it("means the feed's folder when it can't reorder", () => {
    expect(dropAt(library, ["s1"], "s4", 2, 40, false)).toEqual({ kind: "into", folder: 1, category: 0 });
    expect(dropAt(library, ["f4"], "s2", 2, 40, true)).toEqual({ kind: "into", folder: null, category: 0 });
  });
});

describe("spread", () => {
  it("puts one row halfway between its neighbours (legacy neighbour_sort)", () => {
    expect(spread([1, 2, undefined, 3])).toEqual([1, 2, 2.5, 3]);
    expect(spread([undefined, 1, 2])).toEqual([0, 1, 2]);
    expect(spread([1, 2, undefined])).toEqual([1, 2, 3]);
    expect(spread([undefined])).toEqual([1]);
  });

  it("spaces several rows evenly, in order", () => {
    const out = spread([2, undefined, undefined, 3]);
    expect(out[1]).toBeCloseTo(2 + 1 / 3);
    expect(out[2]).toBeCloseTo(2 + 2 / 3);
    expect(spread([undefined, undefined, 5])).toEqual([3, 4, 5]);
  });

  it("gives rows that share a value new ones, keeping what is already in order", () => {
    const out = spread([0, 0, undefined, 0]);
    expect(out).toEqual([0, 1, 2, 3]);
    const kept = spread([1, 5, 5, undefined, 9]);
    expect([kept[0], kept[1], kept[4]]).toEqual([1, 5, 9]);
    expect(kept.every((v, i) => i === 0 || v > (kept[i - 1] ?? 0))).toBe(true);
  });

  it("numbers everything afresh when the values are too close to split", () => {
    const a = 1;
    const b = a + Number.EPSILON;
    expect(spread([a, undefined, b])).toEqual([1, 2, 3]);
  });
});

describe("dragItems", () => {
  const order = ["f1", "s4", "s1", "s2", "s3"] as const;
  it("carries the selection in sidebar order when the row is part of it", () => {
    expect(dragItems("s1", new Set(["s3", "s1", "f1"]), order)).toEqual(["f1", "s1", "s3"]);
  });
  it("carries the row alone otherwise", () => {
    expect(dragItems("s2", new Set(["s3", "s1"]), order)).toEqual(["s2"]);
    expect(dragItems("s1", new Set(["s1"]), order)).toEqual(["s1"]);
  });
  it("puts selected rows that aren't shown last", () => {
    expect(dragItems("s1", new Set(["f9", "s1"]), order)).toEqual(["s1", "f9"]);
  });
});

describe("planDrop", () => {
  it("moves a feed or a folder into a folder", () => {
    expect(moves({ kind: "into", folder: 4 }, ["s1"])).toEqual([{ key: "s1", parent: 4 }]);
    expect(moves({ kind: "into", folder: 4 }, ["f1"])).toEqual([{ key: "f1", parent: 4 }]);
    expect(moves({ kind: "into", folder: null }, ["f2", "s4"])).toEqual([
      { key: "f2", parent: null },
      { key: "s4", parent: null },
    ]);
  });

  it("changes nothing for rows already there", () => {
    expect(moves({ kind: "into", folder: 1 }, ["s4"])).toEqual([]);
    expect(moves({ kind: "into", folder: null }, ["s1", "s6"])).toEqual([]);
  });

  it("refuses a folder into itself or a folder inside it", () => {
    expect(planDrop(library, ["f1"], { kind: "into", folder: 1 })).toEqual({ ok: false, reason: "self" });
    expect(planDrop(library, ["f1"], { kind: "into", folder: 3 })).toEqual({ ok: false, reason: "cycle" });
    // Next to a row inside it is inside it too.
    expect(planDrop(library, ["f1"], { kind: "before", row: "s4" })).toEqual({ ok: false, reason: "cycle" });
    expect(planDrop(library, ["s2"], { kind: "after", row: "s2" })).toEqual({ ok: false, reason: "self" });
  });

  it("moves into another category's folder, row or top level, taking its category (ADR 0021)", () => {
    expect(moves({ kind: "into", folder: 5 }, ["s1"])).toEqual([{ key: "s1", parent: 5, category: 2 }]);
    // Next to an article: placed among the articles, as an article.
    expect(moves({ kind: "before", row: "s1" }, ["s6"])).toEqual([
      { key: "s6", parent: null, sortOrder: 0, category: 0 },
    ]);
    // On a category's header: its top level; already at the top level, only the category changes.
    expect(moves({ kind: "into", folder: null, category: 0 }, ["s6"])).toEqual([
      { key: "s6", parent: null, category: 0 },
    ]);
    // A folder goes with everything inside (the server moves the subtree).
    expect(moves({ kind: "into", folder: 5 }, ["f1", "s4"])).toEqual([{ key: "f1", parent: 5, category: 2 }]);
    // The top level without a category (the drop zone at the end): each row's own.
    expect(planDrop(library, ["s6", "s4"], { kind: "into", folder: null })).toEqual({
      ok: true,
      moves: [{ key: "s4", parent: null }],
    });
  });

  it("in the Hidden tab, moves only hidden rows and keeps them hidden (ADR 0021)", () => {
    // H7 hidden ⊃ H8 (hidden by it) ⊃ S9; S10 hidden itself; F11 a shown folder holding S10.
    const hiddenLib: Library = {
      folders: [folder(7, null, { hidden: true }), folder(8, 7), folder(11, null)],
      subscriptions: [sub(9, { folder_id: 8 }), sub(10, { folder_id: 11, hidden: true })],
    };
    const keep = { keepHidden: true };
    const plan = (items: string[], drop: Parameters<typeof planDrop>[2]) =>
      planDrop(hiddenLib, items as never, drop, keep);
    // Out of the hidden folder to the top level: hidden itself, in the same move.
    expect(plan(["s9"], { kind: "into", folder: null, category: 0 })).toEqual({
      ok: true,
      moves: [{ key: "s9", parent: null, hidden: true }],
    });
    // A subfolder hidden by its parent, into the shown folder: marked too.
    expect(plan(["f8"], { kind: "into", folder: 11 })).toEqual({
      ok: true,
      moves: [{ key: "f8", parent: 11, hidden: true }],
    });
    // Within the hidden folder, or already hidden itself: no mark needed.
    expect(plan(["s9"], { kind: "into", folder: 7 })).toEqual({
      ok: true,
      moves: [{ key: "s9", parent: 7 }],
    });
    expect(plan(["s10"], { kind: "into", folder: null, category: 0 })).toEqual({
      ok: true,
      moves: [{ key: "s10", parent: null }],
    });
    // A shown folder (there only for the hidden feed inside) doesn't move.
    expect(plan(["f11"], { kind: "into", folder: 7 })).toEqual({ ok: false, reason: "shown" });
    expect(plan(["s9", "f11"], { kind: "into", folder: null, category: 0 })).toEqual({
      ok: false,
      reason: "shown",
    });
    // Elsewhere nothing is marked.
    expect(planDrop(hiddenLib, ["s9"], { kind: "into", folder: null, category: 0 })).toEqual({
      ok: true,
      moves: [{ key: "s9", parent: null }],
    });
    // Shown at once, and Undo takes the mark off again (after moving back).
    const after = applyMoves(hiddenLib, [{ key: "s9", parent: null, hidden: true }]);
    expect(after.subscriptions.find((x) => x.id === 9)).toMatchObject({ folder_id: null, hidden: true });
    expect(invertMoves(hiddenLib, [{ key: "s9", parent: null, hidden: true }])).toEqual([
      { key: "s9", parent: 8, hidden: false },
    ]);
  });

  it("shows a folder's new category on its subfolders and feeds at once", () => {
    const after = applyMoves(library, [{ key: "f1", parent: 5, category: 2 }]);
    const cat = (id: number) => after.folders.find((f) => f.id === id)?.category;
    expect([cat(1), cat(2), cat(3), cat(4)]).toEqual([2, 2, 2, 0]);
    expect(after.folders.find((f) => f.id === 1)?.parent_id).toBe(5);
    expect(after.subscriptions.find((s) => s.id === 4)?.view_type).toBe(2);
    expect(after.subscriptions.find((s) => s.id === 1)?.view_type).toBe(0);
    const feed = applyMoves(library, [{ key: "s1", parent: 5, category: 2 }]).subscriptions[0];
    expect([feed?.folder_id, feed?.view_type]).toEqual([5, 2]);
  });

  it("undoes a drop: each row back to its folder, place and category", () => {
    expect(invertMoves(library, [{ key: "f1", parent: 5, category: 2 }])).toEqual([
      { key: "f1", parent: null, category: 0 },
    ]);
    expect(invertMoves(library, [{ key: "s6", parent: null, sortOrder: 0, category: 0 }])).toEqual([
      { key: "s6", parent: null, sortOrder: 6, category: 2 },
    ]);
    // Last move first; a sort-only move gets its sort value back.
    expect(
      invertMoves(library, [
        { key: "s3", sortOrder: 1.5 },
        { key: "s2", parent: 1 },
      ]),
    ).toEqual([
      { key: "s2", parent: null },
      { key: "s3", sortOrder: 3 },
    ]);
    expect(movedToCategory([{ key: "s3", sortOrder: 1 }])).toBeUndefined();
    expect(
      movedToCategory([
        { key: "s3", sortOrder: 1 },
        { key: "f1", parent: 5, category: 2 },
      ]),
    ).toBe(2);
  });

  it("puts a feed halfway between its new neighbours", () => {
    expect(moves({ kind: "before", row: "s2" }, ["s3"])).toEqual([{ key: "s3", sortOrder: 1.5 }]);
    expect(moves({ kind: "after", row: "s3" }, ["s1"])).toEqual([{ key: "s1", sortOrder: 4 }]);
    expect(moves({ kind: "before", row: "s1" }, ["s3"])).toEqual([{ key: "s3", sortOrder: 0 }]);
  });

  it("moves a feed next to a feed in another folder", () => {
    expect(moves({ kind: "before", row: "s4" }, ["s2"])).toEqual([{ key: "s2", parent: 1, sortOrder: 3 }]);
  });

  it("reorders folders among their siblings", () => {
    expect(moves({ kind: "before", row: "f1" }, ["f4"])).toEqual([{ key: "f4", sortOrder: 0 }]);
    expect(moves({ kind: "after", row: "f4" }, ["f2"])).toEqual([{ key: "f2", parent: null, sortOrder: 5 }]);
  });

  it("keeps several dragged rows in their order", () => {
    const m = moves({ kind: "after", row: "s1" }, ["s3", "s4"]);
    expect(m.map((x) => x.key)).toEqual(["s3", "s4"]);
    expect(m[1]).toMatchObject({ parent: null });
    const [a, b] = m.map((x) => x.sortOrder ?? Number.NaN);
    expect(1 < (a ?? 0) && (a ?? 0) < (b ?? 0) && (b ?? 0) < 2).toBe(true);
  });

  it("moves rows of the other kind into the target's folder", () => {
    expect(moves({ kind: "before", row: "s2" }, ["f2", "s3"])).toEqual([
      { key: "f2", parent: null },
      { key: "s3", sortOrder: 1.5 },
    ]);
  });

  it("leaves out rows inside a dragged folder (they move with it)", () => {
    expect(moves({ kind: "into", folder: 4 }, ["f1", "f2", "s4"])).toEqual([{ key: "f1", parent: 4 }]);
  });

  it("renumbers siblings that share a sort value", () => {
    const tied: Library = {
      folders: [],
      subscriptions: [sub(1, { sort_order: 0 }), sub(2, { sort_order: 0 }), sub(3, { sort_order: 0 })],
    };
    const plan = planDrop(tied, ["s3"], { kind: "before", row: "s2" });
    expect(plan).toEqual({
      ok: true,
      moves: [
        { key: "s3", sortOrder: 1 },
        { key: "s2", sortOrder: 2 },
      ],
    });
    // And the tree then shows that order.
    const after = applyMoves(tied, plan.ok ? plan.moves : []);
    expect(buildTree(after).subscriptions.map((s) => s.id)).toEqual([1, 3, 2]);
  });
});

describe("applyMoves", () => {
  it("changes only the fields a move names", () => {
    const out = applyMoves(library, [
      { key: "s1", parent: 4 },
      { key: "f2", sortOrder: 0.5 },
    ]);
    expect(out.subscriptions.find((s) => s.id === 1)).toMatchObject({ folder_id: 4, sort_order: 1 });
    expect(out.folders.find((f) => f.id === 2)).toMatchObject({ parent_id: 1, sort_order: 0.5 });
    expect(out.subscriptions.find((s) => s.id === 2)).toBe(library.subscriptions[1]);
  });
});

describe("dragText", () => {
  it("names the dragged rows, one a line", () => {
    expect(dragText(library, ["f1", "s2"])).toBe("F1\nS2");
  });
});
