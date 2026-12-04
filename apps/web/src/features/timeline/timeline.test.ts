import { describe, expect, it, vi } from "vitest";
import type { EntrySummary, Library } from "../../api/client";
import { createUndoStack } from "../../lib/undo";
import {
  type Arrival,
  dayGroup,
  entriesToMark,
  fillGuard,
  loadedAround,
  newCount,
  relativeBound,
  sameDay,
  timelineItems,
} from "./grouping";

const WORDS = { today: "Today", yesterday: "Yesterday", locale: "en" };

/** Local time, so the tests hold in any time zone. */
const local = (y: number, m: number, d: number, h = 12) => new Date(y, m - 1, d, h).toISOString();

function entry(id: number, sortAt: string, read = false): EntrySummary {
  return {
    id,
    feed_id: 1,
    feed_title: "Feed",
    sort_at: sortAt,
    media: [],
    read_at: read ? sortAt : null,
  } as unknown as EntrySummary;
}

describe("date groups", () => {
  // Friday 27 November 2026, mid-afternoon.
  const now = new Date(2026, 10, 27, 15);

  it("knows when the day changes (the list's clock rebuilds headers only then)", () => {
    expect(sameDay(now, new Date(2026, 10, 27, 23, 59))).toBe(true);
    expect(sameDay(now, new Date(2026, 10, 28, 0, 0))).toBe(false);
  });

  it("names today, yesterday, this week's days, then dates", () => {
    expect(dayGroup(local(2026, 11, 27, 1), now, WORDS).label).toBe("Today");
    expect(dayGroup(local(2026, 11, 28), now, WORDS).label).toBe("Today"); // the future counts as today
    expect(dayGroup(local(2026, 11, 26, 23), now, WORDS).label).toBe("Yesterday");
    expect(dayGroup(local(2026, 11, 24), now, WORDS).label).toBe("Tuesday");
    expect(dayGroup(local(2026, 11, 21), now, WORDS).label).toBe("Saturday");
    expect(dayGroup(local(2026, 11, 20), now, WORDS).label).toBe("Fri, Nov 20");
    expect(dayGroup(local(2025, 12, 31), now, WORDS).label).toBe("Dec 31, 2025");
  });

  it("follows the language", () => {
    expect(dayGroup(local(2026, 11, 24), now, { ...WORDS, locale: "ja" }).label).toBe("火曜日");
  });

  it("keys a day by its local midnight", () => {
    const a = dayGroup(local(2026, 11, 24, 1), now, WORDS);
    const b = dayGroup(local(2026, 11, 24, 23), now, WORDS);
    expect(a.key).toBe(b.key);
  });

  it("puts a header before each day's first entry", () => {
    const list = [
      entry(1, local(2026, 11, 27, 9)),
      entry(2, local(2026, 11, 27, 8)),
      entry(3, local(2026, 11, 26)),
      entry(4, local(2026, 11, 20)),
    ];
    const items = timelineItems(list, true, (e) => e.sort_at, now, WORDS);
    expect(items.map((i) => (i.kind === "header" ? i.label : i.entry.id))).toEqual([
      "Today",
      1,
      2,
      "Yesterday",
      3,
      "Fri, Nov 20",
      4,
    ]);
    // Keys are unique even when a list returns to a day (History orders by read time).
    const back = timelineItems(
      [list[0], list[2], list[1]] as EntrySummary[],
      true,
      (e) => e.sort_at,
      now,
      WORDS,
    );
    const keys = back.map((i) => i.key);
    expect(new Set(keys).size).toBe(keys.length);
    // Off: entries only.
    expect(timelineItems(list, false, (e) => e.sort_at, now, WORDS).every((i) => i.kind === "entry")).toBe(
      true,
    );
  });
});

describe("mark read while scrolling", () => {
  const rows = [
    { id: 1, unread: true, start: 0, end: 100 },
    { id: 2, unread: false, start: 100, end: 200 },
    { id: 3, unread: true, start: 200, end: 300 },
    { id: 4, unread: true, start: 300, end: 400 },
    { id: 5, unread: true, start: 400, end: 600 },
  ];

  it("marks unread entries scrolled past the top", () => {
    expect(entriesToMark(rows, 0, 300, { onScroll: true, onRender: false })).toEqual([]);
    expect(entriesToMark(rows, 250, 300, { onScroll: true, onRender: false })).toEqual([1]);
    expect(entriesToMark(rows, 300, 300, { onScroll: true, onRender: false })).toEqual([1, 3]);
  });

  it("marks entries fully on screen when shown counts", () => {
    expect(entriesToMark(rows, 0, 300, { onScroll: false, onRender: true })).toEqual([1, 3]);
    expect(entriesToMark(rows, 300, 300, { onScroll: true, onRender: true })).toEqual([1, 3, 4, 5]);
  });
});

describe("mark above / below", () => {
  it("picks the side by sort order", () => {
    expect(relativeBound(true, false)).toBe("newer_than");
    expect(relativeBound(false, false)).toBe("older_than");
    expect(relativeBound(true, true)).toBe("older_than");
    expect(relativeBound(false, true)).toBe("newer_than");
  });

  it("falls back to the unread loaded entries on that side", () => {
    const list = [entry(1, "x"), entry(2, "x", true), entry(3, "x"), entry(4, "x"), entry(5, "x")];
    expect(loadedAround(list, 3, true)).toEqual([1]);
    expect(loadedAround(list, 3, false)).toEqual([4, 5]);
    expect(loadedAround(list, 99, true)).toEqual([]);
  });
});

describe("undo", () => {
  it("runs each undo once, newest first, and keeps a bounded stack", async () => {
    const stack = createUndoStack(2);
    const runs: string[] = [];
    const a = stack.push(() => runs.push("a"));
    stack.push(() => runs.push("b"));
    stack.push(() => runs.push("c")); // pushes "a" out
    expect(stack.size()).toBe(2);
    expect(stack.pop()).toBe(true);
    a(); // dropped from the stack, but its toast button still works once
    a();
    await Promise.resolve();
    await Promise.resolve();
    expect(runs.sort()).toEqual(["a", "c"]);
    expect(stack.pop()).toBe(true);
    expect(stack.pop()).toBe(false);
  });

  it("removes an undo run from its toast from the stack", async () => {
    const stack = createUndoStack();
    const run = vi.fn();
    const once = stack.push(run);
    once();
    expect(stack.size()).toBe(0);
    expect(stack.pop()).toBe(false);
    await Promise.resolve();
    await Promise.resolve();
    expect(run).toHaveBeenCalledTimes(1);
  });
});

describe("new entries pill", () => {
  const library = {
    folders: [
      { id: 10, parent_id: null },
      { id: 11, parent_id: 10 },
    ],
    subscriptions: [
      { feed_id: 1, view_type: 0, folder_id: 11 },
      { feed_id: 2, view_type: 2, folder_id: null },
    ],
  } as unknown as Library;
  const arrivals: Arrival[] = [
    { feedId: 1, count: 3, at: 100 },
    { feedId: 2, count: 2, at: 200 },
  ];

  it("counts only the list's feeds, since it loaded", () => {
    expect(newCount({ kind: "all" }, library, arrivals, { loadedAt: 0 })).toBe(5);
    expect(newCount({ kind: "all" }, library, arrivals, { loadedAt: 150 })).toBe(2);
    expect(newCount({ kind: "feed", feedId: 1 }, library, arrivals, { loadedAt: 0 })).toBe(3);
    expect(newCount({ kind: "view", view: 2 }, library, arrivals, { loadedAt: 0 })).toBe(2);
    expect(newCount({ kind: "folder", folderId: 10 }, library, arrivals, { loadedAt: 0 })).toBe(3);
    expect(newCount({ kind: "starred" }, library, arrivals, { loadedAt: 0 })).toBe(0);
    expect(newCount({ kind: "all" }, library, arrivals, { loadedAt: 500 })).toBe(0);
  });

  it("goes by the list's mark when the server numbers entries (lu-82n)", () => {
    const numbered: Arrival[] = [
      // Stored before the list's first page, though announced after it loaded.
      { feedId: 1, count: 3, at: 100, storedSeq: 5 },
      { feedId: 2, count: 2, at: 200, storedSeq: 6 },
    ];
    expect(newCount({ kind: "all" }, library, numbered, { storedUpTo: 5, loadedAt: 150 })).toBe(2);
    expect(newCount({ kind: "all" }, library, numbered, { storedUpTo: 4, loadedAt: 500 })).toBe(5);
    // Later pages and read patches move when the list was last written, not
    // its mark: the count stays until page 1 loads again.
    expect(newCount({ kind: "all" }, library, numbered, { storedUpTo: 4, loadedAt: 9_999 })).toBe(5);
    expect(newCount({ kind: "all" }, library, numbered, { storedUpTo: 6, loadedAt: 9_999 })).toBe(0);
  });

  it("leaves out feeds the list can't show (a hidden feed's arrivals on All)", () => {
    const withHidden = [...arrivals, { feedId: 9, count: 4, at: 300 }];
    expect(newCount({ kind: "all" }, library, withHidden, { loadedAt: 0 })).toBe(5);
    const hidden = {
      folders: [],
      subscriptions: [{ feed_id: 9, view_type: 0, folder_id: null }],
    } as unknown as Library;
    expect(newCount({ kind: "hidden" }, hidden, withHidden, { loadedAt: 0 })).toBe(4);
  });
});

describe("loading pages by itself (lu-21i)", () => {
  it("stops after pages in a row that show nothing, until reset", () => {
    const fill = fillGuard(3);
    // Page 1 shows nothing (a feed of articles in the Videos grid).
    expect(fill.allow(1, 0)).toBe(true);
    // Asked again before page 2 arrived: still one page that showed nothing.
    expect(fill.allow(1, 0)).toBe(true);
    expect(fill.allow(2, 0)).toBe(true);
    expect(fill.allow(3, 0)).toBe(false);
    expect(fill.allow(3, 0)).toBe(false);
    // "Load more": three more tries.
    fill.reset();
    expect(fill.allow(3, 0)).toBe(true);
    expect(fill.allow(4, 0)).toBe(true);
    expect(fill.allow(5, 0)).toBe(false);
  });

  it("keeps going while pages add something, and starts over from the top", () => {
    const fill = fillGuard(2);
    expect(fill.allow(1, 1)).toBe(true);
    expect(fill.allow(2, 1)).toBe(true);
    // A page with one video in it: the count starts again.
    expect(fill.allow(3, 2)).toBe(true);
    expect(fill.allow(4, 2)).toBe(true);
    expect(fill.allow(5, 2)).toBe(false);
    // Refetched from the top (one page): a new start.
    expect(fill.allow(1, 0)).toBe(true);
  });
});
