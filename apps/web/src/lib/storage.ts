// Preferences, cached in localStorage and synced to the account.
//
// Every preference written here syncs to the account (lib/prefsync.ts sends
// it), except the per-device ones below. The local copy is what the app
// reads, so the first paint and offline use need no server. Storage can be
// missing or throw (private windows, blocked site data), so every access is
// guarded and the app works without it.

const PREFIX = "lumen.";
/** The sync bookkeeping (lib/prefsync.ts); never synced itself. */
const SYNC_STATE = "sync";

/**
 * Preferences that stay on one device: the theme override, the sidebar side
 * chosen on a phone, custom CSS (broken CSS can't spread to every device),
 * the pane layout and playback positions. Names starting with `device.` are
 * per device too, for anything else that depends on the screen.
 */
const DEVICE_PREFS = new Set(["theme", "layout", "phoneSidebarSide", "customCss", "positions", SYNC_STATE]);

export function isDevicePref(name: string): boolean {
  return DEVICE_PREFS.has(name) || name.startsWith("device.");
}

function store(): Storage | undefined {
  try {
    return globalThis.localStorage ?? undefined;
  } catch {
    return undefined;
  }
}

function readRaw(name: string): string | null {
  try {
    return store()?.getItem(PREFIX + name) ?? null;
  } catch {
    return null;
  }
}

/** Writes (or removes, for `null`); returns whether the stored text changed. */
function writeRaw(name: string, raw: string | null): boolean {
  try {
    const s = store();
    if (!s || s.getItem(PREFIX + name) === raw) return false;
    if (raw === null) s.removeItem(PREFIX + name);
    else s.setItem(PREFIX + name, raw);
    return true;
  } catch {
    // Not saved; the in-memory value still applies for this session.
    return false;
  }
}

export function readPref(name: string): unknown {
  const raw = readRaw(name);
  if (raw == null) return undefined;
  try {
    return JSON.parse(raw) as unknown;
  } catch {
    return undefined;
  }
}

/** Saves a preference here and, unless it is per device, to the account. */
export function writePref(name: string, value: unknown): void {
  const raw = value === undefined ? null : JSON.stringify(value);
  if (writeRaw(name, raw) && !isDevicePref(name)) markPending(name);
  emit(name);
}

/** Forgets a preference (it goes back to its default), here and on the account. */
export function removePref(name: string): void {
  writePref(name, undefined);
}

// ── Change listeners ─────────────────────────────────────────────────────

const listeners = new Map<string, Set<() => void>>();
let crossTab = false;

function emit(name: string): void {
  for (const fn of listeners.get(name) ?? []) fn();
}

/**
 * Calls `fn` whenever `name` changes: here, from the account (another
 * device), or in another tab. Returns a function that stops listening.
 */
export function watchPref(name: string, fn: () => void): () => void {
  let set = listeners.get(name);
  if (!set) {
    set = new Set();
    listeners.set(name, set);
  }
  set.add(fn);
  if (!crossTab && typeof window !== "undefined") {
    crossTab = true;
    window.addEventListener("storage", (e) => {
      if (e.key === null) for (const n of listeners.keys()) emit(n);
      else if (e.key.startsWith(PREFIX)) emit(e.key.slice(PREFIX.length));
    });
  }
  return () => set.delete(fn);
}

// ── For the sync (lib/prefsync.ts) ───────────────────────────────────────

export interface SyncState {
  /** Whose preferences these are (another account may sign in here). */
  user?: number | undefined;
  /** The account document's version that `base` is. */
  version: number;
  /** The account document as last loaded or saved. */
  base: Record<string, unknown>;
  /** Preferences changed here and not saved to the account yet. */
  pending: string[];
  /**
   * The document a save sent, until its answer is in. A save whose answer
   * never came (the page closed or the network dropped meanwhile) may still
   * have reached the account: finding these values there later means this
   * device's own save, not another device's change.
   */
  sent?: Record<string, unknown>;
}

export function readSyncState(): SyncState | undefined {
  const s = readPref(SYNC_STATE) as Partial<SyncState> | undefined;
  if (!s || typeof s !== "object" || typeof s.version !== "number") return undefined;
  return {
    user: typeof s.user === "number" ? s.user : undefined,
    version: s.version,
    base: s.base && typeof s.base === "object" ? s.base : {},
    pending: Array.isArray(s.pending) ? s.pending.filter((x) => typeof x === "string") : [],
  };
}

export function writeSyncState(state: SyncState): void {
  writeRaw(SYNC_STATE, JSON.stringify(state));
}

let onPending: (() => void) | undefined;

/** The sync's hook: called after a synced preference changes here. */
export function setPendingHook(fn: (() => void) | undefined): void {
  onPending = fn;
}

function markPending(name: string): void {
  const state = readSyncState() ?? { version: 0, base: {}, pending: [] };
  if (!state.pending.includes(name)) {
    state.pending.push(name);
    writeSyncState(state);
  }
  onPending?.();
}

/** Every synced preference stored here, by name. */
export function syncedPrefs(): Record<string, unknown> {
  const out: Record<string, unknown> = {};
  const s = store();
  if (!s) return out;
  try {
    for (let i = 0; i < s.length; i++) {
      const key = s.key(i);
      if (!key?.startsWith(PREFIX)) continue;
      const name = key.slice(PREFIX.length);
      if (isDevicePref(name)) continue;
      const value = readPref(name);
      if (value !== undefined) out[name] = value;
    }
  } catch {
    // Unreadable storage: nothing to sync.
  }
  return out;
}

/** Applies a value from the account: stored here without being sent back. */
export function applyRemotePref(name: string, value: unknown): void {
  if (writeRaw(name, value === undefined ? null : JSON.stringify(value))) emit(name);
}

/** Forgets everything stored on this device (Settings → Reset this device). */
export function clearDevice(): void {
  const s = store();
  if (!s) return;
  try {
    const names: string[] = [];
    for (let i = 0; i < s.length; i++) {
      const key = s.key(i);
      if (key?.startsWith(PREFIX)) names.push(key);
    }
    for (const key of names) s.removeItem(key);
  } catch {
    // Nothing more we can do.
  }
}
