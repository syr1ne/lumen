// Marking many entries read from the timeline (mark all, mark above / below),
// each with an undo that marks exactly the entries it changed unread again.

import type { QueryClient } from "@tanstack/solid-query";
import type { EntrySummary } from "../../api/client";
import {
  type MarkReadScope,
  markReadIds,
  patchEntriesInCache,
  refreshCounts,
  refreshReading,
  setEntryStateMany,
} from "../../api/queries";
import { toast } from "../../components/Toasts";
import { t } from "../../i18n";
import { offerUndo } from "../../lib/undo";
import { isCollection, type Scope, scopeMarkRead } from "../layout/state";
import { loadedAround, relativeBound } from "./grouping";

/** The list on screen, as the marking actions need it. */
export interface MarkContext {
  qc: QueryClient;
  scope: Scope;
  /** A search is showing: only its loaded results are marked. */
  searching: boolean;
  oldestFirst: boolean;
  /** The loaded entries, in list order. */
  loaded: readonly EntrySummary[];
  /** When the list was loaded (ms): entries stored since stay unread. */
  loadedAt: number;
}

const unreadIds = (entries: readonly EntrySummary[]) => entries.filter((e) => !e.read_at).map((e) => e.id);

/** "Marked N as read" with Undo, or "Already all read". */
function report(qc: QueryClient, ids: readonly number[], reload: boolean): void {
  if (ids.length === 0) {
    toast({ title: t("timeline.already_read") });
    return;
  }
  offerUndo(t("timeline.marked_read", { n: ids.length }), async () => {
    await setEntryStateMany(qc, ids, { read: false });
    await (reload ? refreshReading(qc) : refreshCounts(qc));
  });
}

/** Marks a whole feed, folder, view or list read now, with Undo (sidebar menus). */
export async function markScopeRead(qc: QueryClient, target: MarkReadScope): Promise<void> {
  report(qc, await markReadIds(qc, target, { until: new Date().toISOString() }), true);
}

/**
 * Mark all as read: the server marks the whole scope (up to load time);
 * smart folders and searches mark what is loaded. The loaded entries turn
 * read at once, and come back if the server fails.
 */
export async function markAll(ctx: MarkContext): Promise<void> {
  const target = ctx.searching ? undefined : scopeMarkRead(ctx.scope);
  const local = unreadIds(ctx.loaded);
  let ids: number[];
  if (!target) {
    await setEntryStateMany(ctx.qc, local, { read: true });
    ids = local;
  } else {
    patchEntriesInCache(ctx.qc, local, { read: true });
    try {
      ids = await markReadIds(ctx.qc, target, { until: new Date(ctx.loadedAt).toISOString() });
    } catch (err) {
      await refreshReading(ctx.qc);
      throw err;
    }
  }
  report(ctx.qc, ids, true);
}

/**
 * Mark above / below an entry as read. The server goes by the timeline's own
 * key `(sort_at, id)`, so it marks exactly what the list shows on that side,
 * loaded or not; the list stays where it is.
 */
export async function markRelative(ctx: MarkContext, anchor: number, above: boolean): Promise<void> {
  if (isCollection(ctx.scope)) {
    toast({ title: t("timeline.mark_relative_unavailable") });
    return;
  }
  const target = ctx.searching ? undefined : scopeMarkRead(ctx.scope);
  const local = loadedAround(ctx.loaded, anchor, above);
  let ids: number[];
  if (!target) {
    await setEntryStateMany(ctx.qc, local, { read: true });
    ids = local;
  } else {
    patchEntriesInCache(ctx.qc, local, { read: true });
    try {
      ids = await markReadIds(
        ctx.qc,
        target,
        {
          until: new Date(ctx.loadedAt).toISOString(),
          [relativeBound(above, ctx.oldestFirst)]: anchor,
        },
        false,
      );
    } catch (err) {
      await refreshReading(ctx.qc);
      throw err;
    }
  }
  report(ctx.qc, ids, false);
}
