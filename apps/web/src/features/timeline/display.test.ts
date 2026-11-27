import { describe, expect, it } from "vitest";
import type { Library } from "../../api/client";
import { setPicturesMasonry, setSortOrder } from "../../lib/prefs";
import { effectiveOrder } from "../layout/state";
import { refetchMessage } from "../library/actions";
import { effectiveMasonry, overridingFolder } from "./display";

const folder = (id: number, parent: number | null, extra: object = {}) => ({
  id,
  name: `D${id}`,
  parent_id: parent,
  sort_order: id,
  created_at: "2026-11-27T00:00:00Z",
  ...extra,
});
const sub = (id: number, folderId: number | null) => ({
  id,
  feed_id: id,
  folder_id: folderId,
  title: "F",
  url: "https://f.example/",
  view_type: 2,
  sort_order: 1,
  created_at: "2026-11-27T00:00:00Z",
  unread_count: 0,
  error_count: 0,
  paused: false,
});
const library = {
  folders: [
    folder(1, null, { entry_order: "oldest", pictures_layout: "grid" }),
    folder(2, 1, { pictures_layout: "masonry" }),
    folder(3, null),
  ],
  subscriptions: [sub(10, 2), sub(11, 3), sub(12, null)],
  lists: [],
} as unknown as Library;

describe("folder display settings", () => {
  it("come from the nearest folder that sets them", () => {
    expect(overridingFolder(library, { kind: "folder", folderId: 2 }, "entry_order")?.id).toBe(1);
    expect(overridingFolder(library, { kind: "folder", folderId: 2 }, "pictures_layout")?.id).toBe(2);
    expect(overridingFolder(library, { kind: "feed", feedId: 10 }, "entry_order")?.id).toBe(1);
    expect(overridingFolder(library, { kind: "feed", feedId: 11 }, "entry_order")).toBeUndefined();
    expect(overridingFolder(library, { kind: "all" }, "entry_order")).toBeUndefined();
  });
  it("win over the account's preference", () => {
    setSortOrder("newest");
    setPicturesMasonry(true);
    expect(effectiveOrder({ kind: "feed", feedId: 10 }, library)).toBe("oldest");
    expect(effectiveOrder({ kind: "feed", feedId: 12 }, library)).toBe("newest");
    expect(effectiveMasonry({ kind: "folder", folderId: 1 }, library)).toBe(false);
    expect(effectiveMasonry({ kind: "folder", folderId: 2 }, library)).toBe(true);
    setPicturesMasonry(false);
    expect(effectiveMasonry({ kind: "folder", folderId: 3 }, library)).toBe(false);
    expect(effectiveMasonry({ kind: "folder", folderId: 2 }, library)).toBe(true);
  });
});

describe("refetchMessage", () => {
  it("says how a re-fetch went", () => {
    expect(refetchMessage({ new_entries: 0, error: null })).toBe("The feed is up to date");
    expect(refetchMessage({ new_entries: 1, error: null })).toBe("1 new entry");
    expect(refetchMessage({ new_entries: 3, error: null })).toBe("3 new entries");
    expect(refetchMessage({ new_entries: null, error: "HTTP 404 Not Found" })).toBe(
      "Couldn't fetch the feed: HTTP 404 Not Found",
    );
  });
});
