// What the reader shows, derived from the URL: the scope (all, a feed, a
// folder, starred, read later) from the path and the open entry from
// `?entry=`. Keeping it in the URL makes back/forward and links work.

import { useLocation, useNavigate, useParams, useSearchParams } from "@solidjs/router";
import { createMemo } from "solid-js";
import type { Library, SmartFolder } from "../../api/client";
import type { MarkReadScope, TimelineFilter } from "../../api/queries";
import { useLibrary } from "../../api/queries";
import { t } from "../../i18n";
import { type SortOrder, sortOrder, unreadOnly } from "../../lib/prefs";
import { folderSubtree, scopeFolderSetting } from "../library/tree";

export type Scope =
  | { kind: "all" }
  | { kind: "starred" }
  | { kind: "later" }
  | { kind: "history" }
  | { kind: "feed"; feedId: number }
  | { kind: "folder"; folderId: number }
  | { kind: "view"; view: number }
  | { kind: "smart"; id: number }
  | { kind: "list"; id: number };

/** View numbers (the server's `view_type`). */
export const VIEW = { articles: 0, social: 1, pictures: 2, videos: 3, audio: 4, notifications: 5 } as const;

export const VIEW_KEYS = [
  "view.articles",
  "view.social",
  "view.pictures",
  "view.videos",
  "view.audio",
  "view.notifications",
] as const;

function scopePath(s: Scope): string {
  switch (s.kind) {
    case "all":
      return "/";
    case "starred":
      return "/starred";
    case "later":
      return "/later";
    case "history":
      return "/history";
    case "feed":
      return `/feed/${s.feedId}`;
    case "folder":
      return `/folder/${s.folderId}`;
    case "view":
      return `/view/${s.view}`;
    case "smart":
      return `/smart/${s.id}`;
    case "list":
      return `/list/${s.id}`;
  }
}

/** Collections (starred, read later, history) have no unread filter, sort or mark-all. */
export function isCollection(s: Scope): boolean {
  return s.kind === "starred" || s.kind === "later" || s.kind === "history";
}

function scopeFilter(s: Scope, unread: boolean, oldest: boolean): TimelineFilter {
  const order = oldest ? { order: "oldest" as const } : {};
  switch (s.kind) {
    case "all":
      return { unread, ...order };
    case "starred":
      return { starred: true };
    case "later":
      return { readLater: true };
    case "history":
      return { history: true };
    case "feed":
      return { feedId: s.feedId, unread, ...order };
    case "folder":
      return { folderId: s.folderId, unread, ...order };
    case "view":
      return { view: s.view, unread, ...order };
    case "smart":
      return { smartFolderId: s.id, unread, ...order };
    case "list":
      return { listId: s.id, unread, ...order };
  }
}

export function scopeMarkRead(s: Scope): MarkReadScope | undefined {
  switch (s.kind) {
    case "all":
      return { scope: "all" };
    case "feed":
      return { scope: "feed", id: s.feedId };
    case "folder":
      return { scope: "folder", id: s.folderId };
    case "view":
      return { scope: "view", id: s.view };
    case "list":
      return { scope: "list", id: s.id };
    default:
      return undefined;
  }
}

export function scopeTitle(s: Scope, library: Library | undefined, smart?: SmartFolder[]): string {
  switch (s.kind) {
    case "all":
      return t("nav.all");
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
      return t(VIEW_KEYS[s.view] ?? "view.articles");
    case "smart":
      return smart?.find((x) => x.id === s.id)?.name ?? t("nav.smart_folder");
    case "list":
      return library?.lists.find((x) => x.id === s.id)?.title ?? t("nav.list");
  }
}

/**
 * Which view's layout a list uses: the view itself, a feed's or list's own
 * view, or the view a smart folder's query asks for.
 */
/** The one view every feed in a folder (and its subfolders) has, else Articles. */
export function folderView(library: Library, folderId: number): number {
  const inside = folderSubtree(library, folderId);
  const views = new Set(
    library.subscriptions
      .filter((s) => s.folder_id != null && inside.has(s.folder_id))
      .map((s) => s.view_type),
  );
  const [only] = views;
  return views.size === 1 && only !== undefined ? only : VIEW.articles;
}

export function scopeView(s: Scope, library: Library | undefined, smart?: SmartFolder[]): number {
  if (s.kind === "view") return s.view;
  if (s.kind === "feed") return library?.subscriptions.find((x) => x.feed_id === s.feedId)?.view_type ?? 0;
  if (s.kind === "list") return library?.lists.find((x) => x.id === s.id)?.view_type ?? 0;
  if (s.kind === "smart") return smart?.find((x) => x.id === s.id)?.query.view ?? VIEW.articles;
  // A folder whose feeds are all one view (a folder of podcasts, of
  // YouTube channels) shows as that view; a mixed folder as rows.
  if (s.kind === "folder" && library) return folderView(library, s.folderId);
  return VIEW.articles;
}

/** The entry order a list uses: its folder's (Edit folder), else the account's. */
export function effectiveOrder(s: Scope, library: Library | undefined): SortOrder {
  const folder = scopeFolderSetting(library, s, "entry_order");
  return folder === "oldest" || folder === "newest" ? folder : sortOrder();
}

export function useReaderState() {
  const params = useParams<{
    feedId?: string;
    folderId?: string;
    view?: string;
    smartId?: string;
    listId?: string;
  }>();
  const location = useLocation();
  const navigate = useNavigate();
  const [search, setSearch] = useSearchParams<{ entry?: string; q?: string }>();
  const library = useLibrary();

  const scope = createMemo<Scope>(() => {
    if (params.feedId) return { kind: "feed", feedId: Number(params.feedId) };
    if (params.folderId) return { kind: "folder", folderId: Number(params.folderId) };
    if (params.smartId) return { kind: "smart", id: Number(params.smartId) };
    if (params.listId) return { kind: "list", id: Number(params.listId) };
    if (params.view !== undefined) {
      const view = Number(params.view);
      if (Number.isInteger(view) && view >= 0 && view <= 5) return { kind: "view", view };
    }
    if (location.pathname === "/starred") return { kind: "starred" };
    if (location.pathname === "/later") return { kind: "later" };
    if (location.pathname === "/history") return { kind: "history" };
    return { kind: "all" };
  });
  const query = () => (search.q ?? "").trim();
  // A search narrows the list on screen (ADR 0013); unread-only doesn't apply to results.
  const filter = createMemo(
    () => {
      const q = query();
      const s = scope();
      // Words narrow a smart folder too (on top of its own words).
      // Search results keep newest first (legacy hid the sort while searching).
      return q
        ? { ...scopeFilter(s, false, false), q }
        : scopeFilter(s, unreadOnly(), effectiveOrder(s, library.data) === "oldest");
    },
    undefined,
    { equals: (a, b) => JSON.stringify(a) === JSON.stringify(b) },
  );
  const selectedId = () => {
    const raw = search.entry;
    const n = raw ? Number(raw) : Number.NaN;
    return Number.isFinite(n) ? n : undefined;
  };
  return {
    scope,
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
