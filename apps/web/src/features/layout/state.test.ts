import { describe, expect, it } from "vitest";
import type { Library } from "../../api/client";
import { setShowShorts } from "../../lib/prefs";
import {
  CATEGORY,
  collectionPath,
  setShowsAsList,
  showsAsList,
  stepTab,
  stripTabs,
  tabPath,
} from "./categories";
import {
  isWideScope,
  listFilter,
  parseScope,
  scopeForPath,
  scopeMarkRead,
  scopePath,
  scopeView,
  tabFromState,
  tabNavigation,
  tabOf,
} from "./state";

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
    // A collection is in the tab it narrows: Everything, or its category.
    expect(tabOf({ kind: "starred" }, library)).toBe("all");
    expect(tabOf({ kind: "highlights" }, library)).toBe("all");
    expect(tabOf({ kind: "later", view: CATEGORY.videos }, library)).toBe(CATEGORY.videos);
    // A feed not in the library yet keeps the tab as it was.
    expect(tabOf({ kind: "feed", feedId: 99 }, library)).toBeUndefined();
  });

  it("a feed or folder keeps the tab it was chosen on when that tab holds it (ADR 0021)", () => {
    // Everything holds every feed and folder.
    expect(tabOf({ kind: "feed", feedId: 11 }, library, "all")).toBe("all");
    expect(tabOf({ kind: "folder", folderId: 2 }, library, "all")).toBe("all");
    expect(tabOf({ kind: "feed", feedId: 99 }, undefined, "all")).toBe("all");
    // A category tab holds its own; another category's shows its own tab.
    expect(tabOf({ kind: "feed", feedId: 11 }, library, CATEGORY.videos)).toBe(CATEGORY.videos);
    expect(tabOf({ kind: "folder", folderId: 2 }, library, CATEGORY.videos)).toBe(CATEGORY.audio);
    // Hidden feeds stay in the Hidden tab.
    expect(tabOf({ kind: "feed", feedId: 12, hidden: true }, library, "all")).toBe("hidden");
  });

  it("a tab chosen in the strip opens even on the feed it was left on, from Everything", () => {
    // The strip's Videos tab, from Everything, to the feed it was left on: Videos.
    const chosen = tabFromState({ tab: CATEGORY.videos });
    expect(tabOf({ kind: "feed", feedId: 11 }, library, chosen)).toBe(CATEGORY.videos);
    expect(tabOf({ kind: "folder", folderId: 3 }, library, chosen)).toBe(CATEGORY.videos);
    expect(tabFromState({ tab: "all" })).toBe("all");
    expect(tabFromState({ tab: "hidden" })).toBe("hidden");
    expect(tabFromState({ tab: 0 })).toBe(0);
    // Anything else in the history state is no tab.
    for (const junk of [undefined, null, "all", 3, {}, { tab: 9 }, { tab: -1 }, { tab: 1.5 }, { tab: "x" }]) {
      expect(tabFromState(junk)).toBeUndefined();
    }
  });

  it("choosing a tab: another says which; the open one again only when it goes elsewhere", () => {
    const here = { tab: "all" as const, pathname: "/feed/11", url: "/feed/11?entry=5" };
    // Another tab, elsewhere: a new step, naming the tab.
    expect(tabNavigation(CATEGORY.videos, "/view/3", here)).toEqual({
      path: "/view/3",
      options: { state: { tab: CATEGORY.videos } },
    });
    // Another tab, on the feed already open: only the tab changes, in place.
    expect(tabNavigation(CATEGORY.videos, "/feed/11", here)).toEqual({
      path: "/feed/11",
      options: { state: { tab: CATEGORY.videos }, replace: true },
    });
    // The open tab where it already is: nothing.
    expect(tabNavigation("all", "/", { tab: "all", pathname: "/", url: "/" })).toBeUndefined();
    // The open tab elsewhere (its All, or closing the entry): plainly.
    expect(tabNavigation("all", "/", here)).toEqual({ path: "/", options: {} });
    expect(tabNavigation("all", "/feed/11", here)).toEqual({ path: "/feed/11", options: {} });
  });

  it("parses collections, on Everything or within a category, and builds them back", () => {
    const cases: [string, Record<string, string>][] = [
      ["/starred", {}],
      ["/later", {}],
      ["/history", {}],
      ["/highlights", {}],
      ["/view/0/starred", { view: "0" }],
      ["/view/2/later", { view: "2" }],
      ["/view/3/history", { view: "3" }],
      ["/view/4/highlights", { view: "4" }],
    ];
    for (const [path, params] of cases) expect(scopePath(parseScope(path, params))).toBe(path);
    expect(parseScope("/view/2/later", { view: "2" })).toEqual({ kind: "later", view: 2 });
    expect(parseScope("/highlights", {})).toEqual({ kind: "highlights" });
    // No collections inside Hidden, nor in a category that doesn't exist.
    expect(parseScope("/hidden/view/2/starred", { view: "2" })).toEqual({
      kind: "view",
      view: 2,
      hidden: true,
    });
    expect(parseScope("/view/9/starred", { view: "9" })).toEqual({ kind: "all" });
    // Collections have no mark-all.
    expect(scopeMarkRead({ kind: "starred", view: 0 })).toBeUndefined();
  });

  it("the Hidden tab's collections ask for hidden feeds only, in its tab", () => {
    for (const path of ["/hidden/starred", "/hidden/later", "/hidden/history", "/hidden/highlights"]) {
      expect(scopePath(parseScope(path, {}))).toBe(path);
    }
    const starred = parseScope("/hidden/starred", {});
    expect(starred).toEqual({ kind: "starred", hidden: true });
    expect(tabOf(starred, library, "all")).toBe("hidden");
    expect(listFilter(starred, library, "", true)).toEqual({ starred: true, hidden: true });
    expect(listFilter({ kind: "history", hidden: true }, library, "", true)).toEqual({
      history: true,
      hidden: true,
    });
    expect(scopeMarkRead(starred)).toBeUndefined();
  });

  it("only the Social category's lists carry each post's whole text", () => {
    expect(listFilter({ kind: "view", view: CATEGORY.social }, library, "", false)).toMatchObject({
      view: CATEGORY.social,
      inline: true,
    });
    expect(listFilter({ kind: "view", view: CATEGORY.articles }, library, "", false)).not.toHaveProperty(
      "inline",
    );
    expect(listFilter({ kind: "all" }, library, "", false)).not.toHaveProperty("inline");
  });

  it("the Videos grid asks for entries with a video, and Shorts only when shown (lu-21i)", () => {
    const videos = { kind: "view", view: CATEGORY.videos } as const;
    setShowShorts(false);
    expect(listFilter(videos, library, "", false)).toMatchObject({ videos: true, noShorts: true });
    setShowShorts(true);
    expect(listFilter(videos, library, "", false)).toMatchObject({ videos: true });
    expect(listFilter(videos, library, "", false)).not.toHaveProperty("noShorts");
    // As a list it shows everything.
    setShowsAsList(CATEGORY.videos, true);
    expect(listFilter(videos, library, "", false)).not.toHaveProperty("videos");
    setShowsAsList(CATEGORY.videos, false);
    setShowShorts(false);
    expect(listFilter({ kind: "view", view: CATEGORY.audio }, library, "", false)).not.toHaveProperty(
      "videos",
    );
  });

  it("a collection within a category asks for that category only", () => {
    expect(listFilter({ kind: "starred", view: CATEGORY.articles }, library, "", true)).toEqual({
      starred: true,
      view: CATEGORY.articles,
    });
    expect(listFilter({ kind: "later" }, library, "", true)).toEqual({ readLater: true });
    // In its category's layout: Pictures lists only what it can draw.
    expect(listFilter({ kind: "history", view: CATEGORY.pictures }, library, "", true)).toEqual({
      history: true,
      view: CATEGORY.pictures,
      pictures: true,
    });
    expect(listFilter({ kind: "starred", view: 0 }, library, "fox", true)).toEqual({
      starred: true,
      view: 0,
      q: "fox",
    });
  });

  it("tabs keep the collection; collections follow the tab", () => {
    expect(tabPath(CATEGORY.articles, "starred")).toBe("/view/0/starred");
    expect(tabPath("all", "later")).toBe("/later");
    expect(tabPath("all")).toBe("/");
    // Hidden has its own: the hidden feeds' starred entries, and so on.
    expect(tabPath("hidden", "starred")).toBe("/hidden/starred");
    expect(tabPath("hidden")).toBe("/hidden");
    expect(collectionPath("hidden", "highlights")).toBe("/hidden/highlights");
    expect(collectionPath(CATEGORY.videos, "highlights")).toBe("/view/3/highlights");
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

  it("Social, Pictures, Videos and Audio take the whole area, unless shown as a list", () => {
    expect(isWideScope({ kind: "view", view: CATEGORY.social }, library)).toBe(true);
    expect(isWideScope({ kind: "view", view: CATEGORY.pictures }, library)).toBe(true);
    expect(isWideScope({ kind: "folder", folderId: 3 }, library)).toBe(true);
    expect(isWideScope({ kind: "feed", feedId: 12, hidden: true }, library)).toBe(true);
    // Audio's grid too (ADR 0022); Articles never.
    expect(isWideScope({ kind: "feed", feedId: 10 }, library)).toBe(true);
    expect(isWideScope({ kind: "view", view: CATEGORY.articles }, library)).toBe(false);
    expect(isWideScope({ kind: "all" }, library)).toBe(false);
    // Shown as a list: the reader beside it, as in Articles.
    setShowsAsList(CATEGORY.pictures, true);
    expect(isWideScope({ kind: "view", view: CATEGORY.pictures }, library)).toBe(false);
    expect(isWideScope({ kind: "feed", feedId: 12, hidden: true }, library)).toBe(false);
    expect(isWideScope({ kind: "view", view: CATEGORY.videos }, library)).toBe(true);
    setShowsAsList(CATEGORY.pictures, false);
    expect(isWideScope({ kind: "view", view: CATEGORY.pictures }, library)).toBe(true);
    // Articles has no other layout to leave.
    setShowsAsList(CATEGORY.articles, true);
    expect(showsAsList(CATEGORY.articles)).toBe(false);
    // Starred videos show as videos; every starred entry as a list.
    expect(isWideScope({ kind: "starred", view: CATEGORY.videos }, library)).toBe(true);
    expect(isWideScope({ kind: "starred" }, library)).toBe(false);
    expect(isWideScope({ kind: "highlights", view: CATEGORY.videos }, library)).toBe(false);
  });

  it("the strip: Everything first, Hidden last while unlocked", () => {
    expect(stripTabs([2, 0], false)).toEqual(["all", 2, 0]);
    expect(stripTabs([2, 0], true)).toEqual(["all", 2, 0, "hidden"]);
    expect(stepTab(["all", 2, 0], "all", 1)).toBe(2);
    expect(stepTab(["all", 2, 0], "all", -1)).toBe(0);
    expect(stepTab(["all", 2, 0], undefined, 1)).toBe("all");
    expect(tabPath("hidden")).toBe("/hidden");
    expect(tabPath(3)).toBe("/view/3");
  });
});

describe("scopeForPath", () => {
  it("reads a reader path as the router would", () => {
    expect(scopeForPath("/")).toEqual({ kind: "all" });
    expect(scopeForPath("/feed/12")).toEqual({ kind: "feed", feedId: 12 });
    expect(scopeForPath("/folder/3")).toEqual({ kind: "folder", folderId: 3 });
    expect(scopeForPath("/view/2")).toEqual({ kind: "view", view: 2 });
    expect(scopeForPath("/view/2/starred")).toEqual({ kind: "starred", view: 2 });
    expect(scopeForPath("/later")).toEqual({ kind: "later" });
    expect(scopeForPath("/hidden/feed/4")).toEqual({ kind: "feed", feedId: 4, hidden: true });
    expect(scopeForPath("/highlights")).toEqual({ kind: "highlights" });
  });
  it("leaves every other path alone", () => {
    for (const path of [
      "/settings",
      "/settings/library",
      "/feed",
      "/feed/1/x",
      "/signin",
      "/view/2/nothing",
    ]) {
      expect(scopeForPath(path)).toBeUndefined();
    }
  });
});
