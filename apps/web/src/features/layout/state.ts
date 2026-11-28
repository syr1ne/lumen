// What the reader shows, derived from the URL: the scope (all, a category,
// a feed, a folder, starred, read later, history; or the same within the
// hidden feeds) from the path and the open entry from `?entry=`. Keeping it
// in the URL makes back/forward and links work. The tab strip's active tab
// follows the scope: a feed or folder chosen in the sidebar shows its
// category's tab.

import { useLocation, useNavigate, useParams, useSearchParams } from "@solidjs/router";
import { createEffect, createMemo, createSignal } from "solid-js";
import type { Library } from "../../api/client";
import type { MarkReadScope, TimelineFilter } from "../../api/queries";
import { useFullLibrary } from "../../api/queries";
import { t } from "../../i18n";
import { type SortOrder, sortOrder, unreadOnly } from "../../lib/prefs";
import { scopeFolderSetting } from "../library/tree";
import { CATEGORY, CATEGORY_KEYS, isWideCategory, type Tab } from "./categories";

export type Scope =
  | { kind: "all" }
  | { kind: "starred" }
  | { kind: "later" }
  | { kind: "history" }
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
      return "/starred";
    case "later":
      return "/later";
    case "history":
      return "/history";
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

function scopeFilter(s: Scope, unread: boolean, oldest: boolean): TimelineFilter {
  const order = oldest ? { order: "oldest" as const } : {};
  const hidden = isHiddenScope(s) ? { hidden: true } : {};
  switch (s.kind) {
    case "all":
      return { unread, ...order };
    case "hidden":
      return { unread, ...order, hidden: true };
    case "starred":
      return { starred: true };
    case "later":
      return { readLater: true };
    case "history":
      return { history: true };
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
 * counts agree.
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
  return scopeView(s, library) === CATEGORY.pictures ? { ...base, pictures: true } : base;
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

export function scopeTitle(s: Scope, library: Library | undefined): string {
  switch (s.kind) {
    case "all":
      return t("nav.all");
    case "hidden":
      return t("hidden.tab");
    case "starred":
      return t("nav.starred");
    case "later":
      return t("nav.read_later");
    case "history":
      return t("nav.history");
    case "feed":
      return library?.subscriptions.find((x) => x.feed_id === s.feedId)?.title ?? t("nav.feed");
    case "folder":
      return library?.folders.find((x) => x.id === s.folderId)?.name ?? t("nav.folder");
    case "view":
      return t(CATEGORY_KEYS[s.view] ?? "category.articles");
  }
}

/**
 * Which category's layout a timeline uses: the category itself, a feed's
 * or a folder's category (a hidden Pictures feed shows as pictures too).
 */
export function scopeView(s: Scope, library: Library | undefined): number {
  if (s.kind === "view") return s.view;
  if (s.kind === "feed")
    return library?.subscriptions.find((x) => x.feed_id === s.feedId)?.view_type ?? CATEGORY.articles;
  if (s.kind === "folder")
    return library?.folders.find((x) => x.id === s.folderId)?.category ?? CATEGORY.articles;
  return CATEGORY.articles;
}

/** Social, Pictures and Videos lists fill the area beside the sidebar (no reader column). */
export function isWideScope(s: Scope, library: Library | undefined): boolean {
  return (
    (s.kind === "view" || s.kind === "feed" || s.kind === "folder") && isWideCategory(scopeView(s, library))
  );
}

/**
 * The tab a scope belongs to: All, a category (a feed's or folder's own),
 * or Hidden. Undefined for lists that aren't in a tab (starred, read later,
 * history, highlights): the tab stays as it was.
 */
export function tabOf(s: Scope, library: Library | undefined): Tab | undefined {
  if (isHiddenScope(s)) return "hidden";
  switch (s.kind) {
    case "all":
      return "all";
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

/** The entry order a list uses: its folder's (Edit folder), else the account's. */
export function effectiveOrder(s: Scope, library: Library | undefined): SortOrder {
  const folder = scopeFolderSetting(library, s, "entry_order");
  return folder === "oldest" || folder === "newest" ? folder : sortOrder();
}

/** The tab shown last (kept while a list outside the tabs is open). */
const [lastTab, setLastTab] = createSignal<Tab>("all");

/** The strip's active tab (new folders go into its category). */
export const currentTab = lastTab;

/** Parses the reader's path into a scope. */
export function parseScope(
  pathname: string,
  params: { feedId?: string | undefined; folderId?: string | undefined; view?: string | undefined },
): Scope {
  const hidden = pathname.startsWith("/hidden") ? ({ hidden: true } as const) : {};
  if (params.feedId) return { kind: "feed", feedId: Number(params.feedId), ...hidden };
  if (params.folderId) return { kind: "folder", folderId: Number(params.folderId), ...hidden };
  if (params.view !== undefined) {
    const view = Number(params.view);
    if (Number.isInteger(view) && view >= 0 && view <= 5) return { kind: "view", view, ...hidden };
  }
  if (pathname === "/hidden") return { kind: "hidden" };
  if (pathname === "/starred") return { kind: "starred" };
  if (pathname === "/later") return { kind: "later" };
  if (pathname === "/history") return { kind: "history" };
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
  const ownTab = createMemo(() => tabOf(scope(), library.data));
  createEffect(() => {
    const own = ownTab();
    if (own !== undefined) setLastTab(own);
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
  };
}

export type ReaderState = ReturnType<typeof useReaderState>;
