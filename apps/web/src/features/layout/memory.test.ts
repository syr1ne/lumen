import { beforeEach, describe, expect, it } from "vitest";
import type { Folder, Library, Subscription } from "../../api/client";
import { CATEGORY } from "./categories";
import { rememberedSpot, rememberSpot, savedTab, saveTab, tabTarget } from "./memory";

const sub = (id: number, view: number, over: Partial<Subscription> = {}) =>
  ({
    id,
    feed_id: id * 10,
    folder_id: null,
    view_type: view,
    hidden: false,
    title: `S${id}`,
    ...over,
  }) as Subscription;
const folder = (id: number, category: number, over: Partial<Folder> = {}) =>
  ({ id, parent_id: null, category, hidden: false, name: `F${id}`, ...over }) as Folder;

// S1 an article (feed 10), S2 a video (feed 20), S3 a hidden article (feed 30);
// F4 an articles folder, F5 a hidden one.
const library = {
  folders: [folder(4, CATEGORY.articles), folder(5, CATEGORY.articles, { hidden: true })],
  subscriptions: [
    sub(1, CATEGORY.articles),
    sub(2, CATEGORY.videos),
    sub(3, CATEGORY.articles, { hidden: true }),
  ],
} as unknown as Library;

const go = (tab: Parameters<typeof tabTarget>[0], over: Partial<Parameters<typeof tabTarget>[1]> = {}) =>
  tabTarget(tab, { current: "all", library, unlocked: true, ...over });

describe("tab memory", () => {
  beforeEach(() => {
    sessionStorage.clear();
    for (const tab of ["hidden", 0, 1, 2, 3, 4, 5] as const) rememberSpot(tab, undefined);
  });

  it("goes back to the feed or folder a category tab was left on", () => {
    rememberSpot(CATEGORY.articles, { kind: "feed", id: 10 });
    expect(go(CATEGORY.articles)).toBe("/feed/10");
    rememberSpot(CATEGORY.articles, { kind: "folder", id: 4 });
    expect(go(CATEGORY.articles, { current: CATEGORY.videos })).toBe("/folder/4");
    // Nothing remembered: All.
    expect(go(CATEGORY.videos)).toBe("/view/3");
  });

  it("falls back to All when that feed or folder is gone, hidden or in another category now", () => {
    rememberSpot(CATEGORY.articles, { kind: "feed", id: 99 });
    expect(go(CATEGORY.articles)).toBe("/view/0");
    rememberSpot(CATEGORY.articles, { kind: "feed", id: 20 });
    expect(go(CATEGORY.articles)).toBe("/view/0");
    rememberSpot(CATEGORY.articles, { kind: "feed", id: 30 });
    expect(go(CATEGORY.articles)).toBe("/view/0");
    rememberSpot(CATEGORY.articles, { kind: "folder", id: 5 });
    expect(go(CATEGORY.articles)).toBe("/view/0");
    // Not loaded yet: All too.
    rememberSpot(CATEGORY.articles, { kind: "feed", id: 10 });
    expect(go(CATEGORY.articles, { library: undefined })).toBe("/view/0");
  });

  it("Everything, the tab already open and an open collection don't use it", () => {
    rememberSpot(CATEGORY.articles, { kind: "feed", id: 10 });
    rememberSpot("all", { kind: "feed", id: 10 });
    expect(rememberedSpot("all")).toBeUndefined();
    expect(go("all", { current: CATEGORY.articles })).toBe("/");
    expect(go(CATEGORY.articles, { current: CATEGORY.articles })).toBe("/view/0");
    expect(go(CATEGORY.articles, { collection: "starred" })).toBe("/view/0/starred");
  });

  it("the Hidden tab goes back to its hidden feed or folder while unlocked", () => {
    rememberSpot("hidden", { kind: "feed", id: 30 });
    expect(go("hidden")).toBe("/hidden/feed/30");
    rememberSpot("hidden", { kind: "folder", id: 5 });
    expect(go("hidden")).toBe("/hidden/folder/5");
    expect(go("hidden", { unlocked: false })).toBe("/hidden");
    // Shown again since: no longer the Hidden tab's.
    rememberSpot("hidden", { kind: "feed", id: 10 });
    expect(go("hidden")).toBe("/hidden");
  });

  it("keeps the open tab and the spots for a reload, in this browser tab only", () => {
    saveTab(CATEGORY.audio);
    expect(savedTab()).toBe(CATEGORY.audio);
    rememberSpot(CATEGORY.articles, { kind: "feed", id: 10 });
    expect(JSON.parse(sessionStorage.getItem("lumen.tabSpots") ?? "{}")).toEqual({
      "0": { kind: "feed", id: 10 },
    });
    // Garbage in storage is ignored.
    sessionStorage.setItem("lumen.tab", JSON.stringify("nope"));
    expect(savedTab()).toBeUndefined();
  });
});
