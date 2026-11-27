// What the reader shows, derived from the URL: the scope (all, a feed, a
// folder, starred, read later) from the path and the open entry from
// `?entry=`. Keeping it in the URL makes back/forward and links work.

import { useLocation, useNavigate, useParams, useSearchParams } from "@solidjs/router";
import { createQuery } from "@tanstack/solid-query";
import { createMemo } from "solid-js";
import type { Library, SmartFolder } from "../../api/client";
import {
  fetchLibrary,
  fetchSmartCounts,
  fetchSmartFolders,
  keys,
  type MarkReadScope,
  type TimelineFilter,
} from "../../api/queries";
import { t } from "../../i18n";
import { unreadOnly } from "../../lib/prefs";

export type Scope =
  | { kind: "all" }
  | { kind: "starred" }
  | { kind: "later" }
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

export function scopePath(s: Scope): string {
  switch (s.kind) {
    case "all":
      return "/";
    case "starred":
      return "/starred";
    case "later":
      return "/later";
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

export function scopeFilter(s: Scope, unread: boolean): TimelineFilter {
  switch (s.kind) {
    case "all":
      return { unread };
    case "starred":
      return { starred: true };
    case "later":
      return { readLater: true };
    case "feed":
      return { feedId: s.feedId, unread };
    case "folder":
      return { folderId: s.folderId, unread };
    case "view":
      return { view: s.view, unread };
    case "smart":
      return { smartFolderId: s.id, unread };
    case "list":
      return { listId: s.id, unread };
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

/** Which view's layout a list uses: the view itself, or a feed's own view. */
export function scopeView(s: Scope, library: Library | undefined): number {
  if (s.kind === "view") return s.view;
  if (s.kind === "feed") return library?.subscriptions.find((x) => x.feed_id === s.feedId)?.view_type ?? 0;
  if (s.kind === "list") return library?.lists.find((x) => x.id === s.id)?.view_type ?? 0;
  return VIEW.articles;
}

export function useSmartFolders() {
  return createQuery(() => ({ queryKey: keys.smartFolders, queryFn: fetchSmartFolders }));
}

export function useSmartCounts() {
  return createQuery(() => ({ queryKey: keys.smartCounts, queryFn: fetchSmartCounts }));
}

export function useLibrary() {
  return createQuery(() => ({ queryKey: keys.library, queryFn: fetchLibrary }));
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
    return { kind: "all" };
  });
  const query = () => (search.q ?? "").trim();
  // A search narrows the list on screen (ADR 0013); unread-only doesn't apply to results.
  const filter = createMemo(
    () => {
      const q = query();
      const s = scope();
      // A smart folder is a saved search of its own: words don't combine with it.
      return q && s.kind !== "smart" ? { ...scopeFilter(s, false), q } : scopeFilter(s, unreadOnly());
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
    open: (id: number) => setSearch({ entry: String(id) }),
    close: () => setSearch({ entry: undefined }),
    go: (s: Scope) => navigate(scopePath(s)),
  };
}

export type ReaderState = ReturnType<typeof useReaderState>;
