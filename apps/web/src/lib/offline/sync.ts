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
    write(value: string | null): boolean {
      try {
        const store = globalThis.localStorage;
        if (!store) return false;
        if (value === null) store.removeItem(key);
        else store.setItem(key, value);
        return true;
      } catch {
        // Not saved on the device; the queue keeps it while this page is open.
        return false;
      }
    },
  };
}

let queue: OfflineQueue | undefined;

/** One sender at a time among this account's tabs (Web Locks), where the browser has them. */
function exclusiveFor(userId: number): ((round: () => Promise<void>) => Promise<void>) | undefined {
  const locks = typeof navigator === "undefined" ? undefined : navigator.locks;
  if (!locks) return undefined;
  return (round) => locks.request(`lumen-state-queue:${userId}`, round);
}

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
      const r = await unwrap(api.POST("/api/v1/entries/state", { body: { ids, ...patch } }));
      return { ids: r.ids, hiddenLocked: r.hidden_locked };
    },
    onDropped,
    onWaiting: setWaiting,
    exclusive: exclusiveFor(userId),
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

/** Hidden feeds were unlocked: sends the changes held for them (see queue.ts). */
export function releaseHeldStateChanges(): void {
  queue?.release();
}

/** How long a list waits for this device's changes to go out (a slow send). */
const READ_WAIT_MS = 1500;

/**
 * Resolves once the changes being sent now have reached the server (or
 * failed), at most after a moment: a list asked for right after starring
 * an entry (Starred, `g s`) then includes it. Reads see this device's own
 * writes; nothing waits while the queue is idle or offline.
 */
export function stateChangesSent(): Promise<void> {
  const running = queue?.settled();
  if (!running) return Promise.resolve();
  return Promise.race([
    running.catch(() => undefined),
    new Promise<void>((resolve) => setTimeout(resolve, READ_WAIT_MS)),
  ]);
}

/**
 * Queues a state change and sends it; `undefined` when no queue runs (not
 * signed in): the caller sends it directly. `unlocked`: made while hidden
 * feeds were unlocked.
 */
export function queueStateChange(
  ids: readonly number[],
  patch: StatePatch,
  options: { unlocked?: boolean } = {},
): Promise<Outcome> | undefined {
  return queue?.enqueue(ids, patch, options);
}
