import { describe, expect, it } from "vitest";
import type { Library } from "../../api/client";
import { defaultChoice, folderOptions, followCategory, keepFolder } from "./follow";

const folder = (id: number, category: number) => ({
  id,
  name: `F${id}`,
  parent_id: null,
  category,
  hidden: false,
  sort_order: id,
  created_at: "2026-11-27T00:00:00Z",
});
const library = {
  folders: [folder(1, 0), folder(2, 3), folder(3, 3)],
  subscriptions: [],
} as unknown as Library;

describe("the add-feed window's category and folder", () => {
  it("starts on the tab's category, or the feed's suggestion on All", () => {
    expect(defaultChoice(3, 2)).toBe(3);
    expect(defaultChoice("all", 2)).toBe(2);
    expect(defaultChoice("all", undefined)).toBe(0);
    expect(defaultChoice("hidden", 4)).toBe(4);
  });

  it("offers the chosen category's folders, or every folder with All", () => {
    expect(folderOptions(library, 3).map((f) => f.id)).toEqual([2, 3]);
    expect(folderOptions(library, 2)).toEqual([]);
    expect(folderOptions(library, "all").map((f) => f.id)).toEqual([1, 2, 3]);
  });

  it("with All, a folder decides the category; without one, the suggestion", () => {
    expect(followCategory(library, 4, null, 2)).toBe(4);
    expect(followCategory(library, "all", 2, 1)).toBe(3);
    expect(followCategory(library, "all", null, 1)).toBe(1);
    expect(followCategory(library, "all", null, undefined)).toBe(0);
  });

  it("drops a folder of another category when the category changes", () => {
    expect(keepFolder(library, 3, 2)).toBe(2);
    expect(keepFolder(library, 0, 2)).toBeNull();
    expect(keepFolder(library, "all", 2)).toBe(2);
    expect(keepFolder(library, 0, null)).toBeNull();
  });
});
