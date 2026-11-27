// Whether this session sees hidden feeds (ADR 0018). The server decides
// (an unlock lasts until locked, signed out or ten minutes idle); this
// signal follows what it said last, and anything that learns the session
// is locked (a 403 `hidden_locked`) says so here.

import { createSignal } from "solid-js";

const [unlocked, setUnlocked] = createSignal(false);
const [known, setKnown] = createSignal(false);

/** The page has asked the server at least once since it started (or signed in). */
export const hiddenStatusKnown = known;

/** Whether the page knows the server's answer yet. */
export function noteHiddenStatusKnown(isKnown: boolean): void {
  setKnown(isKnown);
}

/** Hidden feeds are unlocked for this session (as far as this page knows). */
export const hiddenUnlocked = unlocked;

const lockListeners = new Set<() => void>();

/** Runs `listener` whenever hidden feeds lock; returns a function that stops it. */
export function onHiddenLocked(listener: () => void): () => void {
  lockListeners.add(listener);
  return () => lockListeners.delete(listener);
}

/** The server unlocked hidden feeds for this session. */
export function noteHiddenUnlocked(): void {
  setUnlocked(true);
}

/** Hidden feeds are locked (on request, idle, or found out from an answer). */
export function noteHiddenLocked(): void {
  if (!unlocked()) return;
  setUnlocked(false);
  for (const listener of lockListeners) listener();
}
