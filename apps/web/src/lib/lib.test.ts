import { describe, expect, it } from "vitest";
import type { Library } from "../api/client";
import { fuzzyScore } from "../features/commands/Palette";
import { compareVersions } from "../features/layout/VersionBanner";
import { buildTree, flattenFolders } from "../features/library/tree";
import { keyName, ShortcutMatcher } from "./shortcuts";

const key = (k: string, mods: Partial<KeyboardEvent> = {}) =>
  keyName({ key: k, metaKey: false, ctrlKey: false, altKey: false, shiftKey: false, ...mods });

describe("shortcuts", () => {
  it("names keys", () => {
    expect(key("j")).toBe("j");
    expect(key("A", { shiftKey: true })).toBe("shift+a");
    expect(key("?", { shiftKey: true })).toBe("?");
    expect(key("Escape")).toBe("escape");
  });

  it("matches single keys and sequences", () => {
    const ran: string[] = [];
    const m = new ShortcutMatcher(() => [
      { keys: "j", run: () => ran.push("j") },
      { keys: "g a", run: () => ran.push("ga") },
      { keys: "g s", run: () => ran.push("gs") },
    ]);
    m.press("j", 0)?.run();
    expect(m.press("g", 10)).toBeUndefined();
    m.press("s", 20)?.run();
    // A sequence that waits too long is dropped.
    m.press("g", 30);
    expect(m.press("a", 2000)).toBeUndefined();
    expect(ran).toEqual(["j", "gs"]);
  });
});

describe("buildTree", () => {
  const sub = (id: number, folder: number | null, unread: number) => ({
    id,
    feed_id: id * 10,
    folder_id: folder,
    title: `S${id}`,
    url: "",
    view_type: 0,
    sort_order: id,
    created_at: "",
    unread_count: unread,
    error_count: 0,
  });
  const folder = (id: number, parent: number | null) => ({
    id,
    parent_id: parent,
    name: `F${id}`,
    sort_order: id,
    created_at: "",
  });

  it("nests folders and rolls unread counts up", () => {
    const lib: Library = {
      folders: [folder(1, null), folder(2, 1), folder(3, 99)],
      lists: [],
      subscriptions: [sub(1, 2, 3), sub(2, 1, 1), sub(3, null, 5), sub(4, 42, 2)],
    };
    const tree = buildTree(lib);
    expect(tree.unread).toBe(11);
    // Folder 3's parent and subscription 4's folder are unknown: top level.
    expect(tree.folders.map((n) => n.folder.id)).toEqual([1, 3]);
    expect(tree.subscriptions.map((s) => s.id)).toEqual([3, 4]);
    expect(tree.folders[0]?.unread).toBe(4);
    expect(flattenFolders(tree).map((f) => [f.folder.id, f.depth])).toEqual([
      [1, 0],
      [2, 1],
      [3, 0],
    ]);
  });
});

describe("fuzzyScore", () => {
  it("prefers direct matches and rejects misses", () => {
    expect(fuzzyScore("", "Anything")).toBe(0);
    expect(fuzzyScore("star", "Go to starred")).toBeLessThan(fuzzyScore("gts", "Go to starred") ?? 0);
    expect(fuzzyScore("xyz", "Go to starred")).toBeUndefined();
  });
});

describe("compareVersions", () => {
  it("compares numerically", () => {
    expect(compareVersions("0.10.0", "0.9.3")).toBe(1);
    expect(compareVersions("0.1.0", "0.1")).toBe(0);
    expect(compareVersions("0.1.0", "0.2.0")).toBe(-1);
  });
});
