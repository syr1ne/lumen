// Live updates. The server's SSE stream names what changed; we refetch the
// affected queries (debounced, as a feed refresh can send several events).
// In browsers we use EventSource directly; inside the desktop shell Rust
// holds the stream (so the tray badge works with the window closed) and
// re-emits each event as `lumen://event`.

import type { QueryClient } from "@tanstack/solid-query";
import type { LiveEvent } from "./client";
import { onShellEvent } from "./desktop";
import { keys } from "./queries";
import { isDesktop } from "./transport";

/**
 * `lists` are only marked stale (they refetch when next shown or on focus):
 * refetching the list someone is reading would shift it under them.
 * `details` (open entries) and `library` (counts) refetch at once.
 */
type Target = "lists" | "details" | "library";

/** Which queries an event makes stale. */
export function targetsFor(event: LiveEvent): Target[] {
  switch (event.type) {
    case "entries_added":
      return ["lists", "library"];
    case "entries_changed":
    case "entries_bulk_changed":
      return ["lists", "details", "library"];
    case "library_changed":
    case "feed_updated":
      return ["library"];
    case "resync":
      return ["lists", "details", "library"];
    // A rule's notification; showing it is a later web change.
    case "notify":
      return [];
  }
}

const EVENT_NAMES = [
  "entries_added",
  "entries_changed",
  "entries_bulk_changed",
  "library_changed",
  "feed_updated",
  "resync",
] as const;

/** Connects to the event stream; returns a function that disconnects. */
export function connectLiveEvents(
  qc: QueryClient,
  hooks: {
    onStatus?: (connected: boolean) => void;
    onNewEntries?: () => void;
    onNotify?: (event: Extract<LiveEvent, { type: "notify" }>) => void;
  } = {},
): () => void {
  const pending = new Set<Target>();
  let timer: ReturnType<typeof setTimeout> | undefined;
  const flush = () => {
    timer = undefined;
    if (pending.has("lists")) void qc.invalidateQueries({ queryKey: keys.allEntries, refetchType: "none" });
    if (pending.has("details")) void qc.invalidateQueries({ queryKey: keys.allEntryDetails });
    if (pending.has("library")) {
      void qc.invalidateQueries({ queryKey: keys.library });
      void qc.invalidateQueries({ queryKey: keys.smartCounts });
    }
    pending.clear();
  };
  const dispatch = (event: LiveEvent) => {
    for (const t of targetsFor(event)) pending.add(t);
    if (event.type === "entries_added") hooks.onNewEntries?.();
    if (event.type === "notify") hooks.onNotify?.(event);
    timer ??= setTimeout(flush, 300);
  };
  const stopTimer = () => {
    if (timer) clearTimeout(timer);
  };

  if (isDesktop()) {
    const stops: Promise<() => void>[] = [
      onShellEvent<LiveEvent>("lumen://event", dispatch),
      // The token stopped working (revoked elsewhere): back to sign-in.
      onShellEvent("lumen://signed-out", () => void qc.invalidateQueries({ queryKey: keys.session })),
    ];
    hooks.onStatus?.(true);
    return () => {
      stopTimer();
      for (const s of stops) void s.then((stop) => stop());
    };
  }
  if (typeof EventSource === "undefined") return () => {};
  const handle = (raw: MessageEvent<string>) => {
    try {
      dispatch(JSON.parse(raw.data) as LiveEvent);
    } catch {
      // Not JSON: ignore.
    }
  };
  // EventSource reconnects by itself; after a reconnect we may have missed
  // events, so treat it like a resync.
  const source = new EventSource("/api/v1/events", { withCredentials: true });
  let opened = false;
  source.onopen = () => {
    if (opened) handle(new MessageEvent("resync", { data: '{"type":"resync"}' }));
    opened = true;
    hooks.onStatus?.(true);
  };
  source.onerror = () => hooks.onStatus?.(false);
  for (const name of EVENT_NAMES) source.addEventListener(name, handle);
  return () => {
    stopTimer();
    source.close();
  };
}
