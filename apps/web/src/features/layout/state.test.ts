import { describe, expect, it } from "vitest";
import type { Library } from "../../api/client";
import { CATEGORY, stepTab, stripTabs, tabPath } from "./categories";
import { isWideScope, listFilter, parseScope, scopeMarkRead, scopePath, scopeView, tabOf } from "./state";

const sub = (id: number, folder: number | null, view: number, hidden = false) => ({
  id,
  feed_id: id,
  folder_id: folder,
  title: `F${id}`,
  url: `https://f${id}.example/feed`,
  view_type: view,
  sort_order: id,
  created_at: "2026-11-27T00:00:00Z",
  unread_count: 0,
  error_count: 0,
  paused: false,
  hidden,
  mute_notifications: false,
});
const folder = (id: number, parent: number | null, category: number) => ({
  id,
  name: `D${id}`,
  parent_id: parent,
  category,
  hidden: false,
  sort_order: id,
  created_at: "2026-11-27T00:00:00Z",
});

const library = {
  folders: [folder(1, null, CATEGORY.audio), folder(2, 1, CATEGORY.audio), folder(3, null, CATEGORY.videos)],
  subscriptions: [
    sub(10, 1, CATEGORY.audio),
    sub(11, 3, CATEGORY.videos),
    sub(12, null, CATEGORY.pictures, true),
  ],
} as unknown as Library;

describe("scopes and tabs", () => {
  it("a folder shows as its category", () => {
    expect(scopeView({ kind: "folder", folderId: 2 }, library)).toBe(CATEGORY.audio);
    expect(scopeView({ kind: "folder", folderId: 99 }, library)).toBe(CATEGORY.articles);
  });

  it("choosing a feed or folder moves the tab to its category", () => {
    expect(tabOf({ kind: "feed", feedId: 11 }, library)).toBe(CATEGORY.videos);
    expect(tabOf({ kind: "folder", folderId: 2 }, library)).toBe(CATEGORY.audio);
    expect(tabOf({ kind: "view", view: 4 }, library)).toBe(4);
    expect(tabOf({ kind: "all" }, library)).toBe("all");
    // Hidden feeds belong to the Hidden tab, in their own category's layout.
    expect(tabOf({ kind: "feed", feedId: 12, hidden: true }, library)).toBe("hidden");
    expect(scopeView({ kind: "feed", feedId: 12, hidden: true }, library)).toBe(CATEGORY.pictures);
    // Lists outside the tabs keep the tab as it was.
    expect(tabOf({ kind: "starred" }, library)).toBeUndefined();
  });

  it("parses hidden paths and builds them back", () => {
    const cases: [string, Record<string, string>][] = [
      ["/hidden", {}],
      ["/hidden/feed/12", { feedId: "12" }],
      ["/hidden/folder/3", { folderId: "3" }],
      ["/hidden/view/2", { view: "2" }],
      ["/feed/11", { feedId: "11" }],
      ["/view/3", { view: "3" }],
      ["/", {}],
    ];
    for (const [path, params] of cases) expect(scopePath(parseScope(path, params))).toBe(path);
    expect(scopeMarkRead(parseScope("/hidden/view/2", { view: "2" }))).toEqual({
      scope: "view",
      id: 2,
      hidden_feeds: true,
    });
    expect(scopeMarkRead({ kind: "hidden" })).toEqual({ scope: "all", hidden_feeds: true });
  });

  it("the Pictures layout asks only for entries with a picture", () => {
    expect(listFilter({ kind: "view", view: CATEGORY.pictures }, library, "", true)).toEqual({
      view: CATEGORY.pictures,
      unread: true,
      pictures: true,
    });
    expect(listFilter({ kind: "feed", feedId: 12, hidden: true }, library, "cat", true)).toEqual({
      feedId: 12,
      unread: false,
      hidden: true,
      q: "cat",
      pictures: true,
    });
    // Other layouts, and lists that mix categories, show everything.
    expect(listFilter({ kind: "feed", feedId: 11 }, library, "", false).pictures).toBeUndefined();
    expect(listFilter({ kind: "all" }, library, "", false).pictures).toBeUndefined();
    expect(listFilter({ kind: "starred" }, library, "", false).pictures).toBeUndefined();
  });

  it("Social, Pictures and Videos lists take the whole area", () => {
    expect(isWideScope({ kind: "view", view: CATEGORY.social }, library)).toBe(true);
    expect(isWideScope({ kind: "view", view: CATEGORY.pictures }, library)).toBe(true);
    expect(isWideScope({ kind: "folder", folderId: 3 }, library)).toBe(true);
    expect(isWideScope({ kind: "feed", feedId: 12, hidden: true }, library)).toBe(true);
    expect(isWideScope({ kind: "feed", feedId: 10 }, library)).toBe(false);
    expect(isWideScope({ kind: "all" }, library)).toBe(false);
  });

  it("the strip: All first, Hidden last while unlocked", () => {
    expect(stripTabs([2, 0], false)).toEqual(["all", 2, 0]);
    expect(stripTabs([2, 0], true)).toEqual(["all", 2, 0, "hidden"]);
    expect(stepTab(["all", 2, 0], "all", 1)).toBe(2);
    expect(stepTab(["all", 2, 0], "all", -1)).toBe(0);
    expect(stepTab(["all", 2, 0], undefined, 1)).toBe("all");
    expect(tabPath("hidden")).toBe("/hidden");
    expect(tabPath(3)).toBe("/view/3");
  });
});
