// What the reader shows, derived from the URL: the scope (all, a category,
// a feed, a folder; starred, read later, history or highlights, on
// Everything or within a category; or the same within the hidden feeds)
// from the path and the open entry from `?entry=`. Keeping it in the URL
// makes back/forward and links work. The tab strip's active tab follows the
// scope: a feed or folder chosen in the sidebar shows its category's tab
// (or stays on Everything when chosen there), a collection keeps the
// category it narrows, and a tab chosen in the strip says so in the
// history state, so it opens even on a feed it was left on (ADR 0021).

import { useLocation, useNavigate, useParams, useSearchParams } from "@solidjs/router";
import { createEffect, createMemo, createSignal, untrack } from "solid-js";
import type { Library } from "../../api/client";
import type { MarkReadScope, TimelineFilter } from "../../api/queries";
import { useFullLibrary } from "../../api/queries";
import { t } from "../../i18n";
import { type SortOrder, showShorts, sortOrder, unreadOnly } from "../../lib/prefs";
import { scopeFolderSetting } from "../library/tree";
import {
  CATEGORY,
  CATEGORY_KEYS,
  type Collection,
  isWideCategory,
  showsAsList,
  type Tab,
} from "./categories";
import { isTab, rememberSpot, savedTab, saveTab } from "./memory";

export type Scope =
  | { kind: "all" }
  /**
   * A sidebar collection, on Everything (`/starred`), narrowed to one
   * category (`/view/0/starred`), or of the hidden feeds (`/hidden/starred`,
   * the Hidden tab's).
   */
  | { kind: Collection; view?: number; hidden?: true }
  /** Every hidden feed (the Hidden tab). */
  | { kind: "hidden" }
  | { kind: "feed"; feedId: number; hidden?: true }
  | { kind: "folder"; folderId: number; hidden?: true }
  | { kind: "view"; view: number; hidden?: true };

/** Whether a scope shows hidden feeds (the Hidden tab and what it opens). */
export function isHiddenScope(s: Scope): boolean {
  return s.kind === "hidden" || ("hidden" in s && s.hidden === true);
}

export function scopePath(s: Scope): string {
  const prefix = isHiddenScope(s) ? "/hidden" : "";
  switch (s.kind) {
    case "all":
      return "/";
    case "hidden":
      return "/hidden";
    case "starred":
    case "later":
    case "history":
    case "highlights":
      if (s.hidden) return `/hidden/${s.kind}`;
      return s.view === undefined ? `/${s.kind}` : `/view/${s.view}/${s.kind}`;
    case "feed":
      return `${prefix}/feed/${s.feedId}`;
    case "folder":
      return `${prefix}/folder/${s.folderId}`;
    case "view":
      return `${prefix}/view/${s.view}`;
  }
}

/** Collections (starred, read later, history) have no unread filter, sort or mark-all. */
export function isCollection(s: Scope): boolean {
  return s.kind === "starred" || s.kind === "later" || s.kind === "history";
}

/** The sidebar collection a scope shows (highlights too), if any. */
export function collectionOf(s: Scope): Collection | undefined {
  return isCollection(s) || s.kind === "highlights" ? (s.kind as Collection) : undefined;
}

/** A collection's category, sent with it (none on Everything). */
const inView = (view: number | undefined) => (view === undefined ? {} : { view });

function scopeFilter(s: Scope, unread: boolean, oldest: boolean): TimelineFilter {
  const order = oldest ? { order: "oldest" as const } : {};
  const hidden = isHiddenScope(s) ? { hidden: true } : {};
  switch (s.kind) {
    case "all":
      return { unread, ...order };
    case "hidden":
      return { unread, ...order, hidden: true };
    case "starred":
      return { starred: true, ...inView(s.view), ...hidden };
    case "later":
      return { readLater: true, ...inView(s.view), ...hidden };
    case "history":
      return { history: true, ...inView(s.view), ...hidden };
    // Not a timeline: the Highlights view asks for its own list.
    case "highlights":
      return {};
    case "feed":
      return { feedId: s.feedId, unread, ...order, ...hidden };
    case "folder":
      return { folderId: s.folderId, unread, ...order, ...hidden };
    case "view":
      return { view: s.view, unread, ...order, ...hidden };
  }
}

/**
 * What a list asks the server for. A search narrows the list on screen (ADR
 * 0013): unread-only doesn't apply to results, which keep newest first
 * (legacy hid the sort while searching). The Pictures layout lists only
 * entries it can draw; the server filters, so pages stay full and the
 * counts agree. So does the Videos grid (not its list): entries with a
 * video or a GIF, and Shorts only when asked for (lu-21i).
 */
export function listFilter(
  s: Scope,
  library: Library | undefined,
  q: string,
  unread: boolean,
): TimelineFilter {
  const base = q
    ? { ...scopeFilter(s, false, false), q }
    : scopeFilter(s, unread, effectiveOrder(s, library) === "oldest");
  const view = scopeView(s, library);
  if (view === CATEGORY.pictures) return { ...base, pictures: true };
  if (view === CATEGORY.videos && !showsAsList(view))
    return { ...base, videos: true, ...(!showShorts() && { noShorts: true }) };
  // Only Social cards show the whole post; other lists leave it out (it's
  // most of a list's weight). Keyed on the category, not the layout toggle,
  // so switching Social to a list and back doesn't refetch it.
  return view === CATEGORY.social ? { ...base, inline: true } : base;
}

export function scopeMarkRead(s: Scope): MarkReadScope | undefined {
  const hidden = isHiddenScope(s) ? { hidden_feeds: true } : {};
  switch (s.kind) {
    case "all":
      return { scope: "all" };
    case "hidden":
      return { scope: "all", hidden_feeds: true };
    case "feed":
      return { scope: "feed", id: s.feedId, ...hidden };
    case "folder":
      return { scope: "folder", id: s.folderId, ...hidden };
    case "view":
      return { scope: "view", id: s.view, ...hidden };
    default:
      return undefined;
  }
}

const COLLECTION_KEYS = {
  starred: "nav.starred",
  later: "nav.read_later",
  history: "nav.history",
  highlights: "nav.highlights",
} as const;

export function scopeTitle(s: Scope, library: Library | undefined): string {
  switch (s.kind) {
    case "all":
      return t("nav.everything");
    case "hidden":
      return t("hidden.tab");
    case "starred":
    case "later":
    case "history":
    case "highlights": {
      const collection = t(COLLECTION_KEYS[s.kind]);
      if (s.hidden) return t("nav.in_category", { collection, category: t("hidden.tab") });
      if (s.view === undefined) return collection;
      return t("nav.in_category", { collection, category: t(CATEGORY_KEYS[s.view] ?? "category.articles") });
    }
    case "feed":
      return library?.subscriptions.find((x) => x.feed_id === s.feedId)?.title ?? t("nav.feed");
    case "folder":
      return library?.folders.find((x) => x.id === s.folderId)?.name ?? t("nav.folder");
    case "view":
      return t(CATEGORY_KEYS[s.view] ?? "category.articles");
  }
}

/**
 * Which category's layout a timeline uses: the category itself (also the
 * one a collection is narrowed to), a feed's or a folder's category (a
 * hidden Pictures feed shows as pictures too).
 */
export function scopeView(s: Scope, library: Library | undefined): number {
  if (s.kind === "view") return s.view;
  if (collectionOf(s) && "view" in s && s.view !== undefined) return s.view;
  if (s.kind === "feed")
    return library?.subscriptions.find((x) => x.feed_id === s.feedId)?.view_type ?? CATEGORY.articles;
  if (s.kind === "folder")
    return library?.folders.find((x) => x.id === s.folderId)?.category ?? CATEGORY.articles;
  return CATEGORY.articles;
}

/**
 * Social, Pictures and Videos lists fill the area beside the sidebar (no
 * reader column), and so do their starred, read later and history lists.
 */
export function isWideScope(s: Scope, library: Library | undefined): boolean {
  const ofCategory =
    s.kind === "view" ||
    s.kind === "feed" ||
    s.kind === "folder" ||
    (isCollection(s) && "view" in s && s.view !== undefined);
  return ofCategory && isWideCategory(scopeView(s, library));
}

/**
 * The tab a scope belongs to: Everything, a category (the one a collection
 * is narrowed to), or Hidden. A feed or folder keeps the tab it was chosen
 * on (`current`) when that tab holds it: Everything holds them all, a
 * category tab its own (ADR 0021); else it shows its category's tab. A tab
 * chosen in the strip is passed as `current` (`tabFromState`), so a
 * category tab opening the feed it was left on shows that category, even
 * from Everything. Undefined while a feed or folder isn't in the library
 * yet: the tab stays as it was.
 */
export function tabOf(s: Scope, library: Library | undefined, current?: Tab): Tab | undefined {
  if (isHiddenScope(s)) return "hidden";
  if ((s.kind === "feed" || s.kind === "folder") && current === "all") return "all";
  switch (s.kind) {
    case "all":
      return "all";
    case "starred":
    case "later":
    case "history":
    case "highlights":
      return s.view ?? "all";
    case "view":
      return s.view;
    case "feed":
      return library?.subscriptions.find((x) => x.feed_id === s.feedId)?.view_type;
    case "folder":
      return library?.folders.find((x) => x.id === s.folderId)?.category;
    default:
      return undefined;
  }
}

/** The tab a history entry was opened from in the strip (`{ tab }`), if any. */
export function tabFromState(state: unknown): Tab | undefined {
  if (typeof state !== "object" || state === null) return undefined;
  const tab = (state as { tab?: unknown }).tab;
  return isTab(tab) ? tab : undefined;
}

/**
 * How choosing `tab` in the strip (or by its key) goes to `path`, from
 * `here` (the open tab, the path, and the path with its query). Another tab
 * says which it is in the history state, so the reader shows it: on
 * Everything, Articles may lead to the very feed already open (the one it
 * was left on), and only the tab changes (in place: Back still leaves the
 * list). The open tab again: nothing when it's already there, else plainly,
 * as a sidebar link (to its All, or closing the open entry).
 */
export function tabNavigation(
  tab: Tab,
  path: string,
  here: { tab: Tab; pathname: string; url: string },
): { path: string; options: { state?: { tab: Tab }; replace?: boolean } } | undefined {
  if (tab !== here.tab) {
    return { path, options: { state: { tab }, ...(path === here.pathname && { replace: true }) } };
  }
  return path === here.url ? undefined : { path, options: {} };
}

/** The entry order a list uses: its folder's (Edit folder), else the account's. */
export function effectiveOrder(s: Scope, library: Library | undefined): SortOrder {
  const folder = scopeFolderSetting(library, s, "entry_order");
  return folder === "oldest" || folder === "newest" ? folder : sortOrder();
}

/**
 * The tab shown last (kept while a feed or folder isn't known yet); at start
 * the one this browser tab was on, so a reload stays there (memory.ts).
 */
const [lastTab, setLastTab] = createSignal<Tab>(savedTab() ?? "all");

/** The strip's active tab (new folders go into its category). */
export const currentTab = lastTab;

/** A path's collection: `/starred` or `/view/0/starred`. */
const COLLECTION_PATH = /^(?:\/view\/\d+)?\/(starred|later|history|highlights)$/;
/** The Hidden tab's collections: `/hidden/starred` (no category within it). */
const HIDDEN_COLLECTION_PATH = /^\/hidden\/(starred|later|history|highlights)$/;

/** Parses the reader's path into a scope. */
/** Every path the reader (sidebar, list, article) shows: the router's (App.tsx). */
export const READER_PATHS = [
  "/",
  "/feed/:feedId",
  "/folder/:folderId",
  "/view/:view",
  "/hidden",
  "/hidden/feed/:feedId",
  "/hidden/folder/:folderId",
  "/hidden/view/:view",
  // The Hidden tab's collections: its starred, read later… (ADR 0021).
  "/hidden/starred",
  "/hidden/later",
  "/hidden/history",
  "/hidden/highlights",
  // A sidebar collection within a category (ADR 0021).
  "/view/:view/starred",
  "/view/:view/later",
  "/view/:view/history",
  "/view/:view/highlights",
  "/starred",
  "/later",
  "/history",
  "/highlights",
];

/**
 * The scope a reader path opens (as the router would match it), or
 * `undefined` for any other path.
 */
export function scopeForPath(pathname: string): Scope | undefined {
  const parts = pathname.split("/").filter(Boolean);
  for (const pattern of READER_PATHS) {
    const want = pattern.split("/").filter(Boolean);
    if (want.length !== parts.length) continue;
    const params: Record<string, string> = {};
    const fits = want.every((w, i) => {
      const part = parts[i] ?? "";
      if (w.startsWith(":")) params[w.slice(1)] = decodeURIComponent(part);
      return w.startsWith(":") || w === part;
    });
    if (fits) return parseScope(pathname, params);
  }
  return undefined;
}

export function parseScope(
  pathname: string,
  params: { feedId?: string | undefined; folderId?: string | undefined; view?: string | undefined },
): Scope {
  const hidden = pathname.startsWith("/hidden") ? ({ hidden: true } as const) : {};
  if (params.feedId) return { kind: "feed", feedId: Number(params.feedId), ...hidden };
  if (params.folderId) return { kind: "folder", folderId: Number(params.folderId), ...hidden };
  const hiddenCollection = HIDDEN_COLLECTION_PATH.exec(pathname)?.[1] as Collection | undefined;
  if (hiddenCollection) return { kind: hiddenCollection, hidden: true };
  const collection = COLLECTION_PATH.exec(pathname)?.[1] as Collection | undefined;
  if (params.view !== undefined) {
    const view = Number(params.view);
    if (Number.isInteger(view) && view >= 0 && view <= 5) {
      if (collection && !("hidden" in hidden)) return { kind: collection, view };
      return { kind: "view", view, ...hidden };
    }
  }
  if (pathname === "/hidden") return { kind: "hidden" };
  if (collection && !pathname.startsWith("/view/")) return { kind: collection };
  return { kind: "all" };
}

export function useReaderState() {
  const params = useParams<{
    feedId?: string;
    folderId?: string;
    view?: string;
  }>();
  const location = useLocation();
  const navigate = useNavigate();
  const [search, setSearch] = useSearchParams<{ entry?: string; q?: string }>();
  // Hidden feeds' lists look up their feed or folder too.
  const library = useFullLibrary();

  const scope = createMemo<Scope>(
    () => parseScope(location.pathname, params),
    { kind: "all" },
    { equals: (a, b) => JSON.stringify(a) === JSON.stringify(b) },
  );
  // The tab it was chosen on: the strip's tab that opened it (followed: it
  // may change the tab and not the path), else the one open (read, not
  // followed: choosing in the sidebar changes the scope anyway).
  const ownTab = createMemo(() =>
    tabOf(scope(), library.data, tabFromState(location.state) ?? untrack(lastTab)),
  );
  createEffect(() => {
    const own = ownTab();
    if (own === undefined) return;
    setLastTab(own);
    saveTab(own);
    // What the tab is left on (memory.ts): a feed or folder chosen in it,
    // or its All; the collections change nothing, Everything keeps nothing.
    // (Followed too: another feed of the same tab is a change.)
    const s = scope();
    if (s.kind === "feed") rememberSpot(own, { kind: "feed", id: s.feedId });
    else if (s.kind === "folder") rememberSpot(own, { kind: "folder", id: s.folderId });
    else if (s.kind === "view" || s.kind === "hidden") rememberSpot(own, undefined);
  });
  /** The strip's active tab, which also decides what the sidebar lists. */
  const tab = createMemo<Tab>(() => ownTab() ?? lastTab());
  const query = () => (search.q ?? "").trim();
  const filter = createMemo(() => listFilter(scope(), library.data, query(), unreadOnly()), undefined, {
    equals: (a, b) => JSON.stringify(a) === JSON.stringify(b),
  });
  const selectedId = () => {
    const raw = search.entry;
    const n = raw ? Number(raw) : Number.NaN;
    return Number.isFinite(n) ? n : undefined;
  };
  return {
    scope,
    tab,
    filter,
    selectedId,
    query,
    setQuery: (q: string) => setSearch({ q: q.trim() || undefined, entry: undefined }, { replace: true }),
    // Opening and closing entries replaces the history step (legacy
    // router.rs:182-190): twenty presses of `j` are one Back, which leaves
    // the list. Changing lists pushes a step.
    open: (id: number) => setSearch({ entry: String(id) }, { replace: true }),
    close: () => setSearch({ entry: undefined }, { replace: true }),
    go: (s: Scope) => navigate(scopePath(s)),
    /** Opens `tab` of the strip at `path` (memory.ts `tabTarget`), as its cell does. */
    goTab: (to: Tab, path: string) => {
      const step = tabNavigation(to, path, {
        tab: tab(),
        pathname: location.pathname,
        url: location.pathname + location.search,
      });
      if (step) navigate(step.path, step.options);
    },
  };
}

export type ReaderState = ReturnType<typeof useReaderState>;
