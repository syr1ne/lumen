// The podcast player: one <audio> element for the whole app, so playback
// continues while people browse. Where each episode stopped is saved to the
// account (playback.ts) on pause, once a seek settles, every few seconds
// while playing and when the page is hidden, so it resumes on any device.
// The OS media controls (Media Session: media keys, lock screen,
// headphones) drive it too.

import type { QueryClient } from "@tanstack/solid-query";
import { createSignal } from "solid-js";
import type { EntrySummary, Library } from "../../api/client";
import { fetchEntry, keys, setEntryState } from "../../api/queries";
import { isDesktop } from "../../api/transport";
import { toast } from "../../components/Toasts";
import { t } from "../../i18n";
import { safeUrl } from "../../lib/html";
import {
  markReadOnOpen,
  playerRate,
  playerVolume,
  setPlayerRate,
  setPlayerVolume,
  skipBack,
  skipForward,
} from "../../lib/prefs";
import { openNow } from "../reader/links";
import { audioOf, imageSrc, thumbnailOf } from "./media";
import { fetchPlayback, isNearEnd, playbackOf, resumeAt, SaveThrottle, savePlayback } from "./playback";

interface Episode {
  entryId: number;
  /** The entry's feed (a hidden feed's episode stops when hidden feeds lock). */
  feedId?: number | undefined;
  title: string;
  feedTitle: string;
  src: string;
  /** Artwork: the episode's picture or the feed's logo. */
  image?: string | undefined;
  /** The length the feed gives, until the file says. */
  duration?: number | undefined;
}

/** The speed button's cycle (as legacy). */
const RATES = [1, 1.25, 1.5, 1.75, 2, 0.75] as const;

const [episode, setEpisode] = createSignal<Episode>();
const [playing, setPlaying] = createSignal(false);
const [time, setTime] = createSignal(0);
const [duration, setDuration] = createSignal(0);
/** Waiting for data (the play button shows it). */
const [buffering, setBuffering] = createSignal(false);
const [muted, setMuted] = createSignal(false);
/** The file couldn't be played. */
const [failed, setFailed] = createSignal(false);
/** The full-screen player is open. */
const [expanded, setExpanded] = createSignal(false);

export { buffering, duration, episode, expanded, failed, muted, playing, setExpanded, time };
export const rate = playerRate;
export const volume = playerVolume;

let audio: HTMLAudioElement | undefined;
const throttle = new SaveThrottle();
/** Where to start once the file's metadata has loaded. */
let pendingSeek: number | undefined;
let metadataLoaded = false;
/** The person moved the position since this episode started (a late server answer mustn't). */
let userSeeked = false;
/** The next `seeked` is our own resume, not worth a save. */
let resuming = false;
/** Seeks are saved once they settle: dragging the position seeks at every step. */
let seekSave: ReturnType<typeof setTimeout> | undefined;
const SEEK_SAVE_MS = 600;
/**
 * Where this episode was last saved, or resumed from (what the account
 * already has); undefined until it starts.
 */
let savedAt: number | undefined;

const finite = (n: number) => (Number.isFinite(n) && n > 0 ? n : undefined);

/** Saves where the current episode is (here and to the account). */
function save(options: { completed?: boolean; keepalive?: boolean } = {}): void {
  clearTimeout(seekSave);
  seekSave = undefined;
  const ep = episode();
  const a = audio;
  if (!ep || !a) return;
  // Until the file's metadata loads (and the resume point applies), the
  // position means nothing.
  if (!metadataLoaded) return;
  const length = finite(a.duration) ?? ep.duration;
  const position = a.currentTime;
  const completed = options.completed === true || isNearEnd(position, length);
  throttle.mark(position);
  savedAt = position;
  void savePlayback(
    ep.entryId,
    { position: completed ? (length ?? position) : position, duration: length, completed },
    { keepalive: options.keepalive === true && !isDesktop() },
  );
}

/**
 * Saves unless nothing moved: within a second of where it was last saved
 * or resumed from. Hiding the page, closing the player or starting another
 * episode would otherwise save that old position again, over a later one
 * another device saved meanwhile (and closing a tab, which hides it and
 * then leaves it, would save twice).
 */
function saveIfMoved(options: { keepalive?: boolean } = {}): void {
  const a = audio;
  if (!a) return;
  const moved = seekSave !== undefined || savedAt === undefined || Math.abs(a.currentTime - savedAt) >= 1;
  if (moved) save(options);
}

function element(): HTMLAudioElement {
  if (audio) return audio;
  const a = new Audio();
  audio = a;
  a.preload = "metadata";
  a.volume = playerVolume();
  a.addEventListener("loadedmetadata", () => {
    metadataLoaded = true;
    const d = finite(a.duration);
    if (d) setDuration(d);
    if (pendingSeek !== undefined && (!d || pendingSeek < d)) {
      resuming = true;
      a.currentTime = pendingSeek;
      setTime(pendingSeek);
      savedAt = pendingSeek;
    } else if (pendingSeek !== undefined && savedAt === pendingSeek) {
      // Past the file's end: it starts at 0, which isn't worth a save either.
      savedAt = 0;
    }
    pendingSeek = undefined;
    updatePositionState();
  });
  a.addEventListener("durationchange", () => {
    const d = finite(a.duration);
    if (d) setDuration(d);
    updatePositionState();
  });
  a.addEventListener("timeupdate", () => {
    setTime(a.currentTime);
    if (!a.paused && throttle.due(a.currentTime)) save();
  });
  a.addEventListener("play", () => {
    setPlaying(true);
    setFailed(false);
    sessionState("playing");
    pausePagePlayers();
  });
  a.addEventListener("pause", () => {
    setPlaying(false);
    setBuffering(false);
    sessionState("paused");
    if (!a.ended) save();
  });
  a.addEventListener("seeked", () => {
    updatePositionState();
    if (resuming) {
      resuming = false;
      return;
    }
    clearTimeout(seekSave);
    seekSave = setTimeout(save, SEEK_SAVE_MS);
  });
  a.addEventListener("ratechange", updatePositionState);
  a.addEventListener("waiting", () => setBuffering(true));
  a.addEventListener("playing", () => setBuffering(false));
  a.addEventListener("canplay", () => setBuffering(false));
  a.addEventListener("ended", () => {
    setPlaying(false);
    save({ completed: true });
  });
  a.addEventListener("error", () => {
    if (!episode()) return;
    setBuffering(false);
    setPlaying(false);
    setFailed(true);
    const src = safeUrl(episode()?.src);
    toast({
      title: t("player.error"),
      body: t("player.error_hint"),
      action: src ? () => openNow(src) : undefined,
    });
  });
  a.addEventListener("volumechange", () => setMuted(a.muted));
  // Leaving the page: save now, in a request that outlives it.
  if (typeof window !== "undefined") {
    window.addEventListener("pagehide", () => saveIfMoved({ keepalive: true }));
    document.addEventListener("visibilitychange", () => {
      if (document.visibilityState === "hidden") saveIfMoved({ keepalive: true });
    });
  }
  return a;
}

/**
 * Plays an episode, resuming where it stopped (on any device), or toggles
 * the current one. `startAt` plays from a time instead (a transcript line).
 */
export function play(ep: Episode, startAt?: number): void {
  const a = element();
  if (episode()?.entryId === ep.entryId) {
    if (startAt !== undefined) {
      seek(startAt);
      void a.play().catch(() => {});
    } else toggle();
    return;
  }
  if (episode()) saveIfMoved();
  setEpisode(ep);
  setFailed(false);
  setTime(0);
  setDuration(ep.duration ?? 0);
  setBuffering(true);
  metadataLoaded = false;
  userSeeked = false;
  resuming = false;
  pendingSeek = startAt ?? (resumeAt(playbackOf(ep.entryId), ep.duration) || undefined);
  savedAt = startAt === undefined ? (pendingSeek ?? 0) : undefined;
  throttle.reset();
  a.src = ep.src;
  a.defaultPlaybackRate = playerRate();
  a.playbackRate = playerRate();
  a.volume = playerVolume();
  installSession(a);
  sessionMetadata(ep);
  void a.play().catch(() => {
    // Refused (autoplay rules) or replaced by another episode; errors show
    // through the `error` event.
    setBuffering(false);
  });
  if (startAt !== undefined) return;
  // Another device may have played further: its position wins while this
  // one hasn't really started.
  void fetchPlayback(ep.entryId).then((server) => {
    if (episode()?.entryId !== ep.entryId || userSeeked) return;
    const at = resumeAt(server, finite(a.duration) ?? ep.duration);
    if (!metadataLoaded) pendingSeek = at || undefined;
    else if (at > 0 && Math.abs(a.currentTime - at) > 3 && a.currentTime < 15) {
      resuming = true;
      a.currentTime = at;
      setTime(at);
      savedAt = at;
    }
  });
}

/** Plays (or pauses) an entry's audio, marking it read when that setting is on. */
export function playEntry(
  qc: QueryClient,
  entry: Pick<EntrySummary, "id" | "title" | "feed_title" | "feed_id" | "media" | "read_at"> & {
    attachments?: unknown;
  },
  startAt?: number,
): boolean {
  const audioFile = audioOf(entry);
  if (!audioFile) return false;
  const logo = qc
    .getQueryData<Library>(keys.library)
    ?.subscriptions.find((s) => s.feed_id === entry.feed_id)?.image;
  const starting = episode()?.entryId !== entry.id;
  play(
    {
      entryId: entry.id,
      feedId: entry.feed_id,
      title: entry.title || t("entry.untitled"),
      feedTitle: entry.feed_title,
      src: audioFile.url,
      image: thumbnailOf(entry) ?? logo ?? undefined,
      duration: audioFile.duration,
    },
    startAt,
  );
  if (starting && !entry.read_at && markReadOnOpen())
    void setEntryState(qc, [entry.id], { read: true }).catch(() => {});
  return true;
}

/**
 * Plays an entry from a list: list rows don't carry attachments (where
 * podcast enclosures are), so the entry is loaded when needed.
 */
export async function playFromList(
  qc: QueryClient,
  entry: Pick<EntrySummary, "id" | "title" | "feed_title" | "feed_id" | "media" | "read_at"> & {
    attachments?: unknown;
  },
): Promise<boolean> {
  if (episode()?.entryId === entry.id) {
    toggle();
    return true;
  }
  if (playEntry(qc, entry)) return true;
  try {
    const full = await qc.fetchQuery({ queryKey: keys.entry(entry.id), queryFn: () => fetchEntry(entry.id) });
    if (playEntry(qc, full)) return true;
  } catch {
    // Not reachable: say there's nothing to play.
  }
  toast({ title: t("player.no_audio") });
  return false;
}

export function toggle(): void {
  const a = element();
  if (!episode()) return;
  if (a.paused) void a.play().catch(() => {});
  else a.pause();
}

export function seek(seconds: number): void {
  const a = element();
  const length = finite(a.duration) ?? duration();
  const to = Math.max(0, length ? Math.min(seconds, length) : seconds);
  userSeeked = true;
  pendingSeek = undefined;
  a.currentTime = to;
  setTime(to);
}

/** Jumps by `delta` seconds (the skip buttons use the saved amounts). */
const skip = (delta: number) => {
  if (episode()) seek(element().currentTime + delta);
};
export const skipBackward = () => skip(-skipBack());
export const skipAhead = () => skip(skipForward());

export function setRate(next: number): void {
  setPlayerRate(next);
  const a = element();
  a.defaultPlaybackRate = next;
  a.playbackRate = next;
}

/** The next speed in the cycle. */
export function nextRate(current: number): number {
  const i = RATES.findIndex((r) => Math.abs(r - current) < 0.01);
  return RATES[(i + 1) % RATES.length] ?? 1;
}

export function setVolume(next: number): void {
  const v = Math.max(0, Math.min(1, next));
  setPlayerVolume(v);
  const a = element();
  a.volume = v;
  if (v > 0 && a.muted) a.muted = false;
}

export function toggleMute(): void {
  const a = element();
  a.muted = !a.muted;
}

/**
 * Closes the player. The position is saved, unless `save` is false: the
 * signed-in account changed (here or in another tab), so a save would go
 * to the wrong account, or nowhere.
 */
export function stop(options: { save?: boolean } = {}): void {
  if (!episode()) return;
  const a = element();
  if (options.save === false) {
    clearTimeout(seekSave);
    seekSave = undefined;
  } else saveIfMoved();
  setEpisode(undefined);
  setExpanded(false);
  setPlaying(false);
  setBuffering(false);
  setFailed(false);
  pendingSeek = undefined;
  a.pause();
  a.removeAttribute("src");
  a.load();
  clearSession();
}

// ── One player with sound at a time ───────────────────────────────────────
// A video or audio on the page (an article's, the lightbox's, one in a
// feed's text) starting with sound pauses the podcast and the page's other
// players; the podcast starting pauses the page's. Muted ones (a frame
// picked from a video, a looping GIF) neither pause nor are paused.

/** Pauses the page's players that play with sound, except `keep`. */
function pausePagePlayers(keep?: EventTarget | null): void {
  if (typeof document === "undefined") return;
  for (const m of document.querySelectorAll<HTMLMediaElement>("video, audio")) {
    if (m !== keep && !m.paused && !m.muted) m.pause();
  }
}

if (typeof document !== "undefined") {
  // `play` doesn't bubble: heard on the way down.
  document.addEventListener(
    "play",
    (e) => {
      const m = e.target;
      if (!(m instanceof HTMLMediaElement) || m === audio || m.muted) return;
      pausePagePlayers(m);
      if (audio && !audio.paused) audio.pause();
    },
    true,
  );
}

// ── Media Session (OS media keys, lock screen, headphones) ────────────────
// The handlers are the player's only while it has an episode: set, they take
// the media keys from every other player on the page (an article's video).

function session(): MediaSession | undefined {
  return typeof navigator !== "undefined" && "mediaSession" in navigator ? navigator.mediaSession : undefined;
}

const ACTIONS: readonly MediaSessionAction[] = [
  "play",
  "pause",
  "seekbackward",
  "seekforward",
  "seekto",
  "stop",
];

function installSession(a: HTMLAudioElement): void {
  const s = session();
  if (!s) return;
  const handlers: [MediaSessionAction, MediaSessionActionHandler][] = [
    ["play", () => void a.play().catch(() => {})],
    ["pause", () => a.pause()],
    ["seekbackward", (d) => skip(-(d.seekOffset ?? skipBack()))],
    ["seekforward", (d) => skip(d.seekOffset ?? skipForward())],
    ["seekto", (d) => d.seekTime !== undefined && seek(d.seekTime)],
    ["stop", () => stop()],
  ];
  for (const [action, handler] of handlers) {
    try {
      s.setActionHandler(action, handler);
    } catch {
      // Browsers throw for actions they don't support.
    }
  }
}

function sessionMetadata(ep: Episode): void {
  const s = session();
  if (!s || typeof MediaMetadata === "undefined") return;
  const art = ep.image ? new URL(imageSrc(ep.image), location.href).href : undefined;
  s.metadata = new MediaMetadata({
    title: ep.title,
    artist: ep.feedTitle,
    ...(art ? { artwork: [{ src: art }] } : {}),
  });
}

function sessionState(state: MediaSessionPlaybackState): void {
  const s = session();
  if (s) s.playbackState = state;
}

function updatePositionState(): void {
  const s = session();
  const a = audio;
  const d = a ? finite(a.duration) : undefined;
  if (!s?.setPositionState || !a || !d) return;
  try {
    s.setPositionState({
      duration: d,
      position: Math.min(a.currentTime, d),
      playbackRate: a.playbackRate || 1,
    });
  } catch {
    // An out-of-range position while seeking: the next update fixes it.
  }
}

function clearSession(): void {
  const s = session();
  if (!s) return;
  s.metadata = null;
  s.playbackState = "none";
  for (const action of ACTIONS) {
    try {
      s.setActionHandler(action, null);
    } catch {
      // Not supported here: never set either.
    }
  }
}
