// Syncs preferences with the account (`/api/v1/account/preferences`).
//
// The local copy (lib/storage.ts) is what the app reads; this keeps it and
// the account's document in step:
// - On sign-in, on a `preferences_changed` or `resync` event and when the
//   browser comes back online, it loads the account's document and merges
//   it in. The account wins, except for changes made here that the account
//   hasn't seen yet and that nobody else changed meanwhile (a per-key
//   three-way merge against the last document this device saw).
// - A change here is saved shortly after, with the version it was based on.
//   If another device saved in between (409), it loads, merges and retries.
// - Per-device preferences (storage.ts `isDevicePref`) never leave here.
// - The first device to sync an account that has no document yet seeds it
//   with its own preferences, unless they are another account's (then the
//   new account starts from the defaults).

import { createSignal } from "solid-js";
import { ApiError, api, unwrap } from "../api/client";
import {
  applyRemotePref,
  readSyncState,
  type SyncState,
  setPendingHook,
  syncedPrefs,
  writeSyncState,
} from "./storage";

type Prefs = Record<string, unknown>;
interface ServerPrefs {
  prefs: Prefs;
  version: number;
}

/** Structural equality for JSON values (the server may reorder object keys). */
export function sameJson(a: unknown, b: unknown): boolean {
  if (a === b) return true;
  if (typeof a !== "object" || typeof b !== "object" || a === null || b === null) return false;
  if (Array.isArray(a) !== Array.isArray(b)) return false;
  if (Array.isArray(a) && Array.isArray(b))
    return a.length === b.length && a.every((x, i) => sameJson(x, b[i]));
  const ka = Object.keys(a as object);
  const kb = Object.keys(b as object);
  return (
    ka.length === kb.length &&
    ka.every((k) => k in (b as object) && sameJson((a as Prefs)[k], (b as Prefs)[k]))
  );
}

/**
 * Merges the account's document into this device's preferences. Returns the
 * new sync state, the synced preferences this device should now hold, and
 * whether there are changes to save.
 */
export function mergeServer(
  state: SyncState | undefined,
  user: number,
  server: ServerPrefs,
  local: Prefs,
): { state: SyncState; local: Prefs; push: boolean } {
  if (!state || state.user !== user) {
    // A device new to this account. An account without a document takes
    // this device's preferences; otherwise the account's apply.
    if (server.version === 0) {
      // These are another account's (trusted sites, Spotlight, shortcuts…):
      // a new account here starts from the defaults, not with them.
      if (state?.user !== undefined) {
        return { state: { user, version: 0, base: {}, pending: [] }, local: {}, push: false };
      }
      const pending = Object.keys(local);
      return { state: { user, version: 0, base: {}, pending }, local, push: pending.length > 0 };
    }
    return {
      state: { user, version: server.version, base: server.prefs, pending: [] },
      local: { ...server.prefs },
      push: false,
    };
  }
  // A change made here survives when the account still has the value this
  // device last saw for it, or the one it last sent (a save whose answer was
  // lost: its own); when another device changed it too, theirs wins.
  const sent = state.sent;
  const kept = state.pending.filter(
    (k) =>
      sameJson(server.prefs[k], state.base[k]) || (sent !== undefined && sameJson(server.prefs[k], sent[k])),
  );
  const next: Prefs = { ...server.prefs };
  for (const k of kept) {
    if (k in local) next[k] = local[k];
    else delete next[k];
  }
  return {
    state: { user, version: server.version, base: server.prefs, pending: kept },
    local: next,
    push: kept.length > 0,
  };
}

/** The document to save: the last one seen plus this device's changes. */
export function documentToSave(state: SyncState, local: Prefs): Prefs {
  const doc: Prefs = { ...state.base };
  for (const k of state.pending) {
    if (k in local) doc[k] = local[k];
    else delete doc[k];
  }
  return doc;
}

/** After a save: what is still pending (changed again while it was saving). */
export function afterSave(state: SyncState, sent: Prefs, saved: ServerPrefs, local: Prefs): SyncState {
  return {
    user: state.user,
    version: saved.version,
    base: saved.prefs,
    pending: state.pending.filter((k) => !sameJson(local[k], sent[k])),
  };
}

// ── The running sync ─────────────────────────────────────────────────────

type SyncStatus = "idle" | "syncing" | "offline" | "error";
/** For Settings: whether preferences are saved to the account. */
const [syncStatus, setSyncStatus] = createSignal<SyncStatus>("idle");
const [syncError, setSyncError] = createSignal<string>();

export { syncError, syncStatus };

let user: number | undefined;
let current: Promise<void> | undefined;
let again = false;
let wantPull = false;
let timer: ReturnType<typeof setTimeout> | undefined;

/** Applies merged values here (without sending them back). */
function applyLocal(next: Prefs): void {
  const current = syncedPrefs();
  for (const [k, v] of Object.entries(next)) if (!sameJson(current[k], v)) applyRemotePref(k, v);
  for (const k of Object.keys(current)) if (!(k in next)) applyRemotePref(k, undefined);
}

async function load(): Promise<ServerPrefs> {
  const doc = await unwrap(api.GET("/api/v1/account/preferences"));
  return { prefs: doc.prefs, version: doc.version };
}

/** One round: load and merge (when asked or after a conflict), then save. */
async function round(pull: boolean): Promise<void> {
  const me = user;
  if (me === undefined) return;
  let needPull = pull;
  for (let attempt = 0; attempt < 4; attempt++) {
    let state = readSyncState();
    if (needPull || !state || state.user !== me) {
      const merged = mergeServer(state, me, await load(), syncedPrefs());
      if (user !== me) return;
      writeSyncState(merged.state);
      applyLocal(merged.local);
      state = merged.state;
      if (!merged.push) return;
    }
    if (state.pending.length === 0) return;
    const sent = documentToSave(state, syncedPrefs());
    // Kept until the answer is in (SyncState `sent`).
    state = { ...state, sent };
    writeSyncState(state);
    try {
      const saved = await unwrap(
        api.PUT("/api/v1/account/preferences", { body: { prefs: sent, version: state.version } }),
      );
      if (user !== me) return;
      // Re-read: preferences may have changed while saving.
      const now = readSyncState() ?? state;
      writeSyncState(afterSave(now, sent, saved, syncedPrefs()));
      return;
    } catch (err) {
      // Another device saved first: load theirs, merge, try again.
      if (err instanceof ApiError && err.status === 409) {
        needPull = true;
        continue;
      }
      throw err;
    }
  }
}

/** Starts a sync (or asks the running one to go again); resolves when idle. */
function run(pull: boolean): Promise<void> {
  wantPull ||= pull;
  if (current) {
    again = true;
    return current;
  }
  current = loop().finally(() => {
    current = undefined;
  });
  return current;
}

async function loop(): Promise<void> {
  setSyncStatus("syncing");
  try {
    do {
      again = false;
      const p = wantPull;
      wantPull = false;
      await round(p);
    } while (again);
    setSyncStatus("idle");
    setSyncError(undefined);
  } catch (err) {
    if (err instanceof ApiError && err.status === 0) setSyncStatus("offline");
    else {
      setSyncStatus("error");
      setSyncError(err instanceof Error ? err.message : String(err));
    }
  }
}

/** Loads the account's preferences and merges them in (events, reconnects). */
export function pullPrefs(version?: number): void {
  if (user === undefined) return;
  // An event about the version this device already has (its own save).
  if (version !== undefined && version <= (readSyncState()?.version ?? 0)) return;
  void run(true);
}

/** Runs a sync round now and resolves when it is done (tests). */
export function syncPrefsNow(pull = false): Promise<void> {
  return run(pull);
}

const onOnline = () => pullPrefs();

/** Starts syncing for the signed-in user; returns a function that stops it. */
export function startPrefSync(userId: number): () => void {
  user = userId;
  setPendingHook(() => {
    clearTimeout(timer);
    // Coalesces a burst (a slider, typing) into one save.
    timer = setTimeout(() => void run(false), 700);
  });
  if (typeof window !== "undefined") window.addEventListener("online", onOnline);
  void run(true);
  return () => {
    user = undefined;
    clearTimeout(timer);
    setPendingHook(undefined);
    if (typeof window !== "undefined") window.removeEventListener("online", onOnline);
  };
}
