// Marking many entries read from the timeline (mark all, mark above / below),
// each with an undo that marks exactly the entries it changed unread again.

import type { QueryClient } from "@tanstack/solid-query";
import type { EntrySummary } from "../../api/client";
import {
  type ListMark,
  type MarkReadScope,
  markBound,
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
interface MarkContext {
  qc: QueryClient;
  scope: Scope;
  /** A search is showing: only its loaded results are marked. */
  searching: boolean;
  oldestFirst: boolean;
  /** The loaded entries, in list order. */
  loaded: readonly EntrySummary[];
  /** What the list showed when it loaded: entries stored since stay unread. */
  mark: ListMark;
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

/** Marks a whole feed, folder or view read now (the server's now), with Undo (sidebar menus). */
export async function markScopeRead(qc: QueryClient, target: MarkReadScope): Promise<void> {
  report(qc, await markReadIds(qc, target, {}), true);
}

/**
 * Mark all as read: the server marks the whole scope (what the list could
 * show when its first page loaded);
 * searches mark what is loaded. The loaded entries turn
 * read at once, and come back if the server fails.
 *
 * Later pages can hold entries stored after the first page loaded, which
 * the server's bound leaves unread; they were on screen, so they are marked
 * too, by id (else they would turn unread again on the next refetch).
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
      ids = await markReadIds(ctx.qc, target, markBound(ctx.mark));
      const marked = new Set(ids);
      const shownSince = local.filter((id) => !marked.has(id));
      if (shownSince.length > 0) {
        await setEntryStateMany(ctx.qc, shownSince, { read: true });
        // The counts loaded with the mark above still had them unread.
        await refreshCounts(ctx.qc);
        ids = [...ids, ...shownSince];
      }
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
          ...markBound(ctx.mark),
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
