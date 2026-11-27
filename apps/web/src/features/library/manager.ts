// The feed manager's table: one row per subscription with its folder path and
// activity, filtered and sorted (legacy feed_manager.rs).

import type { Library, Schemas, Subscription } from "../../api/client";
import { folderPath } from "./tree";

export type Stats = Schemas["SubscriptionStats"];

export interface ManagerRow {
  sub: Subscription;
  folder: string;
  /** Entries per week over the last 30 days. */
  perWeek: number;
  latest: string | null;
}

export type ManagerStatus = "all" | "failing" | "paused" | "quiet" | "rsshub";
export type ManagerSort = "name" | "folder" | "view" | "added" | "per_week" | "latest" | "status";

/** Fewer than one entry a month counts as quiet. */
const QUIET_PER_WEEK = 0.25;

export function managerRows(library: Library, stats: readonly Stats[] | undefined): ManagerRow[] {
  const bySub = new Map((stats ?? []).map((s) => [s.subscription_id, s]));
  return library.subscriptions.map((sub) => {
    const s = bySub.get(sub.id);
    return {
      sub,
      folder: folderPath(library, sub.folder_id),
      perWeek: s ? (s.entries_30d * 7) / 30 : 0,
      latest: s?.latest_at ?? null,
    };
  });
}

/** Failing, then paused, then fine: what "status" sorts by. */
const statusRank = (r: ManagerRow) => (r.sub.error_count > 0 ? 2 : r.sub.paused ? 1 : 0);

export function filterRows(
  rows: readonly ManagerRow[],
  query: string,
  status: ManagerStatus,
  sort: ManagerSort,
  ascending: boolean,
): ManagerRow[] {
  const q = query.trim().toLocaleLowerCase();
  const c = new Intl.Collator(undefined, { sensitivity: "base", numeric: true });
  const out = rows.filter((r) => {
    if (
      q &&
      !r.sub.title.toLocaleLowerCase().includes(q) &&
      !r.sub.url.toLocaleLowerCase().includes(q) &&
      !r.folder.toLocaleLowerCase().includes(q)
    )
      return false;
    switch (status) {
      case "failing":
        return r.sub.error_count > 0;
      case "paused":
        return r.sub.paused;
      case "quiet":
        return r.perWeek < QUIET_PER_WEEK;
      case "rsshub":
        return r.sub.url.startsWith("rsshub://");
      default:
        return true;
    }
  });
  const cmp = (a: ManagerRow, b: ManagerRow): number => {
    switch (sort) {
      case "name":
        return c.compare(a.sub.title, b.sub.title);
      case "folder":
        return c.compare(a.folder, b.folder);
      case "view":
        return a.sub.view_type - b.sub.view_type;
      case "added":
        return a.sub.created_at.localeCompare(b.sub.created_at);
      case "per_week":
        return a.perWeek - b.perWeek;
      case "latest":
        return (a.latest ?? "").localeCompare(b.latest ?? "");
      case "status":
        return statusRank(a) - statusRank(b);
    }
  };
  return out.sort((a, b) => {
    const o = cmp(a, b) || c.compare(a.sub.title, b.sub.title) || a.sub.id - b.sub.id;
    return ascending ? o : -o;
  });
}

/** "12" or "0.5": entries per week, one decimal below ten. */
export function perWeekLabel(n: number): string {
  return n >= 10 ? String(Math.round(n)) : (Math.round(n * 10) / 10).toString();
}
