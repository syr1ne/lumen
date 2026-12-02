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
