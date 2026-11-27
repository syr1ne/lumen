// Small pure helpers behind the navigation commands (kept apart so they can
// be tested without a page).

import type { Library } from "../../api/client";
import type { Theme } from "../../lib/prefs";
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

/** Tab / Shift+Tab: the next view, wrapping; from a non-view list, the first or last. */
export function stepView(scope: Scope, delta: number, count = 6): number {
  if (scope.kind !== "view") return delta > 0 ? 0 : count - 1;
  return (((scope.view + delta) % count) + count) % count;
}

/**
 * The theme toggle's next choice: always the opposite of what's on screen,
 * and "match system" whenever that's what the device shows anyway (so the
 * first press works for "system" people on a dark device).
 */
export function toggledTheme(theme: Theme, systemDark: boolean): Theme {
  const dark = theme === "system" ? systemDark : theme === "dark";
  const wantDark = !dark;
  if (wantDark === systemDark) return "system";
  return wantDark ? "dark" : "light";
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
