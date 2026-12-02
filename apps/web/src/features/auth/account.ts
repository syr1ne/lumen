// Which account this browser is signed in to, told to its other tabs. The
// session cookie is shared, so signing out or in as someone else in one tab
// changes the account behind every tab; the others hear of it here at once
// instead of on their next request, and stop what belongs to the old
// account (the episode playing) before it can save to the new one.

const KEY = "lumen-account";

/** This tab signed in (`user`) or out (`null`). */
export function announceAccount(user: number | null): void {
  try {
    // The time makes each announcement a change other tabs hear.
    globalThis.localStorage?.setItem(KEY, JSON.stringify({ user, at: Date.now() }));
  } catch {
    // Blocked storage: the other tabs find out on their next request.
  }
}

/**
 * Calls `changed` when another tab signs out or in as an account other
 * than `user`. Returns a function that stops listening.
 */
export function watchAccount(user: number, changed: () => void): () => void {
  const onStorage = (e: StorageEvent) => {
    if (e.key !== KEY || e.newValue === null) return;
    let next: unknown;
    try {
      next = (JSON.parse(e.newValue) as { user?: unknown }).user;
    } catch {
      return;
    }
    if (next !== user) changed();
  };
  window.addEventListener("storage", onStorage);
  return () => window.removeEventListener("storage", onStorage);
}

/**
 * Runs what sends as the signed-in account `user` (the queue of read and
 * star changes, preferences sync) until the returned function is called,
 * or until another tab signs out or in as someone else: then it stops at
 * once, before `changed` (which checks the session again), so a retry, the
 * connection coming back or the live stream can't send this account's
 * changes under the next account's cookie meanwhile.
 */
export function whileSignedIn(
  user: number,
  starts: readonly (() => () => void)[],
  changed: () => void,
): () => void {
  let stops: (() => void)[] | undefined = starts.map((start) => start());
  const stopAll = () => {
    const running = stops;
    stops = undefined;
    for (const stop of running ?? []) stop();
  };
  const unwatch = watchAccount(user, () => {
    stopAll();
    changed();
  });
  return () => {
    unwatch();
    stopAll();
  };
}
