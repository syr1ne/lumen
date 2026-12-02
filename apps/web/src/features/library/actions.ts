// Library actions shared by the sidebar menus, the edit dialogs and the feed
// manager: bulk changes, refresh, and unsubscribe / delete with undo. Every
// change is committed at once; undo puts it back (it doesn't wait on a timer
// that closing the tab would lose).

import type { QueryClient } from "@tanstack/solid-query";
import { api, type Folder, type Library, type Schemas, type Subscription, unwrap } from "../../api/client";
import { type FeedRefreshed, onFeedRefreshed } from "../../api/events";
import {
  cachedEntryIdsOfFeeds,
  dropFeedsFromLists,
  keys,
  patchEntriesInCache,
  refreshReading,
} from "../../api/queries";
import { toast, toastError } from "../../components/Toasts";
import { t } from "../../i18n";
import { offerUndo } from "../../lib/undo";
import { applyMoves, type Move } from "./dnd";
import { folderSubtree, isHiddenFolder } from "./tree";

export type BulkAction = Schemas["BulkAction"];

/** Feed-manager stats; a key of its own so bulk changes can refresh it. */
export const statsKey = ["subscription-stats"] as const;

/** Refresh intervals offered in menus and dialogs (seconds). */
export const INTERVALS = [900, 1800, 3600, 10_800, 21_600, 43_200, 86_400] as const;

/** "15 min", "3 h", "1 day" in the current locale. */
export function intervalLabel(secs: number): string {
  if (secs % 86_400 === 0) return t("interval.days", { n: secs / 86_400 });
  if (secs % 3600 === 0) return t("interval.hours", { n: secs / 3600 });
  return t("interval.minutes", { n: Math.round(secs / 60) });
}

const libraryChanged = (qc: QueryClient) =>
  Promise.all([
    qc.invalidateQueries({ queryKey: keys.library }),
    qc.invalidateQueries({ queryKey: statsKey }),
  ]);

/** The server's limit on ids in one bulk request. */
const BULK_MAX = 1000;

/** The feeds these subscriptions follow (from the cached library). */
function feedsOf(qc: QueryClient, subscriptionIds: readonly number[]): Set<number> {
  const wanted = new Set(subscriptionIds);
  const subs = qc.getQueryData<Library>(keys.library)?.subscriptions ?? [];
  return new Set(subs.filter((s) => wanted.has(s.id)).map((s) => s.feed_id));
}

/**
 * What a change to these feeds does to the lists already loaded, in place:
 * the list on screen keeps its pages and its place (refreshLists). Marked
 * read: their entries turn read. Unsubscribed: they leave every list.
 * Hidden (or shown): they leave the lists of the other side.
 */
function patchLists(qc: QueryClient, feeds: ReadonlySet<number>, action: BulkAction): void {
  if (action.op === "mark_read") patchEntriesInCache(qc, cachedEntryIdsOfFeeds(qc, feeds), { read: true });
  else if (action.op === "unsubscribe") dropFeedsFromLists(qc, feeds);
  else if (action.op === "set_hidden") dropFeedsFromLists(qc, feeds, (f) => !!f.hidden !== action.hidden);
}

/**
 * One action on many subscriptions, sent BULK_MAX at a time (Select all in
 * a big library is more than one request takes); returns the server's count.
 */
export async function bulk(qc: QueryClient, ids: readonly number[], action: BulkAction): Promise<number> {
  let count = 0;
  const changed = async () => {
    if (action.op === "mark_read" || action.op === "unsubscribe") await refreshReading(qc);
    await libraryChanged(qc);
  };
  try {
    for (let i = 0; i < ids.length; i += BULK_MAX) {
      const body = { ids: ids.slice(i, i + BULK_MAX), action };
      const feeds = feedsOf(qc, body.ids);
      count += (await unwrap(api.POST("/api/v1/subscriptions/bulk", { body }))).count;
      patchLists(qc, feeds, action);
    }
  } catch (err) {
    // The first requests may have done their part: show it.
    if (count > 0) await changed();
    throw err;
  }
  await changed();
  return count;
}

/**
 * Saves what a drag in the sidebar did (dnd.ts `planDrop`). The sidebar
 * shows it at once; if the server refuses any of it, the sidebar goes back
 * and says why. Folder changes go first, in order (a folder may move into
 * one that moved); new sort values then go together, and feeds that only
 * change folder go last in one bulk move per folder, as in MoveDialog. A
 * row that changes category sends its folder and category in one request
 * (ADR 0021), so it is never left in a folder of another category. A
 * hidden mark is never off while the row is out of a hidden folder: a feed
 * sends it with its folder (one statement on the server); a folder gets
 * the mark before it moves (the server applies it first) and loses it
 * only after it is back inside.
 */
export async function saveMoves(qc: QueryClient, moves: readonly Move[]): Promise<boolean> {
  if (moves.length === 0) return true;
  await qc.cancelQueries({ queryKey: keys.library });
  const before = qc.getQueryData<Library>(keys.library);
  if (before) qc.setQueryData<Library>(keys.library, applyMoves(before, moves));
  const patch = async (m: Move): Promise<void> => {
    const id = Number(m.key.slice(1));
    const sort = m.sortOrder !== undefined && { sort_order: m.sortOrder };
    if (m.key.startsWith("s")) {
      await unwrap(
        api.PATCH("/api/v1/subscriptions/{id}", {
          params: { path: { id } },
          body: {
            ...(m.parent !== undefined && { folder_id: m.parent }),
            ...(m.category !== undefined && { view_type: m.category }),
            ...(m.hidden !== undefined && { hidden: m.hidden }),
            ...sort,
          },
        }),
      );
    } else {
      await unwrap(
        api.PATCH("/api/v1/folders/{id}", {
          params: { path: { id } },
          body: {
            ...(m.parent !== undefined && { parent_id: m.parent }),
            ...(m.category !== undefined && { category: m.category }),
            ...(m.hidden === true && { hidden: true }),
            ...sort,
          },
        }),
      );
      if (m.hidden === false) {
        await unwrap(
          api.PATCH("/api/v1/folders/{id}", { params: { path: { id } }, body: { hidden: false } }),
        );
      }
    }
  };
  const toFolder = new Map<number | null, number[]>();
  const moved: Move[] = [];
  const sorted: Move[] = [];
  for (const m of moves) {
    if (
      m.key.startsWith("s") &&
      m.parent !== undefined &&
      m.sortOrder === undefined &&
      m.category === undefined &&
      m.hidden === undefined
    ) {
      toFolder.set(m.parent, [...(toFolder.get(m.parent) ?? []), Number(m.key.slice(1))]);
    } else if (m.parent !== undefined || m.hidden !== undefined) moved.push(m);
    else sorted.push(m);
  }
  try {
    for (const m of moved) await patch(m);
    await Promise.all(sorted.map(patch));
    for (const [folder, ids] of toFolder) {
      for (let i = 0; i < ids.length; i += 1000) {
        await bulk(qc, ids.slice(i, i + 1000), { op: "move", folder_id: folder });
      }
    }
    return true;
  } catch (err) {
    if (before) qc.setQueryData<Library>(keys.library, before);
    toastError(err);
    return false;
  } finally {
    await libraryChanged(qc);
  }
}

/** What `POST /subscriptions/restore` needs to bring a subscription back. */
export function subscriptionSnapshot(s: Subscription): Schemas["SubscriptionSnapshot"] {
  return {
    url: s.url,
    folder_id: s.folder_id ?? null,
    title: s.custom_title ?? null,
    view_type: s.view_type,
    sort_order: s.sort_order,
    refresh_interval_secs: s.refresh_interval_secs ?? null,
    paused: s.paused,
    full_text: s.full_text ?? null,
    hidden: s.hidden,
    mute_notifications: s.mute_notifications,
  };
}

async function restoreSubscriptions(qc: QueryClient, subs: Schemas["SubscriptionSnapshot"][]) {
  if (subs.length === 0) return;
  await unwrap(api.POST("/api/v1/subscriptions/restore", { body: { subscriptions: subs } }));
  await refreshReading(qc);
  await libraryChanged(qc);
}

/**
 * Unsubscribes now and offers Undo, which subscribes again with every
 * setting (read state was never removed).
 */
export async function unsubscribeWithUndo(qc: QueryClient, subs: Subscription[]): Promise<boolean> {
  if (subs.length === 0) return false;
  const snapshots = subs.map(subscriptionSnapshot);
  try {
    if (subs.length === 1 && subs[0]) {
      await unwrap(api.DELETE("/api/v1/subscriptions/{id}", { params: { path: { id: subs[0].id } } }));
      dropFeedsFromLists(qc, new Set([subs[0].feed_id]));
      await refreshReading(qc);
      await libraryChanged(qc);
    } else {
      for (let i = 0; i < subs.length; i += 1000) {
        await bulk(
          qc,
          subs.slice(i, i + 1000).map((s) => s.id),
          { op: "unsubscribe" },
        );
      }
    }
  } catch (err) {
    toastError(err);
    return false;
  }
  // ⌘Z runs the same undo (lib/undo.ts).
  offerUndo(
    subs.length === 1
      ? t("feed.unsubscribed", { name: subs[0]?.title ?? "" })
      : t("feed.unsubscribed_many", { n: subs.length }),
    () => {
      void (async () => {
        try {
          for (let i = 0; i < snapshots.length; i += 1000) {
            await restoreSubscriptions(qc, snapshots.slice(i, i + 1000));
          }
          toast({ title: t("toast.restored") });
        } catch (err) {
          toastError(err);
        }
      })();
    },
  );
  return true;
}

/** A folder subtree as `POST /folders/restore` wants it, parents first. */
export function folderSnapshots(library: Library, id: number): Schemas["FolderSnapshot"][] {
  const ids = folderSubtree(library, id);
  return library.folders
    .filter((f) => ids.has(f.id))
    .map((f: Folder) => ({
      id: f.id,
      parent_id: f.parent_id ?? null,
      name: f.name,
      sort_order: f.sort_order,
      icon: f.icon ?? null,
      color: f.color ?? null,
      category: f.category,
      refresh_interval_secs: f.refresh_interval_secs ?? null,
      full_text: f.full_text ?? null,
      hidden: f.hidden,
      entry_order: f.entry_order ?? null,
      pictures_layout: f.pictures_layout ?? null,
    }));
}

/**
 * Deletes a folder (and its subfolders) now and offers Undo. The feeds
 * inside move to the top level, or are unsubscribed with `withFeeds`; Undo
 * rebuilds the folders with their settings and puts the feeds back.
 */
export async function deleteFolderWithUndo(
  qc: QueryClient,
  library: Library,
  folder: Folder,
  withFeeds: boolean,
): Promise<boolean> {
  const folders = folderSnapshots(library, folder.id);
  const inside = folderSubtree(library, folder.id);
  const subs = library.subscriptions.filter((s) => s.folder_id != null && inside.has(s.folder_id));
  try {
    await unwrap(
      api.DELETE("/api/v1/folders/{id}", {
        params: { path: { id: folder.id }, query: { unsubscribe: withFeeds } },
      }),
    );
    if (withFeeds) {
      dropFeedsFromLists(qc, new Set(subs.map((s) => s.feed_id)));
      await refreshReading(qc);
    }
    await libraryChanged(qc);
  } catch (err) {
    toastError(err);
    return false;
  }
  // ⌘Z runs the same undo (lib/undo.ts).
  offerUndo(t("folder.deleted", { name: folder.name }), () => {
    void (async () => {
      try {
        const placements = withFeeds
          ? []
          : subs.map((s) => ({ subscription_id: s.id, folder_id: s.folder_id ?? folder.id }));
        const restored = await unwrap(
          api.POST("/api/v1/folders/restore", { body: { folders, subscriptions: placements } }),
        );
        if (withFeeds) {
          const newId = new Map(restored.folders.map((c) => [c.old_id, c.new_id]));
          await restoreSubscriptions(
            qc,
            subs.map((s) => ({
              ...subscriptionSnapshot(s),
              folder_id: s.folder_id == null ? null : (newId.get(s.folder_id) ?? null),
            })),
          );
        }
        await libraryChanged(qc);
        toast({ title: t("toast.restored") });
      } catch (err) {
        toastError(err);
      }
    })();
  });
  return true;
}

/**
 * Hides feeds (they vanish everywhere until hidden feeds are unlocked) or
 * shows them again. A feed hidden by its folder comes out of that folder,
 * to the top level of its category, so it shows. Returns whether it worked.
 */
export async function setSubscriptionsHidden(
  qc: QueryClient,
  library: Library | undefined,
  subs: readonly Subscription[],
  hidden: boolean,
): Promise<boolean> {
  if (subs.length === 0) return false;
  try {
    const ids = subs.map((s) => s.id);
    for (let i = 0; i < ids.length; i += 1000) {
      await bulk(qc, ids.slice(i, i + 1000), { op: "set_hidden", hidden });
    }
    const inHiddenFolder = hidden
      ? []
      : subs.filter((s) => library && isHiddenFolder(library, s.folder_id)).map((s) => s.id);
    if (inHiddenFolder.length > 0) await bulk(qc, inHiddenFolder, { op: "move", folder_id: null });
    await refreshReading(qc);
  } catch (err) {
    toastError(err);
    return false;
  }
  const one = subs.length === 1 ? subs[0]?.title : undefined;
  toast({
    title: hidden
      ? one !== undefined
        ? t("hidden.feed_hidden", { name: one })
        : t("hidden.feeds_hidden", { n: subs.length })
      : one !== undefined
        ? t("hidden.feed_shown", { name: one })
        : t("hidden.feeds_shown", { n: subs.length }),
  });
  return true;
}

/**
 * Hides a folder (and everything inside it), or shows it again; a folder
 * inside a hidden folder moves to the top level to show.
 */
export async function setFolderHidden(
  qc: QueryClient,
  library: Library | undefined,
  folder: Folder,
  hidden: boolean,
): Promise<boolean> {
  const out = !hidden && library !== undefined && isHiddenFolder(library, folder.parent_id);
  try {
    await unwrap(
      api.PATCH("/api/v1/folders/{id}", {
        params: { path: { id: folder.id } },
        body: { hidden, ...(out && { parent_id: null }) },
      }),
    );
    if (library) {
      // Its feeds leave the lists of the other side (one hidden on its own stays hidden).
      const inside = folderSubtree(library, folder.id);
      const feeds = library.subscriptions
        .filter((s) => s.folder_id != null && inside.has(s.folder_id) && (hidden || !s.hidden))
        .map((s) => s.feed_id);
      dropFeedsFromLists(qc, new Set(feeds), (f) => !!f.hidden !== hidden);
    }
    await refreshReading(qc);
  } catch (err) {
    toastError(err);
    return false;
  }
  toast({
    title: hidden
      ? t("hidden.folder_hidden", { name: folder.name })
      : t("hidden.folder_shown", { name: folder.name }),
  });
  return true;
}

/** Fetches a folder's feeds (or every feed) now; toasts how many were queued. */
export async function refreshFeeds(folderId?: number): Promise<void> {
  try {
    const { queued } = await unwrap(
      api.POST("/api/v1/refresh", { body: folderId === undefined ? {} : { folder_id: folderId } }),
    );
    toast({ title: queued > 0 ? t("refresh.queued", { n: queued }) : t("refresh.up_to_date") });
  } catch (err) {
    toastError(err);
  }
}

/**
 * Refresh for the list on screen (`r`, the list's refresh button): its
 * feed, its folder (with subfolders), or every feed elsewhere.
 */
export async function refreshScope(
  qc: QueryClient,
  scope: { kind: string; feedId?: number; folderId?: number },
  library: Library | undefined,
): Promise<void> {
  if (scope.kind === "feed") {
    const sub = library?.subscriptions.find((s) => s.feed_id === scope.feedId);
    if (sub) await refreshSubscription(sub.id);
  } else if (scope.kind === "folder") {
    await refreshFeeds(scope.folderId);
  } else {
    await refreshFeeds();
  }
  // New entries arrive live; counts and errors may have changed too. The
  // person asked: the list on screen loads again from the top.
  await refreshReading(qc, { fromTop: true });
}

/** Fetches one subscription's feed now. */
export async function refreshSubscription(id: number): Promise<void> {
  try {
    await unwrap(api.POST("/api/v1/subscriptions/{id}/refresh", { params: { path: { id } } }));
    toast({ title: t("refresh.queued", { n: 1 }) });
  } catch (err) {
    toastError(err);
  }
}

/** Feeds whose re-fetch result we're waiting for, and when each gives up. */
const refetching = new Map<number, ReturnType<typeof setTimeout>>();

/** What a finished re-fetch says (legacy state.rs:1803-1823). */
export function refetchMessage(e: Pick<FeedRefreshed, "new_entries" | "error">): string {
  if (e.error) return t("refetch.failed", { error: e.error });
  const n = e.new_entries ?? 0;
  if (n === 0) return t("refetch.up_to_date");
  return n === 1 ? t("refetch.new_one") : t("refetch.new_many", { n });
}

/**
 * Fetches a feed again ignoring HTTP caches, and toasts the result when
 * the server reports it ("3 new entries", "up to date", or the error).
 */
export async function refetchSubscription(
  sub: Pick<Subscription, "id" | "feed_id" | "title">,
): Promise<void> {
  try {
    await unwrap(
      api.POST("/api/v1/subscriptions/{id}/refresh", {
        params: { path: { id: sub.id }, query: { force: true } },
      }),
    );
  } catch (err) {
    toastError(err);
    return;
  }
  toast({ title: t("refetch.started", { name: sub.title }) });
  clearTimeout(refetching.get(sub.feed_id));
  // No answer within two minutes (no live stream): stop waiting.
  refetching.set(
    sub.feed_id,
    setTimeout(() => refetching.delete(sub.feed_id), 120_000),
  );
}

onFeedRefreshed((e) => {
  const timer = refetching.get(e.feed_id);
  if (timer === undefined) return;
  clearTimeout(timer);
  refetching.delete(e.feed_id);
  toast({ title: refetchMessage(e), error: !!e.error });
});
