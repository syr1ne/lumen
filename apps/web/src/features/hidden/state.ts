// Hidden feeds on this page (ADR 0018): unlocking and locking, the idle
// lock, and forgetting what was loaded while they were unlocked.
//
// The server is the authority: it leaves hidden feeds out of every answer
// unless the session unlocked them, and locks them after ten minutes
// without a request. This page also locks after ten minutes without
// input, keeps the server's window open while someone is active, and
// treats a new run of the app (a new tab, a restart) as locked: the unlock
// belongs to the page that made it (sessionStorage), or to another open
// tab that still holds it (asked over a BroadcastChannel).

import type { QueryClient } from "@tanstack/solid-query";
import { createSignal } from "solid-js";
import { api, type Library, unwrap } from "../../api/client";
import { keys, type TimelineFilter } from "../../api/queries";
import { isHiddenSub } from "../library/tree";
import { episode, stop } from "../media/player";
import {
  hiddenUnlocked,
  noteHiddenLocked,
  noteHiddenStatusKnown,
  noteHiddenUnlocked,
  onHiddenLocked,
} from "./lock";

/** Hidden feeds have a password of their own (else the account's unlocks them). */
const [separatePassword, setSeparatePassword] = createSignal(false);

export { separatePassword };
/** The unlock dialog, while open; `go` opens the Hidden tab once unlocked. */
export const [unlockDialog, setUnlockDialog] = createSignal<{ go: boolean }>();

/** How long hidden feeds stay unlocked without input (the server's idle window). */
let idleMs = 600_000;
/** Keep the server's window open at most this often while someone is active. */
const PING_MS = 120_000;
/** Tell the other tabs someone is active here at most this often. */
const SHARE_MS = 30_000;
/** This page unlocked hidden feeds (sessionStorage: gone when the tab or app closes). */
const MARK = "lumen.hidden";
const CHANNEL = "lumen-hidden";

type Status = { unlocked: boolean; separate_password: boolean; idle_secs: number };

/** Whether hidden feeds should lock now: no input for `idle` ms. */
export function idleExpired(lastActivity: number, now: number, idle: number): boolean {
  return now - lastActivity >= idle;
}

/**
 * What a page that just started does with the server's answer: keep an
 * unlock it (or another open tab) made, else lock it (a closed tab or a
 * restarted app doesn't keep hidden feeds unlocked).
 */
export function bootDecision(
  serverUnlocked: boolean,
  mine: boolean,
  otherTab: boolean,
): "keep" | "lock" | "none" {
  if (!serverUnlocked) return "none";
  return mine || otherTab ? "keep" : "lock";
}

function marked(): boolean {
  try {
    return sessionStorage.getItem(MARK) === "1";
  } catch {
    return false;
  }
}

function mark(on: boolean): void {
  try {
    if (on) sessionStorage.setItem(MARK, "1");
    else sessionStorage.removeItem(MARK);
  } catch {
    // Private mode: the page simply won't remember.
  }
}

let client: QueryClient | undefined;
let lastActivity = Date.now();
let lastPing = 0;

function applyStatus(s: Status): void {
  setSeparatePassword(s.separate_password);
  idleMs = Math.max(60, s.idle_secs) * 1000;
}

/** Shows hidden feeds on this page (the server just said they are unlocked). */
function adopt(): void {
  mark(true);
  lastActivity = Date.now();
  lastPing = Date.now();
  if (hiddenUnlocked()) return;
  noteHiddenUnlocked();
  // The library again, now with hidden feeds.
  void client?.invalidateQueries({ queryKey: keys.library });
}

/** Forgets everything loaded while hidden feeds were unlocked. */
function forget(qc: QueryClient): void {
  mark(false);
  // An episode of a hidden feed doesn't keep playing (or showing) either.
  const raw = qc.getQueryData<Library>(keys.library);
  const playingFeed = episode()?.feedId;
  if (raw?.subscriptions.some((s) => s.feed_id === playingFeed && isHiddenSub(raw, s))) stop();
  void qc.resetQueries({
    queryKey: keys.allEntries,
    predicate: (q) => (q.queryKey[1] as TimelineFilter | undefined)?.hidden === true,
  });
  void qc.resetQueries({ queryKey: keys.allEntryDetails });
  void qc.resetQueries({ queryKey: ["highlights"] });
  void qc.resetQueries({ queryKey: keys.library });
}

/** Asks the server whether hidden feeds are unlocked for this session. */
async function fetchStatus(): Promise<Status> {
  const s = await unwrap(api.GET("/api/v1/account/hidden"));
  applyStatus(s);
  return s;
}

/** Unlocks hidden feeds with the account password, or their own. */
export async function unlockHidden(password: string): Promise<void> {
  const s = await unwrap(api.POST("/api/v1/account/hidden/unlock", { body: { password } }));
  applyStatus(s);
  if (s.unlocked) adopt();
}

/** Locks hidden feeds again (here and in the server's session). */
export async function lockHidden(): Promise<void> {
  noteHiddenLocked();
  mark(false);
  await unwrap(api.POST("/api/v1/account/hidden/lock")).catch(() => {});
}

/** Sets, changes or (with `null`) removes the separate password. */
export async function setHiddenPassword(current: string, next: string | null): Promise<void> {
  applyStatus(await unwrap(api.PUT("/api/v1/account/hidden/password", { body: { current, new: next } })));
}

/** The server said something changed (`hidden_changed`, possibly another tab): follow it. */
export async function refreshHiddenStatus(): Promise<void> {
  const s = await fetchStatus().catch(() => undefined);
  if (!s) return;
  if (!s.unlocked) noteHiddenLocked();
  else if (!hiddenUnlocked()) adopt();
}

/** Asks other open tabs whether they hold hidden feeds unlocked (a short wait). */
function askOtherTabs(channel: BroadcastChannel | undefined): Promise<boolean> {
  if (!channel) return Promise.resolve(false);
  return new Promise((resolve) => {
    const timer = setTimeout(() => {
      channel.removeEventListener("message", onMessage);
      resolve(false);
    }, 300);
    const onMessage = (e: MessageEvent) => {
      if (e.data !== "unlocked") return;
      clearTimeout(timer);
      channel.removeEventListener("message", onMessage);
      resolve(true);
    };
    channel.addEventListener("message", onMessage);
    channel.postMessage("ask");
  });
}

/**
 * Starts hidden-feeds handling for a signed-in page: the status at start,
 * the idle lock and keeping the server's window open. Returns a function
 * that stops it.
 */
export function startHidden(qc: QueryClient): () => void {
  client = qc;
  const stopForget = onHiddenLocked(() => forget(qc));
  const channel = typeof BroadcastChannel === "undefined" ? undefined : new BroadcastChannel(CHANNEL);
  const answer = (e: MessageEvent) => {
    if (e.data === "ask" && hiddenUnlocked()) channel?.postMessage("unlocked");
    // Someone is reading in another tab: this idle one mustn't lock the
    // session's hidden feeds (that locks them for every tab).
    if (e.data === "active") lastActivity = Date.now();
  };
  channel?.addEventListener("message", answer);

  void (async () => {
    const s = await fetchStatus().catch(() => undefined);
    if (s?.unlocked) {
      const decision = bootDecision(s.unlocked, marked(), marked() ? false : await askOtherTabs(channel));
      if (decision === "keep") adopt();
      else if (decision === "lock") await unwrap(api.POST("/api/v1/account/hidden/lock")).catch(() => {});
    }
    noteHiddenStatusKnown(true);
  })();

  let lastShared = 0;
  const active = () => {
    lastActivity = Date.now();
    if (hiddenUnlocked() && lastActivity - lastShared > SHARE_MS) {
      lastShared = lastActivity;
      channel?.postMessage("active");
    }
    if (hiddenUnlocked() && lastActivity - lastPing > PING_MS) {
      lastPing = lastActivity;
      void refreshHiddenStatus();
    }
  };
  const events = ["pointerdown", "keydown", "wheel", "touchstart"] as const;
  for (const name of events) window.addEventListener(name, active, { capture: true, passive: true });
  const timer = setInterval(() => {
    if (hiddenUnlocked() && idleExpired(lastActivity, Date.now(), idleMs)) void lockHidden();
  }, 15_000);
  return () => {
    stopForget();
    // Signed out (the session and its unlock are gone).
    noteHiddenLocked();
    noteHiddenStatusKnown(false);
    mark(false);
    clearInterval(timer);
    for (const name of events) window.removeEventListener(name, active, { capture: true });
    channel?.removeEventListener("message", answer);
    channel?.close();
    client = undefined;
  };
}
