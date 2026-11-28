// The sidebar's own state: which folders and category groups are open, how
// subscriptions are sorted and grouped (per device, in localStorage), and
// the multi-selection and a drag in progress (in memory).

import { createSignal } from "solid-js";
import { readPref, writePref } from "../../lib/storage";
import { type Drop, sameDrop } from "./dnd";
import { SUBSCRIPTION_SORTS, type SubscriptionSort } from "./tree";

function numberSet(name: string): Set<number> {
  const saved = readPref(name);
  return new Set(Array.isArray(saved) ? saved.filter((n): n is number => typeof n === "number") : []);
}

function stringSet(name: string): Set<string> {
  const saved = readPref(name);
  return new Set(Array.isArray(saved) ? saved.filter((n): n is string => typeof n === "string") : []);
}

const [collapsed, setCollapsed] = createSignal(numberSet("collapsedFolders"));

export { collapsed };

function saveCollapsed(next: Set<number>) {
  setCollapsed(next);
  writePref("collapsedFolders", [...next]);
}

export function toggleFolder(id: number) {
  const next = new Set(collapsed());
  if (next.has(id)) next.delete(id);
  else next.add(id);
  saveCollapsed(next);
}

/** Opens one folder (to show something just put inside it). */
export function expandFolder(id: number) {
  if (!collapsed().has(id)) return;
  const next = new Set(collapsed());
  next.delete(id);
  saveCollapsed(next);
}

/**
 * Category groups that are closed: `c<n>` in the normal tabs, `h<n>` in
 * the Hidden tab.
 */
const [closedGroups, setClosedGroups] = createSignal(stringSet("closedCategories"));

export { closedGroups };

function saveClosedGroups(next: Set<string>) {
  setClosedGroups(next);
  writePref("closedCategories", [...next]);
}

/** The key of a category group in the normal tabs or the Hidden tab. */
export const groupKey = (category: number, hidden: boolean) => `${hidden ? "h" : "c"}${category}`;

export function toggleCategoryGroup(key: string) {
  const next = new Set(closedGroups());
  if (next.has(key)) next.delete(key);
  else next.add(key);
  saveClosedGroups(next);
}

/** Opens a category group (to show something just put inside it). */
export function expandCategoryGroup(key: string) {
  if (!closedGroups().has(key)) return;
  const next = new Set(closedGroups());
  next.delete(key);
  saveClosedGroups(next);
}

/** Opens every folder (and, given their keys, category groups). */
export function expandAll(groups: readonly string[] = []) {
  saveCollapsed(new Set());
  if (groups.length > 0) saveClosedGroups(new Set([...closedGroups()].filter((g) => !groups.includes(g))));
}

/** Closes every folder in `ids`, keeping other folders as they are. */
export function collapseAll(ids: number[]) {
  saveCollapsed(new Set([...collapsed(), ...ids]));
}

/** Site groups ("3 feeds from example.com") start closed; these are open. */
const [openGroups, setOpenGroups] = createSignal(stringSet("openSiteGroups"));

export { openGroups };

export function toggleGroup(key: string) {
  const next = new Set(openGroups());
  if (next.has(key)) next.delete(key);
  else next.add(key);
  setOpenGroups(next);
  writePref("openSiteGroups", [...next]);
}

function pref<T>(name: string, fallback: T, valid: (v: unknown) => v is T) {
  const saved = readPref(name);
  const [get, set] = createSignal<T>(valid(saved) ? saved : fallback);
  return [
    get,
    (v: T) => {
      set(() => v);
      writePref(name, v);
    },
  ] as const;
}

const isBool = (v: unknown): v is boolean => typeof v === "boolean";
const isSort = (v: unknown): v is SubscriptionSort =>
  typeof v === "string" && (SUBSCRIPTION_SORTS as readonly string[]).includes(v);

export const [subscriptionSort, setSubscriptionSort] = pref<SubscriptionSort>(
  "subscriptionSort",
  "manual",
  isSort,
);
export const [groupSites, setGroupSites] = pref("groupSites", false, isBool);
export const [hideReadFeeds, setHideReadFeeds] = pref("hideReadFeeds", false, isBool);

/** A selected row: `s<subscription id>` or `f<folder id>`. */
export type RowKey = `s${number}` | `f${number}`;

const [selection, setSelection] = createSignal<ReadonlySet<RowKey>>(new Set());
let anchor: RowKey | undefined;

export { selection };

/** Empties the selection; `from` is where a later Shift-click range starts (a plain click). */
export function clearSelection(from?: RowKey) {
  anchor = from;
  if (selection().size > 0) setSelection(new Set<RowKey>());
}

/** Drops selected rows that are no longer listed (deleted, another tab's). */
export function pruneSelection(listed: (key: RowKey) => boolean) {
  const kept = [...selection()].filter(listed);
  if (kept.length !== selection().size) setSelection(new Set(kept));
  if (anchor !== undefined && !listed(anchor)) anchor = undefined;
}

/** ⌘/Ctrl-click: adds or removes one row. */
export function toggleSelected(key: RowKey) {
  const next = new Set(selection());
  if (next.has(key)) next.delete(key);
  else next.add(key);
  anchor = key;
  setSelection(next);
}

/** Shift-click: selects from the last clicked row to this one, in `order`. */
export function selectRange(key: RowKey, order: readonly RowKey[]) {
  const from = anchor === undefined ? -1 : order.indexOf(anchor);
  const to = order.indexOf(key);
  if (from < 0 || to < 0) {
    toggleSelected(key);
    return;
  }
  const [a, b] = from < to ? [from, to] : [to, from];
  setSelection(new Set([...selection(), ...order.slice(a, b + 1)]));
}

export const selectedIds = (kind: "s" | "f"): number[] =>
  [...selection()].filter((k) => k.startsWith(kind)).map((k) => Number(k.slice(1)));

/** The row being renamed in place (double-click, or Rename in its menu). */
export const [renaming, setRenaming] = createSignal<RowKey>();

/** The rows being dragged (empty when nothing is), in their order. */
export const [dragging, setDragging] = createSignal<readonly RowKey[]>([]);

/** Where the rows would land if dropped now (undefined: nowhere). */
export const [dropHint, setDropHint] = createSignal<Drop | undefined>(undefined, { equals: sameDrop });
