// What the reader shows, derived from the URL: the scope (all, a feed, a
// folder, starred, read later) from the path and the open entry from
// `?entry=`. Keeping it in the URL makes back/forward and links work.

import { useLocation, useNavigate, useParams, useSearchParams } from "@solidjs/router";
import { createQuery } from "@tanstack/solid-query";
import { createMemo } from "solid-js";
import type { Library } from "../../api/client";
import { fetchLibrary, keys, type MarkReadScope, type TimelineFilter } from "../../api/queries";
import { t } from "../../i18n";
import { unreadOnly } from "../../lib/prefs";

export type Scope =
  | { kind: "all" }
  | { kind: "starred" }
  | { kind: "later" }
  | { kind: "feed"; feedId: number }
  | { kind: "folder"; folderId: number };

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
    default:
      return undefined;
  }
}

export function scopeTitle(s: Scope, library: Library | undefined): string {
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
  }
}

export function useLibrary() {
  return createQuery(() => ({ queryKey: keys.library, queryFn: fetchLibrary }));
}

export function useReaderState() {
  const params = useParams<{ feedId?: string; folderId?: string }>();
  const location = useLocation();
  const navigate = useNavigate();
  const [search, setSearch] = useSearchParams<{ entry?: string }>();

  const scope = createMemo<Scope>(() => {
    if (params.feedId) return { kind: "feed", feedId: Number(params.feedId) };
    if (params.folderId) return { kind: "folder", folderId: Number(params.folderId) };
    if (location.pathname === "/starred") return { kind: "starred" };
    if (location.pathname === "/later") return { kind: "later" };
    return { kind: "all" };
  });
  const filter = createMemo(() => scopeFilter(scope(), unreadOnly()), undefined, {
    equals: (a, b) => JSON.stringify(a) === JSON.stringify(b),
  });
  const selectedId = () => {
    const raw = search.entry;
    const n = raw ? Number(raw) : Number.NaN;
    return Number.isFinite(n) ? n : undefined;
  };
  return {
    scope,
    filter,
    selectedId,
    open: (id: number) => setSearch({ entry: String(id) }),
    close: () => setSearch({ entry: undefined }),
    go: (s: Scope) => navigate(scopePath(s)),
  };
}

export type ReaderState = ReturnType<typeof useReaderState>;
