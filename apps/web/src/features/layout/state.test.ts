import { describe, expect, it } from "vitest";
import type { Library } from "../../api/client";
import { folderView, scopeView, VIEW } from "./state";

const sub = (id: number, folder: number | null, view: number) => ({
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
});
const folder = (id: number, parent: number | null) => ({
  id,
  name: `D${id}`,
  parent_id: parent,
  sort_order: id,
  created_at: "2026-11-27T00:00:00Z",
});

const library = {
  folders: [folder(1, null), folder(2, 1), folder(3, null)],
  lists: [],
  subscriptions: [sub(10, 1, VIEW.audio), sub(11, 2, VIEW.audio), sub(12, 3, VIEW.audio), sub(13, 3, 0)],
} as unknown as Library;

describe("folderView", () => {
  it("is the one view of every feed inside, subfolders included", () => {
    expect(folderView(library, 1)).toBe(VIEW.audio);
    expect(scopeView({ kind: "folder", folderId: 2 }, library)).toBe(VIEW.audio);
  });
  it("is Articles for a mixed or empty folder", () => {
    expect(folderView(library, 3)).toBe(VIEW.articles);
    expect(folderView(library, 99)).toBe(VIEW.articles);
  });
});
