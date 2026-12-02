// Server state, only through TanStack Query. Query keys live here so
// invalidation (live events, mutations) stays in one place.

import {
  createQuery,
  hashKey,
  type InfiniteData,
  infiniteQueryOptions,
  type Query,
  type QueryClient,
} from "@tanstack/solid-query";
import { toast } from "../components/Toasts";
import { hiddenUnlocked, noteHiddenLocked } from "../features/hidden/lock";
import { CATEGORY } from "../features/layout/categories";
import { visibleLibrary } from "../features/library/tree";
import { thumbnailOf } from "../features/media/media";
import { t } from "../i18n";
import { queueStateChange, stateChangesSent } from "../lib/offline/sync";
import { ApiError, api, type Entry, type EntryPage, type EntrySummary, type Library, unwrap } from "./client";

/** What the timeline shows. All fields optional; empty means everything. */
export interface TimelineFilter {
  feedId?: number;
  folderId?: number;
  view?: number;
  unread?: boolean;
  starred?: boolean;
  readLater?: boolean;
  /** Search words: narrows the list (the list's unread toggle doesn't apply). */
  q?: string;
  /** Oldest first (the default is newest first). */
  order?: "oldest";
  /** Entries you have read, most recently read first. */
  history?: boolean;
  /** Only hidden feeds' entries (the Hidden tab; needs them unlocked). */
  hidden?: boolean;
  /** Only entries with a picture to show (the Pictures layout). */
  pictures?: boolean;
  /** Only entries with a video or a GIF (the Videos grid). */
  videos?: boolean;
  /** Without YouTube Shorts. */
  noShorts?: boolean;
  /** With each Social post's whole text (`inline_html`; the Social layout). */
  inline?: boolean;
}

export const keys = {
  meta: ["meta"] as const,
  session: ["session"] as const,
  library: ["library"] as const,
  entries: (f: TimelineFilter) => ["entries", f] as const,
  allEntries: ["entries"] as const,
  entry: (id: number) => ["entry", id] as const,
  allEntryDetails: ["entry"] as const,
  sessions: ["sessions"] as const,
  serverSettings: ["admin", "settings"] as const,
  rules: ["rules"] as const,
  invites: ["admin", "invites"] as const,
  transcript: (entryId: number) => ["transcript", entryId] as const,
  /** The desktop shell's own state (not the server's). */
  desktop: ["desktop"] as const,
};

const PAGE_SIZE = 50;

const fetchMeta = () => unwrap(api.GET("/api/v1/meta"));

export const fetchRules = () => unwrap(api.GET("/api/v1/rules"));

export const fetchSession = () => unwrap(api.GET("/api/v1/auth/session"));

/**
 * Titles people saw for feeds they just followed (the add-feed preview, the
 * starter feeds), shown until the feed's first fetch names it. Without them
 * the sidebar shows the feed's address for a moment (bug lu-chd).
 */
const provisionalTitles = new Map<number, string>();

export function rememberFeedTitle(feedId: number, title: string | null | undefined): void {
  const clean = title?.trim();
  if (clean) provisionalTitles.set(feedId, clean);
}

/** The library with provisional titles in place of bare addresses. */
export function withProvisionalTitles(library: Library): Library {
  if (provisionalTitles.size === 0) return library;
  return {
    ...library,
    subscriptions: library.subscriptions.map((s) => {
      const title = provisionalTitles.get(s.feed_id);
      if (title === undefined) return s;
      // Named now (by its first fetch, or by the person): done.
      if (s.title !== s.url) {
        provisionalTitles.delete(s.feed_id);
        return s;
      }
      return { ...s, title };
    }),
  };
}

/**
 * The library; while hidden feeds are unlocked, with them (each says
 * `hidden`). The server leaves them out otherwise.
 *
 * An answer is for the lock state it was asked under. A page that starts
 * on an unlocked session asks for the library before it knows (locked,
 * so without hidden feeds), then learns it's unlocked and invalidates the
 * library; but a query that has no data yet doesn't start over, it keeps
 * the fetch under way. So when the state changed while it loaded, this
 * asks again (lu-7tx: the Hidden tab, reloaded, said "Nothing is hidden").
 */
export async function fetchLibrary(): Promise<Library> {
  let [library, asked] = await fetchLibraryOnce();
  for (let again = 0; again < 3 && asked !== hiddenUnlocked(); again++) {
    [library, asked] = await fetchLibraryOnce();
  }
  return withProvisionalTitles(library);
}

/** The library as hidden feeds are now (locked or not), and whether it has them. */
async function fetchLibraryOnce(): Promise<[Library, boolean]> {
  const include = hiddenUnlocked();
  try {
    const library = await unwrap(
      api.GET("/api/v1/library", { params: { query: include ? { include_hidden: true } : {} } }),
    );
    return [library, include];
  } catch (e) {
    // Locked on the server meanwhile (idle, another tab): load without them.
    if (include && isHiddenLocked(e)) {
      noteHiddenLocked();
      return [await unwrap(api.GET("/api/v1/library")), false];
    }
    throw e;
  }
}

/** The server refused because hidden feeds are locked for this session. */
export function isHiddenLocked(e: unknown): boolean {
  return e instanceof ApiError && e.status === 403 && e.code === "hidden_locked";
}

// Shared queries: one definition, so every user gets the same options.

/** The server's public description; it rarely changes. */
export const useMeta = () =>
  createQuery(() => ({ queryKey: keys.meta, queryFn: fetchMeta, staleTime: 300_000 }));
/**
 * The library without hidden feeds and folders: what every list, picker
 * and count uses (hidden feeds appear only in the Hidden tab).
 */
export const useLibrary = () =>
  createQuery(() => ({ queryKey: keys.library, queryFn: fetchLibrary, select: visibleLibrary }));
/** The whole library, hidden feeds included while they are unlocked (the Hidden tab). */
export const useFullLibrary = () => createQuery(() => ({ queryKey: keys.library, queryFn: fetchLibrary }));

export async function fetchEntries(f: TimelineFilter, cursor: string | undefined): Promise<EntryPage> {
  try {
    return await fetchEntryPage(f, cursor);
  } catch (e) {
    if (f.hidden && isHiddenLocked(e)) noteHiddenLocked();
    throw e;
  }
}

async function fetchEntryPage(f: TimelineFilter, cursor: string | undefined): Promise<EntryPage> {
  // A list's first page reflects what this device just changed (a star,
  // then Starred): the change is saved on the device and sent a moment
  // later, so wait for that send rather than racing it.
  if (cursor === undefined) await stateChangesSent();
  return unwrap(
    api.GET("/api/v1/entries", {
      params: {
        query: {
          ...(f.feedId !== undefined && { feed_id: f.feedId }),
          ...(f.folderId !== undefined && { folder_id: f.folderId }),
          ...(f.view !== undefined && { view: f.view }),
          unread: f.unread ?? false,
          starred: f.starred ?? false,
          read_later: f.readLater ?? false,
          ...(f.q && { q: f.q }),
          ...(f.order && { order: f.order }),
          ...(f.history && { history: true }),
          ...(f.hidden && { hidden_feeds: true }),
          ...(f.pictures && { with_pictures: true }),
          ...(f.videos && { with_videos: true }),
          ...(f.noShorts && { no_shorts: true }),
          ...(f.inline && { inline_html: true }),
          ...(cursor !== undefined && { cursor }),
          limit: PAGE_SIZE,
        },
      },
    }),
  );
}

export const fetchEntry = (id: number) =>
  unwrap(api.GET("/api/v1/entries/{id}", { params: { path: { id } } }));

/**
 * A list of entries, page by page: what the timeline shows and what a
 * prefetch (features/layout/prefetch.ts) fills in ahead of a click. One
 * definition, so both use the same key and the same pages.
 *
 * Any refetch (opening a stale list again, a prefetch, an invalidation,
 * Refresh) asks for the first page only and keeps just that one (`pages`;
 * the query keeps the options last given, and query-core reads it on every
 * refetch). By default an infinite query refetches every loaded page, one
 * request after another: 40 for a list scrolled through 40 pages (lu-luh).
 * The pages below load again on the way down. So the list on screen isn't
 * refetched under someone reading further down (`refreshLists`).
 */
export const entriesQuery = (f: TimelineFilter) =>
  Object.assign(
    infiniteQueryOptions({
      queryKey: keys.entries(f),
      queryFn: ({ pageParam }) => fetchEntries(f, pageParam),
      initialPageParam: undefined as string | undefined,
      getNextPageParam: (last: EntryPage) => last.next_cursor ?? undefined,
    }),
    { pages: 1 },
  );

/**
 * What a list showed when its first page loaded, for "Mark all read" and
 * the "N new" button: the server's mark on that page (`stored_up_to`), which
 * follows the order refreshes commit in, and the time it loaded (this
 * device's clock), for servers without marks. It lives on page 1, so it
 * survives state patches and later pages, and changes only when page 1 is
 * fetched again.
 */
export interface ListMark {
  storedUpTo?: number;
  loadedAt: number;
}

export function listMark(data: InfiniteData<EntryPage> | undefined, loadedAt: number): ListMark {
  const storedUpTo = data?.pages[0]?.stored_up_to;
  return storedUpTo == null ? { loadedAt } : { storedUpTo, loadedAt };
}

/** The mark-read bound for a list's mark: its server mark, else when it loaded. */
export function markBound(mark: ListMark): MarkReadBounds {
  return mark.storedUpTo !== undefined
    ? { stored_up_to: mark.storedUpTo }
    : { until: new Date(mark.loadedAt).toISOString() };
}

/** One entry with its text: the reader, quick look and prefetches. */
export const entryQuery = (id: number) => ({ queryKey: keys.entry(id), queryFn: () => fetchEntry(id) });

/** Read / starred / read-later flags to set; missing ones stay as they are. */
interface StatePatch {
  read?: boolean;
  starred?: boolean;
  read_later?: boolean;
  hidden?: boolean;
}

function applyPatch<T extends EntrySummary>(e: T, patch: StatePatch, now: string): T {
  const next = { ...e };
  if (patch.read !== undefined) next.read_at = patch.read ? (e.read_at ?? now) : null;
  if (patch.starred !== undefined) next.starred_at = patch.starred ? (e.starred_at ?? now) : null;
  if (patch.read_later !== undefined) next.read_later_at = patch.read_later ? (e.read_later_at ?? now) : null;
  return next;
}

/**
 * Writes a list changed in place, nothing fetched: it keeps when it was
 * fetched (`updatedAt`) and stays out of date if it was. setQueryData counts
 * as a fetch and clears an invalidation even with the old time, so a list an
 * `entries_added` marked out of date would open again within staleTime
 * without its new entries.
 */
function writeList(qc: QueryClient, query: Query, data: InfiniteData<EntryPage>): void {
  const invalidated = query.state.isInvalidated;
  qc.setQueryData<InfiniteData<EntryPage>>(query.queryKey, data, { updatedAt: query.state.dataUpdatedAt });
  if (invalidated) query.invalidate();
}

/**
 * Applies a state change to every cached copy of the entries (lists and
 * reader) and adjusts sidebar unread counts, before the server answers.
 */
export function patchEntriesInCache(qc: QueryClient, ids: readonly number[], patch: StatePatch): void {
  const wanted = new Set(ids);
  const now = new Date().toISOString();
  // feed id → change in unread count; a Pictures feed counts only entries
  // with a picture, as the server does.
  const unreadDelta = new Map<number, number>();
  const pictureDelta = new Map<number, number>();
  const seen = new Set<number>();
  const add = (deltas: Map<number, number>, feed: number, n: number) =>
    deltas.set(feed, (deltas.get(feed) ?? 0) + n);
  const track = (before: EntrySummary, after: EntrySummary) => {
    if (seen.has(before.id)) return;
    seen.add(before.id);
    const wasUnread = !before.read_at;
    const isUnread = !after.read_at;
    if (wasUnread !== isUnread) {
      const n = isUnread ? 1 : -1;
      add(unreadDelta, before.feed_id, n);
      if (thumbnailOf(before)) add(pictureDelta, before.feed_id, n);
    }
  };
  for (const id of ids) {
    qc.setQueryData<Entry>(keys.entry(id), (old) => {
      if (!old) return old;
      const next = applyPatch(old, patch, now);
      track(old, next);
      return next;
    });
  }
  // Only pages holding a changed entry are copied: the rest (and lists
  // without any) keep their identity, so nothing downstream recomputes.
  // Lists without one aren't written at all, and those written stay as old
  // and as out of date as they were (writeList).
  for (const query of qc.getQueryCache().findAll({ queryKey: keys.allEntries })) {
    const old = query.state.data as InfiniteData<EntryPage> | undefined;
    if (!old?.pages) continue;
    let changed = false;
    const pages = old.pages.map((page) => {
      if (!page.entries.some((e) => wanted.has(e.id))) return page;
      changed = true;
      return {
        ...page,
        entries: page.entries.map((e) => {
          if (!wanted.has(e.id)) return e;
          const next = applyPatch(e, patch, now);
          track(e, next);
          return next;
        }),
      };
    });
    if (changed) writeList(qc, query, { ...old, pages });
  }
  if (unreadDelta.size > 0) {
    qc.setQueryData<Library>(keys.library, (old) =>
      old
        ? {
            ...old,
            subscriptions: old.subscriptions.map((s) => {
              const delta = (s.view_type === CATEGORY.pictures ? pictureDelta : unreadDelta).get(s.feed_id);
              return delta ? { ...s, unread_count: Math.max(0, s.unread_count + delta) } : s;
            }),
          }
        : old,
    );
  }
}

/** The ids of cached list entries of these feeds (to patch them in place). */
export function cachedEntryIdsOfFeeds(qc: QueryClient, feedIds: ReadonlySet<number>): number[] {
  const ids = new Set<number>();
  for (const query of qc.getQueryCache().findAll({ queryKey: keys.allEntries })) {
    const data = query.state.data as InfiniteData<EntryPage> | undefined;
    for (const page of data?.pages ?? [])
      for (const e of page.entries) if (feedIds.has(e.feed_id)) ids.add(e.id);
  }
  return [...ids];
}

/**
 * Takes these feeds' entries out of the cached lists `inList` picks (all by
 * default): an unsubscribed or hidden feed leaves the list on screen at
 * once, which keeps its other pages and its place (refreshLists).
 */
export function dropFeedsFromLists(
  qc: QueryClient,
  feedIds: ReadonlySet<number>,
  inList: (f: TimelineFilter) => boolean = () => true,
): void {
  if (feedIds.size === 0) return;
  for (const query of qc.getQueryCache().findAll({ queryKey: keys.allEntries })) {
    const filter = query.queryKey[1] as TimelineFilter | undefined;
    const old = query.state.data as InfiniteData<EntryPage> | undefined;
    if (!old?.pages || !filter || !inList(filter)) continue;
    let changed = false;
    const pages = old.pages.map((page) => {
      if (!page.entries.some((e) => feedIds.has(e.feed_id))) return page;
      changed = true;
      return { ...page, entries: page.entries.filter((e) => !feedIds.has(e.feed_id)) };
    });
    if (changed) writeList(qc, query, { ...old, pages });
  }
}

/**
 * Refetches a list from the top: its first page only, dropping the pages
 * scrolled to since (they load again on the way down). A plain refetch of
 * an infinite query fetches every loaded page, one after another.
 */
export function refreshFromTop(qc: QueryClient, queryKey: readonly unknown[]): Promise<void> {
  qc.setQueryData<InfiniteData<EntryPage>>(queryKey, (old) =>
    old && old.pages.length > 1
      ? { pages: old.pages.slice(0, 1), pageParams: old.pageParams.slice(0, 1) }
      : old,
  );
  return qc.refetchQueries({ queryKey, exact: true });
}

export type EntryFlag = "read" | "starred" | "read_later";

/**
 * Flips one flag of an entry (read, starred, read later). Saving for later
 * says so, as legacy did (state.rs:1237-1260): the entry doesn't visibly
 * change in most lists.
 */
export async function toggleEntryFlag(qc: QueryClient, entry: EntrySummary, flag: EntryFlag): Promise<void> {
  const on = flag === "read" ? entry.read_at : flag === "starred" ? entry.starred_at : entry.read_later_at;
  await setEntryState(qc, [entry.id], { [flag]: !on });
  if (flag === "read_later") toast({ title: on ? t("entry.later_removed") : t("entry.later_saved") });
}

/**
 * Entries whose state this page changed lately (id → when). The server
 * echoes each change as `entries_changed`; the cached copies already show
 * it, so the echo needn't fetch the open article's full text again.
 */
const ownChanges = new Map<number, number>();
const OWN_ECHO_MS = 10_000;

function noteOwnChanges(ids: readonly number[], now = Date.now()): void {
  for (const [id, at] of ownChanges) if (now - at > OWN_ECHO_MS) ownChanges.delete(id);
  for (const id of ids) ownChanges.set(id, now);
}

/** Whether `entries_changed` for this entry is most likely this page's own change coming back. */
export function isOwnChange(id: number, now = Date.now()): boolean {
  const at = ownChanges.get(id);
  return at !== undefined && now - at <= OWN_ECHO_MS;
}

export async function setEntryState(
  qc: QueryClient,
  ids: readonly number[],
  patch: StatePatch,
): Promise<void> {
  if (ids.length === 0) return;
  noteOwnChanges(ids);
  patchEntriesInCache(qc, ids, patch);
  // Lists not on screen (visited earlier, or fetched ahead on hover) may
  // gain or lose these entries (Starred, Unread): they are fetched again
  // when they next open. The list on screen keeps its rows.
  void qc.invalidateQueries({ queryKey: keys.allEntries, type: "inactive", refetchType: "none" });
  try {
    // Saved on the device first, then sent (lib/offline/sync.ts): offline,
    // it waits and the change stays on screen.
    // Made while hidden feeds are unlocked: kept if they lock before it is sent.
    const queued = queueStateChange(ids, patch, { unlocked: hiddenUnlocked() });
    if (queued) await queued;
    else await unwrap(api.POST("/api/v1/entries/state", { body: { ids: [...ids], ...patch } }));
  } catch (e) {
    // Put the server's truth back.
    await refreshReading(qc);
    throw e;
  }
}

export type MarkReadScope = (
  | { scope: "all" }
  | { scope: "feed"; id: number }
  | { scope: "folder"; id: number }
  | { scope: "view"; id: number }
) & {
  /** Only hidden feeds' entries (the Hidden tab). */
  hidden_feeds?: boolean;
};

/**
 * Limits on a mark-read: what the list showed (its mark, or for servers
 * without marks the time it loaded; neither means everything up to now, by
 * the server's clock), and an entry above or below which to mark.
 */
interface MarkReadBounds {
  stored_up_to?: number;
  until?: string;
  older_than?: number;
  newer_than?: number;
}

/** Marks a whole scope read, up to now. */
export async function markRead(qc: QueryClient, target: MarkReadScope): Promise<number> {
  return (await markReadIds(qc, target, {})).length;
}

/**
 * Marks a scope read on the server and returns the ids it changed (for
 * undo). The changed entries are updated in place in every list (so the
 * list on screen doesn't move); with `refetch` lists are also marked out of
 * date (refreshLists), otherwise only counts reload.
 */
export async function markReadIds(
  qc: QueryClient,
  target: MarkReadScope,
  bounds: MarkReadBounds,
  refetch = true,
): Promise<number[]> {
  const result = await unwrap(api.POST("/api/v1/entries/mark-read", { body: { ...target, ...bounds } }));
  patchEntriesInCache(qc, result.ids, { read: true });
  await (refetch ? refreshReading(qc) : refreshCounts(qc));
  return result.ids;
}

/** Sets a flag on many entries, 1000 (the server's limit) at a time. */
export async function setEntryStateMany(
  qc: QueryClient,
  ids: readonly number[],
  patch: StatePatch,
): Promise<void> {
  for (let i = 0; i < ids.length; i += 1000) {
    await setEntryState(qc, ids.slice(i, i + 1000), patch);
  }
}

/** Refetches the sidebar's counts (not the lists, which would move). */
export async function refreshCounts(qc: QueryClient): Promise<void> {
  await qc.invalidateQueries({ queryKey: keys.library });
}

/**
 * Refetches lists, open entries and counts. `fromTop` is the person's own
 * Refresh: the list on screen goes back to the top and loads again from
 * there; otherwise it stays where it is (`refreshLists`).
 */
export async function refreshReading(qc: QueryClient, opts: { fromTop?: boolean } = {}): Promise<void> {
  await Promise.all([
    refreshLists(qc, opts.fromTop),
    qc.invalidateQueries({ queryKey: keys.allEntryDetails }),
    qc.invalidateQueries({ queryKey: keys.library }),
  ]);
}

/** The list on screen (the timeline), registered while shown (`showingList`). */
export interface ListOnScreen {
  queryKey: () => readonly unknown[];
  /** Shown from the top: loading page 1 again moves nothing being read. */
  atTop: () => boolean;
  /** Back to the top (before a Refresh reloads it from there). */
  toTop: () => void;
}

const listsOnScreen = new Set<ListOnScreen>();

/** Registers the list on screen; the returned function forgets it. */
export function showingList(list: ListOnScreen): () => void {
  listsOnScreen.add(list);
  return () => {
    listsOnScreen.delete(list);
  };
}

/** Whether refetching this list (its first page only) leaves what is being read in place. */
function refetchesInPlace(query: Query): boolean {
  const shown = [...listsOnScreen].find((l) => hashKey(l.queryKey()) === query.queryHash);
  if (shown) return shown.atTop();
  return ((query.state.data as InfiniteData<EntryPage> | undefined)?.pages.length ?? 0) <= 1;
}

/**
 * Entry lists after a change made elsewhere (marking a feed read in the
 * sidebar, Undo, unsubscribing, a rule run, a feed's settings, a change the
 * server refused): every list is marked out of date, and one not on screen
 * loads its first page when it next opens (entriesQuery's `pages`). A list
 * on screen is refetched only when that moves nothing being read (shown
 * from the top, or one page); otherwise it keeps all its pages and its
 * place (read changes and feeds that left are patched in by the callers)
 * until it is refreshed from the top: Refresh, "N new", or back to the
 * window at the top (lu-luh follow-up). With `fromTop` (Refresh) it goes
 * to the top and loads again from there.
 */
export async function refreshLists(qc: QueryClient, fromTop = false): Promise<void> {
  if (fromTop) for (const list of listsOnScreen) list.toTop();
  await qc.invalidateQueries({ queryKey: keys.allEntries, refetchType: "none" });
  await qc.refetchQueries({
    queryKey: keys.allEntries,
    type: "active",
    predicate: (q) => fromTop || refetchesInPlace(q),
  });
}

/** An episode's transcript (the server fetches and parses it once). */
export const transcriptQuery = (entryId: number) => ({
  queryKey: keys.transcript(entryId),
  queryFn: () => unwrap(api.GET("/api/v1/entries/{id}/transcript", { params: { path: { id: entryId } } })),
  staleTime: Number.POSITIVE_INFINITY,
});
