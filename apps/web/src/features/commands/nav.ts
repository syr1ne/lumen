// Small pure helpers behind the navigation commands (kept apart so they can
// be tested without a page).

import type { Library } from "../../api/client";
import type { Scope } from "../layout/state";
import type { Tree } from "../library/tree";

export type TreeKey = { kind: "folder"; id: number } | { kind: "feed"; feedId: number };

/** Sidebar rows in screen order, skipping the insides of collapsed folders. */
export function visibleRows(tree: Tree, collapsed: ReadonlySet<number>): TreeKey[] {
  const out: TreeKey[] = [];
  const walk = (nodes: Tree["folders"]) => {
    for (const node of nodes) {
      out.push({ kind: "folder", id: node.folder.id });
      if (collapsed.has(node.folder.id)) continue;
      walk(node.children);
      for (const s of node.subscriptions) out.push({ kind: "feed", feedId: s.feed_id });
    }
  };
  walk(tree.folders);
  for (const s of tree.subscriptions) out.push({ kind: "feed", feedId: s.feed_id });
  return out;
}

const sameRow = (a: TreeKey, b: TreeKey) =>
  a.kind === "folder" ? b.kind === "folder" && b.id === a.id : b.kind === "feed" && b.feedId === a.feedId;

/** The row `delta` away from `current` (clamped); from nowhere, the first or last. */
export function stepRow(
  rows: readonly TreeKey[],
  current: TreeKey | undefined,
  delta: number,
): TreeKey | undefined {
  if (rows.length === 0) return undefined;
  const at = current ? rows.findIndex((r) => sameRow(r, current)) : -1;
  if (at < 0) return delta > 0 ? rows[0] : rows[rows.length - 1];
  return rows[Math.min(rows.length - 1, Math.max(0, at + delta))];
}

/** The feed or folder a scope shows, if it is one. */
export function scopeRow(scope: Scope): TreeKey | undefined {
  if (scope.kind === "feed") return { kind: "feed", feedId: scope.feedId };
  if (scope.kind === "folder") return { kind: "folder", id: scope.folderId };
  return undefined;
}

/**
 * Tab / Shift+Tab: the next view in the strip's order (people reorder and
 * hide views), wrapping; from a non-view list, the first or last.
 */
export function stepView(scope: Scope, delta: number, order: readonly number[] = [0, 1, 2, 3, 4, 5]): number {
  const n = order.length;
  if (n === 0) return 0;
  const at = scope.kind === "view" ? order.indexOf(scope.view) : -1;
  if (at < 0) return (delta > 0 ? order[0] : order[n - 1]) ?? 0;
  return order[(((at + delta) % n) + n) % n] ?? 0;
}

/** A folder and all its subfolders. */
export function folderAndBelow(library: Library, id: number): Set<number> {
  const out = new Set([id]);
  let grew = true;
  while (grew) {
    grew = false;
    for (const f of library.folders) {
      if (f.parent_id != null && out.has(f.parent_id) && !out.has(f.id)) {
        out.add(f.id);
        grew = true;
      }
    }
  }
  return out;
}
