// Where people stopped each episode, synced to the account
// (`/api/v1/entries/{id}/playback`), so it resumes on any device and lists
// can mark episodes "Played". A copy stays on this device (`device.playback`)
// for offline use: saves that couldn't reach the server are kept as
// "dirty" and sent again when the network is back.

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
}

/** Closer than this to the end counts as played (seconds). */
export const NEAR_END = 5;
/** Positions this close to the start aren't worth resuming (seconds). */
export const MIN_RESUME = 2;
/** How often to save while playing (ms). */
export const SAVE_EVERY_MS = 10_000;
/** How many episodes the device copy keeps. */
const CACHE_MAX = 300;
const CACHE = "device.playback";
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

/** The newer of two states (a dirty local save wins a tie). */
export function newer(a: PlaybackState | undefined, b: PlaybackState | undefined): PlaybackState | undefined {
  if (!a) return b;
  if (!b) return a;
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

function readCache(): Map<number, PlaybackState> {
  const raw = readPref(CACHE);
  const out = new Map<number, PlaybackState>();
  if (raw && typeof raw === "object") {
    for (const [id, s] of Object.entries(raw)) {
      if (isState(s) && Number.isInteger(Number(id)))
        out.set(Number(id), { ...s, updatedAt: s.updatedAt || 0 });
    }
  }
  return out;
}

const [states, setStates] = createSignal<ReadonlyMap<number, PlaybackState>>(readCache());

function writeCache(map: ReadonlyMap<number, PlaybackState>): void {
  const newest = [...map.entries()].sort((a, b) => b[1].updatedAt - a[1].updatedAt).slice(0, CACHE_MAX);
  writePref(CACHE, Object.fromEntries(newest));
}

function put(id: number, state: PlaybackState | undefined): void {
  const next = new Map(states());
  if (state) next.set(id, state);
  else next.delete(id);
  setStates(next);
  writeCache(next);
}

/** Merges states from the server, keeping newer ones saved here. */
function merge(incoming: readonly [number, PlaybackState][]): void {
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

let recent: Promise<void> | undefined;

/**
 * Loads the recently played episodes once (lists call it when they show
 * episodes), and sends what this device saved offline or before sync.
 */
export function ensurePlayback(): Promise<void> {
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
  const list = await unwrap(api.GET("/api/v1/playback", { params: { query: { limit: 500 } } }));
  merge(list.items.map((p) => [p.entry_id, fromServer(p)] as [number, PlaybackState]));
}

/** Loads one entry's playback from the server (merged with this device's). */
export async function fetchPlayback(entryId: number): Promise<PlaybackState | undefined> {
  try {
    const p = await unwrap(api.GET("/api/v1/entries/{id}/playback", { params: { path: { id: entryId } } }));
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
  const position = Math.max(0, Number.isFinite(save.position) ? save.position : 0);
  const duration =
    save.duration && Number.isFinite(save.duration) && save.duration > 0 ? save.duration : undefined;
  const state: PlaybackState = {
    position,
    duration: duration ?? states().get(entryId)?.duration,
    completed: save.completed,
    updatedAt: Date.now(),
    dirty: true,
  };
  put(entryId, position <= 0 && !save.completed ? { ...state, position: 0 } : state);
  await send(entryId, state, options.keepalive ?? false);
}

async function send(entryId: number, state: PlaybackState, keepalive: boolean): Promise<void> {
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
    // save came in meanwhile.
    const current = states().get(entryId);
    if (current?.dirty && current.updatedAt === state.updatedAt)
      put(entryId, saved.updated_at ? fromServer(saved) : { ...current, dirty: false });
  } catch (err) {
    // The entry is gone or not ours: forget it. Otherwise keep it dirty.
    const status = (err as { status?: number }).status;
    if (status === 404 || status === 422) put(entryId, undefined);
  }
}

/** Sends saves that didn't reach the server (offline at the time). */
export async function flushDirty(): Promise<void> {
  for (const [id, s] of states()) if (s.dirty) await send(id, s, false);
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
  setStates(new Map());
}
