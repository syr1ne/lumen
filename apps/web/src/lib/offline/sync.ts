// The app's offline queue for read / star / read-later changes (see
// queue.ts): one per signed-in account, kept in localStorage under that
// account's id, so one account's changes are never sent as another's.

import { createSignal } from "solid-js";
import { api, unwrap } from "../../api/client";
import { type Batch, OfflineQueue, type Outcome, type StatePatch, waitingEntries } from "./queue";

const [waiting, setWaiting] = createSignal(0);

/** Entries with a change that hasn't reached the server yet (0 when all are sent). */
export const changesWaiting = waiting;

const storageKey = (userId: number) => `lumen-offline:state-queue:${userId}`;

function local(key: string) {
  return {
    read(): string | null {
      try {
        return globalThis.localStorage?.getItem(key) ?? null;
      } catch {
        return null;
      }
    },
    write(value: string | null): void {
      try {
        if (value === null) globalThis.localStorage?.removeItem(key);
        else globalThis.localStorage?.setItem(key, value);
      } catch {
        // Not saved on the device; still sent while this page is open.
      }
    },
  };
}

let queue: OfflineQueue | undefined;

/**
 * Starts the signed-in account's queue and sends what it holds (changes
 * made offline, before a reload or before signing in again). Returns a
 * function that stops it.
 */
export function startStateQueue(userId: number, onDropped: (batch: Batch) => void): () => void {
  queue?.stop();
  const q = new OfflineQueue({
    storage: local(storageKey(userId)),
    send: async (ids, patch) => {
      await unwrap(api.POST("/api/v1/entries/state", { body: { ids, ...patch } }));
    },
    onDropped,
    onWaiting: setWaiting,
  });
  queue = q;
  const flush = () => void q.flush();
  const onVisible = () => {
    if (document.visibilityState === "visible" && q.state === "retry") flush();
  };
  window.addEventListener("online", flush);
  document.addEventListener("visibilitychange", onVisible);
  // Another tab of this account queued or sent changes.
  const onStorage = (e: StorageEvent) => {
    if (e.key === storageKey(userId) && q.state) setWaiting(waitingEntries(q.load()));
  };
  window.addEventListener("storage", onStorage);
  flush();
  return () => {
    window.removeEventListener("online", flush);
    document.removeEventListener("visibilitychange", onVisible);
    window.removeEventListener("storage", onStorage);
    q.stop();
    if (queue === q) queue = undefined;
    setWaiting(0);
  };
}

/** Forgets an account's waiting changes (the account was deleted). */
export function dropStateQueue(userId: number): void {
  local(storageKey(userId)).write(null);
}

/** Sends what is waiting now (the live stream reconnected, for example). */
export function flushStateQueue(): void {
  void queue?.flush();
}

/**
 * Queues a state change and sends it; `undefined` when no queue runs (not
 * signed in): the caller sends it directly.
 */
export function queueStateChange(ids: readonly number[], patch: StatePatch): Promise<Outcome> | undefined {
  return queue?.enqueue(ids, patch);
}
