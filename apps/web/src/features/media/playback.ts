// Where people stopped each episode, synced to the account
// (`/api/v1/entries/{id}/playback`), so it resumes on any device and lists
// can mark episodes "Played". A copy stays on this device for offline use,
// one per account (`device.playback.<user id>`): saves that couldn't reach
// the server are kept as "dirty" and sent again when the network is back,
// only ever to the account that made them.

import { createSignal } from "solid-js";
import { api, type Schemas, unwrap } from "../../api/client";
import { readPref, removePref, writePref } from "../../lib/storage";

export interface PlaybackState {
  position: number;
  duration?: number | undefined;
  completed: boolean;
  /** When it was saved (ms since the epoch); 0 when never. */
  updatedAt: number;
  /** Saved here but not on the server yet. */
  dirty?: boolean | undefined;
  /**
   * An unsent save: when the server's copy it was made over was saved (the
   * server's clock; 0 when there was none). A server copy saved after that
   * came from another device later, and wins.
   */
  base?: number | undefined;
}

/** Closer than this to the end counts as played (seconds). */
const NEAR_END = 5;
/** Positions this close to the start aren't worth resuming (seconds). */
export const MIN_RESUME = 2;
/** How often to save while playing (ms). */
const SAVE_EVERY_MS = 10_000;
/** How many episodes the device copy keeps. */
const CACHE_MAX = 300;
/** The device copy of one account's positions. */
const cacheKey = (user: number) => `device.playback.${user}`;
/** The device copy from before it was kept per account: whose it was isn't known. */
const UNOWNED = "device.playback";
/** Positions saved per device before playback synced (an object of id → seconds). */
const LEGACY = "positions";

/** Whether `position` is at (or near) the end of an episode `duration` long. */
export function isNearEnd(position: number, duration: number | undefined): boolean {
  return !!duration && duration > 0 && duration - position < NEAR_END;
}

/**
 * Where to start an episode: where it stopped, unless it was played to the
 * end (it starts over), barely started, or stopped right at the end.
 */
export function resumeAt(state: PlaybackState | undefined, duration?: number): number {
  if (!state || state.completed) return 0;
  const length = duration && duration > 0 ? duration : state.duration;
  if (state.position < MIN_RESUME || isNearEnd(state.position, length)) return 0;
  return state.position;
}

/**
 * The newer of two states (a dirty local save wins a tie). An unsent save
 * that knows the server copy it was made over loses only to a copy saved
 * after that one, by the server's clock: this device's clock may be off.
 */
export function newer(a: PlaybackState | undefined, b: PlaybackState | undefined): PlaybackState | undefined {
  if (!a) return b;
  if (!b) return a;
  if (a.dirty && !b.dirty && a.base !== undefined) return b.updatedAt > a.base ? b : a;
  if (b.dirty && !a.dirty && b.base !== undefined) return a.updatedAt > b.base ? a : b;
  if (a.updatedAt === b.updatedAt) return a.dirty ? a : b;
  return a.updatedAt > b.updatedAt ? a : b;
}

/**
 * When to save while playing: at most every `every` ms, and only when the
 * position moved. Pauses, seeks and page hides save at once (`flush`).
 */
export class SaveThrottle {
  private last = Number.NEGATIVE_INFINITY;
  private lastPosition = Number.NaN;
  constructor(
    private readonly every = SAVE_EVERY_MS,
    private readonly now: () => number = Date.now,
  ) {}

  /** Whether a save is due for `position`; when it is, counts it as saved. */
  due(position: number): boolean {
    const t = this.now();
    if (t - this.last < this.every || Math.abs(position - this.lastPosition) < 1) return false;
    this.mark(position);
    return true;
  }

  /** Records a save made now (pause, seek, page hide). */
  mark(position: number): void {
    this.last = this.now();
    this.lastPosition = position;
  }

  /** Starts over (a new episode). */
  reset(position = Number.NaN): void {
    this.last = this.now();
    this.lastPosition = position;
  }
}

function fromServer(p: Schemas["Playback"]): PlaybackState {
  return {
    position: p.position_secs,
    duration: p.duration_secs ?? undefined,
    completed: p.completed,
    updatedAt: p.updated_at ? Date.parse(p.updated_at) : 0,
  };
}

function isState(v: unknown): v is PlaybackState {
  const s = v as Partial<PlaybackState> | null;
  return !!s && typeof s.position === "number" && typeof s.completed === "boolean";
}

function readCache(user: number): Map<number, PlaybackState> {
  const raw = readPref(cacheKey(user));
  const out = new Map<number, PlaybackState>();
  if (raw && typeof raw === "object") {
    for (const [id, s] of Object.entries(raw)) {
      if (isState(s) && Number.isInteger(Number(id)))
        out.set(Number(id), { ...s, updatedAt: s.updatedAt || 0 });
    }
  }
  return out;
}

/** The signed-in account whose positions these are (none while signed out). */
let owner: number | undefined;
const [states, setStates] = createSignal<ReadonlyMap<number, PlaybackState>>(new Map());
let recent: Promise<void> | undefined;
/** A list asked for the recent positions before an account was known. */
let wanted = false;

/**
 * Whose positions to show, keep and send: the signed-in account, or none
 * (signed out). Another account's are never shown or sent; they wait on
 * this device for that account.
 */
export function setPlaybackAccount(user: number | undefined): void {
  if (user === owner) return;
  owner = user;
  recent = undefined;
  setStates(user === undefined ? new Map() : readCache(user));
  if (user === undefined) return;
  removePref(UNOWNED);
  if (wanted) void ensurePlayback();
}

/**
 * Keeps `user` the account whose positions are shown and sent until the
 * returned function is called (`whileSignedIn` calls it as soon as another
 * tab signs out or in as someone else): from then on nothing of theirs is
 * sent, even when the connection comes back before the session is checked
 * again, since the cookie may already be the next account's.
 */
export function playbackSignedIn(user: number): () => void {
  setPlaybackAccount(user);
  return () => {
    if (owner === user) setPlaybackAccount(undefined);
  };
}

function writeCache(map: ReadonlyMap<number, PlaybackState>): void {
  if (owner === undefined) return;
  const newest = [...map.entries()].sort((a, b) => b[1].updatedAt - a[1].updatedAt).slice(0, CACHE_MAX);
  writePref(cacheKey(owner), Object.fromEntries(newest));
}

function put(id: number, state: PlaybackState | undefined): void {
  if (owner === undefined) return;
  const next = new Map(states());
  if (state) next.set(id, state);
  else next.delete(id);
  setStates(next);
  writeCache(next);
}

/** Merges states from the server, keeping newer ones saved here. */
function merge(incoming: readonly [number, PlaybackState][]): void {
  if (owner === undefined) return;
  const next = new Map(states());
  for (const [id, s] of incoming) {
    const kept = newer(next.get(id), s);
    if (kept) next.set(id, kept);
  }
  setStates(next);
  writeCache(next);
}

/** An entry's playback, as far as this device knows (reactive). */
export function playbackOf(entryId: number): PlaybackState | undefined {
  return states().get(entryId);
}

/**
 * Loads the recently played episodes once (lists call it when they show
 * episodes), and sends what this device saved offline or before sync.
 */
export function ensurePlayback(): Promise<void> {
  if (owner === undefined) {
    wanted = true;
    return Promise.resolve();
  }
  recent ??= (async () => {
    await migrateLegacy();
    await flushDirty();
    await reloadRecent();
  })().catch(() => {
    // Offline: the device copy serves; try again next time.
    recent = undefined;
  });
  return recent;
}

async function reloadRecent(): Promise<void> {
  const user = owner;
  const list = await unwrap(api.GET("/api/v1/playback", { params: { query: { limit: 500 } } }));
  if (owner !== user) return;
  merge(list.items.map((p) => [p.entry_id, fromServer(p)] as [number, PlaybackState]));
}

/** Loads one entry's playback from the server (merged with this device's). */
export async function fetchPlayback(entryId: number): Promise<PlaybackState | undefined> {
  const user = owner;
  if (user === undefined) return undefined;
  try {
    const p = await unwrap(api.GET("/api/v1/entries/{id}/playback", { params: { path: { id: entryId } } }));
    // Signed out or another account meanwhile: not this one's.
    if (owner !== user) return undefined;
    const server = fromServer(p);
    const local = states().get(entryId);
    // Forgotten on the server (position 0) and nothing newer here.
    if (!p.updated_at && !local?.dirty) {
      if (local) put(entryId, undefined);
      return undefined;
    }
    merge([[entryId, server]]);
  } catch {
    // Offline: what this device has.
  }
  return states().get(entryId);
}

/**
 * Saves where an episode is: here at once, then on the server. `keepalive`
 * lets the request finish while the page goes away (browsers only).
 */
export async function savePlayback(
  entryId: number,
  save: { position: number; duration?: number | undefined; completed: boolean },
  options: { keepalive?: boolean } = {},
): Promise<void> {
  if (owner === undefined) return;
  const position = Math.max(0, Number.isFinite(save.position) ? save.position : 0);
  const duration =
    save.duration && Number.isFinite(save.duration) && save.duration > 0 ? save.duration : undefined;
  const before = states().get(entryId);
  const state: PlaybackState = {
    position,
    duration: duration ?? before?.duration,
    completed: save.completed,
    updatedAt: Date.now(),
    dirty: true,
    base: before?.dirty ? before.base : (before?.updatedAt ?? 0),
  };
  put(entryId, position <= 0 && !save.completed ? { ...state, position: 0 } : state);
  await send(entryId, state, options.keepalive ?? false);
}

async function send(entryId: number, state: PlaybackState, keepalive: boolean): Promise<void> {
  const user = owner;
  if (user === undefined) return;
  try {
    const saved = await unwrap(
      api.PUT("/api/v1/entries/{id}/playback", {
        params: { path: { id: entryId } },
        body: {
          position_secs: Math.min(state.position, 604_800),
          duration_secs: state.duration ?? null,
          completed: state.completed,
        },
        ...(keepalive ? { keepalive: true } : {}),
      }),
    );
    // Saved: the server's copy (its clock) replaces ours, unless a newer
    // save came in meanwhile (or another account signed in: its copy is
    // another one, and this save stays dirty in the first account's).
    if (owner !== user) return;
    const current = states().get(entryId);
    if (current?.dirty && current.updatedAt === state.updatedAt)
      put(entryId, saved.updated_at ? fromServer(saved) : { ...current, dirty: false });
  } catch (err) {
    // The entry is gone or not ours: forget it. Otherwise keep it dirty.
    const status = (err as { status?: number }).status;
    if (owner === user && (status === 404 || status === 422)) put(entryId, undefined);
  }
}

/**
 * Sends saves that didn't reach the server (offline at the time), unless
 * another device saved that episode since: its later position stays.
 */
async function flushDirty(): Promise<void> {
  const user = owner;
  for (const [id, s] of states()) {
    if (owner !== user) return;
    if (!s.dirty) continue;
    await fetchPlayback(id);
    const now = states().get(id);
    if (owner === user && now?.dirty) await send(id, now, false);
  }
}

/** Positions from before sync (`positions`, per device): added to the account once. */
async function migrateLegacy(): Promise<void> {
  const old = readPref(LEGACY);
  if (!old || typeof old !== "object") return;
  const items = Object.entries(old as Record<string, unknown>)
    .map(([id, pos]) => ({ entry_id: Number(id), position_secs: Number(pos) }))
    .filter((x) => Number.isInteger(x.entry_id) && Number.isFinite(x.position_secs) && x.position_secs > 0)
    .slice(-500);
  if (items.length > 0) await unwrap(api.POST("/api/v1/playback/import", { body: { items } }));
  removePref(LEGACY);
}

/** Another device saved: reload that entry (or everything for a bulk change). */
export function onPlaybackChanged(entryId?: number): void {
  // Nothing loaded yet (no episodes shown): nothing to refresh.
  if (!recent) return;
  if (entryId === undefined) void reloadRecent().catch(() => {});
  else void fetchPlayback(entryId);
}

if (typeof window !== "undefined") window.addEventListener("online", () => void flushDirty());

/** Forgets the device copy (tests). */
export function resetPlaybackForTests(): void {
  recent = undefined;
  owner = undefined;
  wanted = false;
  setStates(new Map());
}
