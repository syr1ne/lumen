// Drag and drop in the sidebar (legacy sidebar.rs:260-294, 507-636): drop a
// feed or folder on the middle of a folder to move it inside, on the top or
// bottom of a row to put it before or after that row. This is the part
// without the DOM: where a drop lands, whether it is allowed, and the
// changes it makes. Every folder holds one category (ADR 0018), so nothing
// moves into a folder of another category, the same as MoveDialog.tsx.

import type { Library } from "../../api/client";
import type { RowKey } from "./sidebarState";
import { folderSubtree } from "./tree";

export type DropZone = "before" | "into" | "after";

/** Where dragged rows go: inside a folder (null: the top level), or next to a row. */
export type Drop =
  | {
      kind: "into";
      folder: number | null;
      /** At the top level: the category group dropped on (undefined: each row's own). */
      category?: number | undefined;
    }
  | { kind: "before" | "after"; row: RowKey };

/** One row's change: its new folder (undefined: it stays) and new sort value. */
export interface Move {
  key: RowKey;
  parent?: number | null;
  sortOrder?: number;
}

type Refusal = "self" | "cycle" | "category" | "missing";
export type Plan = { ok: true; moves: Move[] } | { ok: false; reason: Refusal };

export const sameDrop = (a: Drop | undefined, b: Drop | undefined): boolean =>
  a === b ||
  (!!a &&
    !!b &&
    (a.kind === "into"
      ? b.kind === "into" && a.folder === b.folder && a.category === b.category
      : a.kind === b.kind && a.row === (b as { row: RowKey }).row));

/**
 * The part of a row the pointer is over (legacy `zone_for`): a folder's top
 * and bottom quarters put things before or after it, its middle inside; a
 * feed's halves put things before or after it. Without reordering (another
 * sort than manual, or nothing of the row's kind dragged) the whole row
 * means inside: the folder itself, or a feed's folder.
 */
export function zoneAt(offset: number, height: number, folder: boolean, reorder: boolean): DropZone {
  if (!reorder) return "into";
  const y = offset / Math.max(height, 1);
  if (folder) return y < 0.25 ? "before" : y > 0.75 ? "after" : "into";
  return y < 0.5 ? "before" : "after";
}

interface Row {
  key: RowKey;
  id: number;
  parent: number | null;
  category: number;
  sortOrder: number;
  title: string;
}

function rows(library: Library) {
  const known = new Set(library.folders.map((f) => f.id));
  // A parent that isn't there means the top level, as in buildTree.
  const parent = (id: number | null | undefined) => (id != null && known.has(id) ? id : null);
  const all = new Map<RowKey, Row>();
  for (const f of library.folders) {
    all.set(`f${f.id}`, {
      key: `f${f.id}`,
      id: f.id,
      parent: parent(f.parent_id),
      category: f.category,
      sortOrder: f.sort_order,
      title: f.name,
    });
  }
  for (const s of library.subscriptions) {
    all.set(`s${s.id}`, {
      key: `s${s.id}`,
      id: s.id,
      parent: parent(s.folder_id),
      category: s.view_type,
      sortOrder: s.sort_order,
      title: s.title,
    });
  }
  return all;
}

/** The drop a pointer `offset` pixels down a row of `height` pixels means. */
export function dropAt(
  library: Library,
  items: readonly RowKey[],
  row: RowKey,
  offset: number,
  height: number,
  manual: boolean,
): Drop | undefined {
  const target = rows(library).get(row);
  if (!target) return undefined;
  const folder = row.startsWith("f");
  const reorder = manual && items.some((k) => k[0] === row[0]);
  const zone = zoneAt(offset, height, folder, reorder);
  if (zone !== "into") return { kind: zone, row };
  return { kind: "into", folder: folder ? target.id : target.parent, category: target.category };
}

/**
 * What a drag carries: the selection, in the order the sidebar shows it,
 * when the dragged row is part of it; else the row alone.
 */
export function dragItems(key: RowKey, selected: ReadonlySet<RowKey>, order: readonly RowKey[]): RowKey[] {
  if (selected.size < 2 || !selected.has(key)) return [key];
  const at = new Map(order.map((k, i) => [k, i]));
  // Selected rows that aren't shown (in a closed folder) come last.
  const rank = (k: RowKey, i: number) => at.get(k) ?? order.length + i;
  return [...selected]
    .map((k, i) => ({ k, r: rank(k, i) }))
    .sort((a, b) => a.r - b.r)
    .map((x) => x.k);
}

/** The dragged rows' names, one a line (what a drop outside the app gets). */
export function dragText(library: Library, items: readonly RowKey[]): string {
  const all = rows(library);
  return items.map((k) => all.get(k)?.title ?? "").join("\n");
}

/**
 * Sort values for rows in their new order: `values` holds each row's value,
 * or undefined for the rows being placed. The longest run already in order
 * keeps its values and the rest go evenly between them: one row dropped
 * between 2 and 3 gets 2.5, before a first row at 1 gets 0 (legacy
 * `neighbour_sort`). Rows that share a value (feeds start at 0) can't be
 * told apart by it, so some of them get new values too.
 */
export function spread(values: readonly (number | undefined)[]): number[] {
  const n = values.length;
  const len = new Array<number>(n).fill(0);
  const prev = new Array<number>(n).fill(-1);
  let best = -1;
  for (let i = 0; i < n; i++) {
    const v = values[i];
    if (v === undefined) continue;
    len[i] = 1;
    for (let j = 0; j < i; j++) {
      const w = values[j];
      const lj = len[j] ?? 0;
      if (w !== undefined && w < v && lj + 1 > (len[i] ?? 0)) {
        len[i] = lj + 1;
        prev[i] = j;
      }
    }
    if (best < 0 || (len[i] ?? 0) > (len[best] ?? 0)) best = i;
  }
  const keep = new Set<number>();
  for (let i = best; i >= 0; i = prev[i] ?? -1) keep.add(i);
  const out = values.map((v, i) => (keep.has(i) && v !== undefined ? v : Number.NaN));
  for (let i = 0; i < n; ) {
    if (keep.has(i)) {
      i++;
      continue;
    }
    let j = i;
    while (j < n && !keep.has(j)) j++;
    const lo = i > 0 ? out[i - 1] : undefined;
    const hi = j < n ? out[j] : undefined;
    const m = j - i;
    for (let k = 0; k < m; k++) {
      out[i + k] =
        lo !== undefined && hi !== undefined
          ? lo + ((hi - lo) * (k + 1)) / (m + 1)
          : hi !== undefined
            ? hi - (m - k)
            : (lo ?? 0) + k + 1;
    }
    i = j;
  }
  // Halved too often for doubles to tell apart: number them afresh.
  for (let k = 1; k < n; k++) {
    if (!((out[k] ?? 0) > (out[k - 1] ?? 0))) return values.map((_, x) => x + 1);
  }
  return out;
}

/**
 * The changes a drop makes, or why it can't happen: onto a dragged row, a
 * folder into itself or a folder inside it, or anything into a folder (or a
 * category's top level) of another category. Rows inside a dragged folder
 * move with it. Rows of the target's kind are put before or after it;
 * the others (and everything dropped inside a folder) keep their sort value
 * and only change folder, as MoveDialog does.
 */
export function planDrop(library: Library, items: readonly RowKey[], drop: Drop): Plan {
  const all = rows(library);
  const dragged = items.map((k) => all.get(k)).filter((r): r is Row => r !== undefined);
  if (dragged.length === 0) return { ok: false, reason: "missing" };
  const folders = new Set(dragged.filter((r) => r.key.startsWith("f")).map((r) => r.id));
  const within = new Set<number>();
  for (const id of folders) for (const x of folderSubtree(library, id)) if (x !== id) within.add(x);
  const moving = dragged.filter((r) =>
    r.key.startsWith("f")
      ? !within.has(r.id)
      : r.parent == null || !(within.has(r.parent) || folders.has(r.parent)),
  );

  let parent: number | null;
  let category: number | undefined;
  let target: Row | undefined;
  if (drop.kind === "into") {
    parent = drop.folder;
    if (parent == null) category = drop.category;
    else {
      if (folders.has(parent)) return { ok: false, reason: "self" };
      const f = all.get(`f${parent}`);
      if (!f) return { ok: false, reason: "missing" };
      category = f.category;
    }
  } else {
    if (items.includes(drop.row)) return { ok: false, reason: "self" };
    target = all.get(drop.row);
    if (!target) return { ok: false, reason: "missing" };
    parent = target.parent;
    category = target.category;
  }
  if (category !== undefined && moving.some((r) => r.category !== category)) {
    return { ok: false, reason: "category" };
  }
  if (parent != null) {
    const into = parent;
    if (moving.some((r) => r.key.startsWith("f") && folderSubtree(library, r.id).has(into))) {
      return { ok: false, reason: "cycle" };
    }
  }

  const moves: Move[] = [];
  const kind = target?.key[0];
  for (const r of moving) {
    if (r.key[0] !== kind && r.parent !== parent) moves.push({ key: r.key, parent });
  }
  if (target && drop.kind !== "into") {
    const placed = moving.filter((r) => r.key[0] === kind);
    const placing = new Set(placed.map((r) => r.key));
    const anchor = target;
    const siblings = [...all.values()]
      .filter(
        (r) =>
          r.key[0] === kind &&
          r.parent === anchor.parent &&
          r.category === anchor.category &&
          !placing.has(r.key),
      )
      .sort((a, b) => a.sortOrder - b.sortOrder || a.id - b.id);
    const at = siblings.findIndex((r) => r.key === anchor.key) + (drop.kind === "after" ? 1 : 0);
    const order = [...siblings.slice(0, at), ...placed, ...siblings.slice(at)];
    const values = spread(order.map((r) => (placing.has(r.key) ? undefined : r.sortOrder)));
    order.forEach((r, i) => {
      const sortOrder = values[i];
      if (sortOrder === undefined || (!placing.has(r.key) && sortOrder === r.sortOrder)) return;
      moves.push(r.parent === parent ? { key: r.key, sortOrder } : { key: r.key, parent, sortOrder });
    });
  }
  return { ok: true, moves };
}

/** The library with the moves made (shown at once, before the server answers). */
export function applyMoves(library: Library, moves: readonly Move[]): Library {
  const by = new Map(moves.map((m) => [m.key, m]));
  return {
    ...library,
    folders: library.folders.map((f) => {
      const m = by.get(`f${f.id}`);
      if (!m) return f;
      return {
        ...f,
        ...(m.parent !== undefined && { parent_id: m.parent }),
        ...(m.sortOrder !== undefined && { sort_order: m.sortOrder }),
      };
    }),
    subscriptions: library.subscriptions.map((s) => {
      const m = by.get(`s${s.id}`);
      if (!m) return s;
      return {
        ...s,
        ...(m.parent !== undefined && { folder_id: m.parent }),
        ...(m.sortOrder !== undefined && { sort_order: m.sortOrder }),
      };
    }),
  };
}
