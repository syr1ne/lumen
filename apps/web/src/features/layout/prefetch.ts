// Fetching ahead on intent: a list when the pointer rests on (or keyboard
// focus reaches, or a finger presses) a link to it, and an entry when the
// pointer rests on its row. The click then finds the answer in the query
// cache, under the very key it would ask for (`entriesQuery`, `entryQuery`).
//
// Nothing is shown differently: a prefetch only fills the cache, and the
// usual freshness rules (staleTime) decide whether the list is fetched again
// when it opens. A stale list is fetched again from its first page only
// (entriesQuery's `pages`), however many pages it held. Prefetching is skipped when it could cost more than it
// saves: offline, with Save-Data or a 2G connection, in a background tab,
// while scrolling, for hidden feeds, and beyond a few requests at once.

import type { QueryClient } from "@tanstack/solid-query";
import type { Library } from "../../api/client";
import { entriesQuery, entryQuery, type TimelineFilter } from "../../api/queries";
import { unreadOnly } from "../../lib/prefs";
import { isHiddenScope, listFilter, scopeForPath } from "./state";

/** How long the pointer rests on a link before its list is fetched. */
export const LINK_DWELL_MS = 100;
/** How long the pointer rests on a list row before its entry is fetched (rows pass under it while reading). */
export const ROW_DWELL_MS = 150;
/** No row prefetch this soon after the list scrolled: rows were passing under the pointer. */
const AFTER_SCROLL_MS = 300;
/** Prefetches under way at once; intents beyond that are dropped. */
const MAX_IN_FLIGHT = 2;

interface NetworkInformation {
  saveData?: boolean;
  effectiveType?: string;
}

/** Whether fetching ahead is worth it now. */
export function mayPrefetch(): boolean {
  if (typeof navigator === "undefined" || typeof document === "undefined") return false;
  if (navigator.onLine === false || document.visibilityState === "hidden") return false;
  const net = (navigator as Navigator & { connection?: NetworkInformation }).connection;
  if (net?.saveData) return false;
  return !(net?.effectiveType === "slow-2g" || net?.effectiveType === "2g");
}

/**
 * The list a link opens, as the timeline would ask for it, or `undefined`
 * when it isn't a reader list (another page, Highlights, hidden feeds) or
 * the library (which shapes the request) isn't loaded yet.
 */
export function listFilterForLink(href: string, library: Library | undefined): TimelineFilter | undefined {
  if (!library || typeof location === "undefined") return undefined;
  let url: URL;
  try {
    url = new URL(href, location.href);
  } catch {
    return undefined;
  }
  if (url.origin !== location.origin) return undefined;
  const scope = scopeForPath(url.pathname);
  if (!scope || scope.kind === "highlights" || isHiddenScope(scope)) return undefined;
  return listFilter(scope, library, (url.searchParams.get("q") ?? "").trim(), unreadOnly());
}

/** What a pointer or focus on `el` means to fetch, and after how long. */
function intentAt(
  el: Element,
  root: HTMLElement,
  library: Library | undefined,
):
  | {
      target: Element;
      key: string;
      queryKey: readonly unknown[];
      dwell: number;
      fetch: (qc: QueryClient) => Promise<unknown>;
    }
  | undefined {
  const link = el.closest("a[href]");
  if (link && root.contains(link)) {
    const filter = listFilterForLink(link.getAttribute("href") ?? "", library);
    if (!filter) return undefined;
    return {
      target: link,
      key: `list:${JSON.stringify(filter)}`,
      queryKey: entriesQuery(filter).queryKey,
      dwell: LINK_DWELL_MS,
      fetch: (qc) => qc.prefetchInfiniteQuery(entriesQuery(filter)),
    };
  }
  // List rows only: a Pictures or Videos tile opens the lightbox, not the entry.
  const row = el.closest(".entry-row")?.closest<HTMLElement>("[data-entry-id]");
  if (row && root.contains(row)) {
    const id = Number(row.dataset.entryId);
    if (!Number.isInteger(id) || id <= 0) return undefined;
    return {
      target: row,
      key: `entry:${id}`,
      queryKey: entryQuery(id).queryKey,
      dwell: ROW_DWELL_MS,
      fetch: (qc) => qc.prefetchQuery(entryQuery(id)),
    };
  }
  return undefined;
}

/**
 * Listens under `root` (the reader layout) for intent and fetches ahead.
 * Returns the function that stops it.
 */
export function installIntentPrefetch(
  root: HTMLElement,
  opts: { qc: QueryClient; library: () => Library | undefined },
): () => void {
  let timer: ReturnType<typeof setTimeout> | undefined;
  let pending: Element | undefined;
  let lastScroll = Number.NEGATIVE_INFINITY;
  let inFlight = 0;
  const started = new Set<string>();

  const cancel = () => {
    if (timer !== undefined) clearTimeout(timer);
    timer = undefined;
    pending = undefined;
  };
  const run = (intent: NonNullable<ReturnType<typeof intentAt>>) => {
    if (!mayPrefetch() || inFlight >= MAX_IN_FLIGHT || started.has(intent.key)) return;
    if (intent.key.startsWith("entry:") && performance.now() - lastScroll < AFTER_SCROLL_MS) return;
    // What is on screen already (the list being read, the open entry) is
    // never fetched again from here: a stale list would change under the
    // reader.
    if (opts.qc.getQueryCache().find({ queryKey: intent.queryKey, exact: true })?.getObserversCount()) return;
    inFlight++;
    started.add(intent.key);
    // Prefetches never throw; a failure leaves the cache as it was and the
    // click fetches as usual.
    void intent
      .fetch(opts.qc)
      .catch(() => {})
      .finally(() => {
        inFlight--;
        started.delete(intent.key);
      });
  };
  const soon = (el: Element) => {
    const intent = intentAt(el, root, opts.library());
    if (!intent) return cancel();
    if (pending === intent.target) return;
    cancel();
    pending = intent.target;
    timer = setTimeout(() => {
      timer = undefined;
      pending = undefined;
      run(intent);
    }, intent.dwell);
  };

  const onPointerOver = (e: PointerEvent) => {
    // Touch has no hover: its press (below) is the intent.
    if (e.pointerType === "touch" || !(e.target instanceof Element)) return;
    soon(e.target);
  };
  const onPointerOut = (e: PointerEvent) => {
    if (pending && !(e.relatedTarget instanceof Node && pending.contains(e.relatedTarget))) cancel();
  };
  const onFocusIn = (e: FocusEvent) => {
    if (e.target instanceof Element) soon(e.target);
  };
  // A press comes about 100 ms (a tap, more) before the click: start now.
  const onPointerDown = (e: PointerEvent) => {
    if (e.button !== 0 || !(e.target instanceof Element)) return;
    const intent = intentAt(e.target, root, opts.library());
    cancel();
    if (intent) run(intent);
  };
  const onScroll = () => {
    lastScroll = performance.now();
    if (pending?.hasAttribute("data-entry-id")) cancel();
  };

  root.addEventListener("pointerover", onPointerOver);
  root.addEventListener("pointerout", onPointerOut);
  root.addEventListener("focusin", onFocusIn);
  root.addEventListener("pointerdown", onPointerDown);
  root.addEventListener("scroll", onScroll, { capture: true, passive: true });
  return () => {
    cancel();
    root.removeEventListener("pointerover", onPointerOver);
    root.removeEventListener("pointerout", onPointerOut);
    root.removeEventListener("focusin", onFocusIn);
    root.removeEventListener("pointerdown", onPointerDown);
    root.removeEventListener("scroll", onScroll, { capture: true });
  };
}
