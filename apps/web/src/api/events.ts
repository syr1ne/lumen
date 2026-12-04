// Live updates. The server's SSE stream names what changed; we refetch the
// affected queries (debounced, as a feed refresh can send several events).
// In browsers we use EventSource directly; inside the desktop shell Rust
// holds the stream (so the tray badge works with the window closed) and
// re-emits each event as `lumen://event`.

import type { QueryClient } from "@tanstack/solid-query";
import { createSignal } from "solid-js";
import { takeMissed } from "../lib/offline/network";
import type { LiveEvent } from "./client";
import { onShellEvent } from "./desktop";
import { isOwnChange, keys } from "./queries";
import { isDesktop } from "./transport";

/**
 * `lists` are only marked stale (they refetch when next shown, or from the
 * top on focus while scrolled to the top): refetching the list someone is
 * reading would shift it under them. `details` (open entries) refetch at
 * once; `library` (counts) at most once a second (`LIBRARY_EVERY_MS`).
 */
type Target = "lists" | "details" | "library" | "highlights";

/** Which queries an event makes stale. */
export function targetsFor(event: LiveEvent): Target[] {
  switch (event.type) {
    case "entries_added":
      return ["lists", "library"];
    // Only the changed entries' open copies refetch (`detailIds`).
    case "entries_changed":
      return ["lists", "library"];
    case "entries_bulk_changed":
      return ["lists", "details", "library"];
    case "library_changed":
    case "feed_updated":
    case "feed_refreshed":
      return ["library"];
    case "highlights_changed":
      return ["highlights"];
    // A rule's "notify me": shown as a toast, nothing to refetch.
    case "notify":
    // Preferences are merged by lib/prefsync.ts, not refetched as queries.
    case "preferences_changed":
    // Playback is merged by features/media/playback.ts.
    case "playback_changed":
    case "playback_bulk_changed":
    // Hidden feeds were (un)locked: features/hidden/state.ts follows it.
    case "hidden_changed":
      return [];
    // `resync`, and anything newer than this client: refetch everything.
    default:
      return ["lists", "details", "library", "highlights"];
  }
}

/** At most one library refetch per this long, however many events arrive. */
const LIBRARY_EVERY_MS = 1000;

/**
 * The entries whose open copy `entries_changed` should refetch: not the
 * ones this page just changed itself (already patched in the cache).
 */
export function detailIds(
  event: Extract<LiveEvent, { type: "entries_changed" }>,
  now = Date.now(),
): number[] {
  return (event.ids ?? []).filter((id) => !isOwnChange(id, now));
}

/** A re-fetch someone here asked for finished (`feed_refreshed`). */
export type FeedRefreshed = Extract<LiveEvent, { type: "feed_refreshed" }>;
const refetchListeners = new Set<(e: FeedRefreshed) => void>();

/** Hears how re-fetches end; returns a function that stops listening. */
export function onFeedRefreshed(listener: (e: FeedRefreshed) => void): () => void {
  refetchListeners.add(listener);
  return () => refetchListeners.delete(listener);
}

/** Whether the live stream is connected (the "live" mark in the header). */
const [liveConnected, setLiveConnected] = createSignal(false);

export { liveConnected };

const EVENT_NAMES = [
  "entries_added",
  "entries_changed",
  "entries_bulk_changed",
  "library_changed",
  "feed_updated",
  "feed_refreshed",
  "notify",
  "preferences_changed",
  "playback_changed",
  "playback_bulk_changed",
  "highlights_changed",
  "hidden_changed",
  "resync",
] as const;

/** Connects to the event stream; returns a function that disconnects. */
export function connectLiveEvents(
  qc: QueryClient,
  hooks: {
    /** A refresh stored `count` new entries in a feed the user follows, numbered `storedSeq`. */
    onNewEntries?: (feedId: number, count: number, storedSeq?: number) => void;
    onNotify?: (event: Extract<LiveEvent, { type: "notify" }>) => void;
    /** The account's preferences may have changed (`version` when known). */
    onPreferences?: (version?: number) => void;
    /** Playback changed on another device: one entry's, or many (no id). */
    onPlayback?: (entryId?: number) => void;
    /** Hidden feeds were unlocked or locked, maybe in another tab. */
    onHidden?: () => void;
  } = {},
): () => void {
  const pending = new Set<Target>();
  const pendingDetails = new Set<number>();
  let timer: ReturnType<typeof setTimeout> | undefined;
  // The library query is the server's costliest: a refresh of many feeds
  // sends an event every few hundred ms. Refetch it at most once a second,
  // never cancelling one under way, and once more after the last event.
  let libraryAt = 0;
  let libraryTimer: ReturnType<typeof setTimeout> | undefined;
  const refreshLibrary = () => {
    const wait = Math.max(libraryAt + LIBRARY_EVERY_MS - Date.now(), 0);
    if (wait > 0 || qc.isFetching({ queryKey: keys.library }) > 0) {
      libraryTimer ??= setTimeout(() => {
        libraryTimer = undefined;
        refreshLibrary();
      }, wait || LIBRARY_EVERY_MS);
      return;
    }
    libraryAt = Date.now();
    void qc.invalidateQueries({ queryKey: keys.library });
  };
  const flush = () => {
    timer = undefined;
    if (pending.has("lists")) void qc.invalidateQueries({ queryKey: keys.allEntries, refetchType: "none" });
    if (pending.has("details")) void qc.invalidateQueries({ queryKey: keys.allEntryDetails });
    else for (const id of pendingDetails) void qc.invalidateQueries({ queryKey: keys.entry(id) });
    pendingDetails.clear();
    // An entry's highlights and the Highlights view (features/highlights).
    if (pending.has("highlights")) void qc.invalidateQueries({ queryKey: ["highlights"] });
    if (pending.has("library")) refreshLibrary();
    pending.clear();
  };
  const dispatch = (event: LiveEvent) => {
    // This page's own change coming back: the cached lists and the sidebar
    // counts already show it (queries.ts patchEntriesInCache).
    const others = event.type === "entries_changed" && event.ids?.length ? detailIds(event) : undefined;
    if (others?.length !== 0) for (const t of targetsFor(event)) pending.add(t);
    for (const id of others ?? []) pendingDetails.add(id);
    if (event.type === "entries_added") hooks.onNewEntries?.(event.feed_id, event.count, event.stored_seq);
    if (event.type === "notify") hooks.onNotify?.(event);
    if (event.type === "feed_refreshed") for (const l of refetchListeners) l(event);
    if (event.type === "preferences_changed") hooks.onPreferences?.(event.version);
    if (event.type === "playback_changed") hooks.onPlayback?.(event.entry_id);
    if (event.type === "playback_bulk_changed") hooks.onPlayback?.();
    if (event.type === "hidden_changed") hooks.onHidden?.();
    if (event.type === "resync") {
      hooks.onPreferences?.();
      hooks.onPlayback?.();
      hooks.onHidden?.();
    }
    timer ??= setTimeout(flush, 300);
  };
  const stopTimer = () => {
    clearTimeout(timer);
    clearTimeout(libraryTimer);
  };

  if (isDesktop()) {
    const stops: Promise<() => void>[] = [
      onShellEvent<LiveEvent>("lumen://event", dispatch),
      // The token stopped working (revoked elsewhere): back to sign-in.
      onShellEvent("lumen://signed-out", () => void qc.invalidateQueries({ queryKey: keys.session })),
    ];
    // The shell holds the stream and reconnects it itself.
    setLiveConnected(true);
    return () => {
      stopTimer();
      setLiveConnected(false);
      for (const s of stops) void s.then((stop) => stop());
    };
  }
  if (typeof EventSource === "undefined") return () => {};
  const handle = (raw: MessageEvent<string>) => {
    try {
      const data = JSON.parse(raw.data) as Partial<LiveEvent>;
      // The event's name is its type when the data leaves it out.
      dispatch({ ...data, type: data.type ?? raw.type } as LiveEvent);
    } catch {
      // Not JSON: ignore.
    }
  };
  let source: EventSource | undefined;
  let retry: ReturnType<typeof setTimeout> | undefined;
  let delay = 1_000;
  let opened = false;
  const open = () => {
    const es = new EventSource("/api/v1/events", { withCredentials: true });
    source = es;
    // After a reconnect we may have missed events: resync. So too on the
    // first connection when the page so far had only the device's copies
    // (opened offline): they may be days old.
    es.onopen = () => {
      const missedAnswers = takeMissed();
      if (opened || missedAnswers) dispatch({ type: "resync" } as LiveEvent);
      opened = true;
      delay = 1_000;
      setLiveConnected(true);
    };
    // EventSource retries network errors by itself, but gives up for good on
    // an HTTP error (401, a proxy's 502). Then check the session (a 401
    // sends people to sign in) and try again later, backing off.
    es.onerror = () => {
      setLiveConnected(false);
      if (es.readyState !== EventSource.CLOSED) return;
      void qc.invalidateQueries({ queryKey: keys.session });
      retry = setTimeout(open, delay);
      delay = Math.min(delay * 2, 60_000);
    };
    for (const name of EVENT_NAMES) es.addEventListener(name, handle);
  };
  open();
  return () => {
    stopTimer();
    clearTimeout(retry);
    source?.close();
    setLiveConnected(false);
  };
}
