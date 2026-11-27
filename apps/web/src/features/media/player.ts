// The podcast player: one <audio> element for the whole app, so playback
// continues while people browse. Positions are remembered per episode on
// this device.

import { createSignal } from "solid-js";
import { readPref, writePref } from "../../lib/storage";

export interface Episode {
  entryId: number;
  title: string;
  feedTitle: string;
  src: string;
}

const [episode, setEpisode] = createSignal<Episode>();
const [playing, setPlaying] = createSignal(false);
const [time, setTime] = createSignal(0);
const [duration, setDuration] = createSignal(0);
const [rate, setRateSignal] = createSignal(1);

export { duration, episode, playing, rate, time };

let audio: HTMLAudioElement | undefined;

/** Remembered positions, newest last, kept to 200 episodes. */
function positions(): Record<string, number> {
  const saved = readPref("positions");
  return saved && typeof saved === "object" ? (saved as Record<string, number>) : {};
}

function savePosition(entryId: number, seconds: number) {
  const all = positions();
  delete all[entryId];
  all[entryId] = Math.floor(seconds);
  const keys = Object.keys(all);
  for (const k of keys.slice(0, Math.max(0, keys.length - 200))) delete all[k];
  writePref("positions", all);
}

function element(): HTMLAudioElement {
  if (audio) return audio;
  audio = new Audio();
  audio.preload = "metadata";
  audio.addEventListener("timeupdate", () => {
    setTime(audio?.currentTime ?? 0);
    const ep = episode();
    // Every ~5 s is enough to resume close to where you stopped.
    if (ep && Math.floor(audio?.currentTime ?? 0) % 5 === 0)
      savePosition(ep.entryId, audio?.currentTime ?? 0);
  });
  audio.addEventListener("durationchange", () => setDuration(audio?.duration || 0));
  audio.addEventListener("play", () => setPlaying(true));
  audio.addEventListener("pause", () => setPlaying(false));
  audio.addEventListener("ended", () => {
    setPlaying(false);
    const ep = episode();
    if (ep) savePosition(ep.entryId, 0);
  });
  return audio;
}

/** Plays an episode (resuming where it was left) or toggles the current one. */
export function play(ep: Episode): void {
  const a = element();
  if (episode()?.entryId === ep.entryId) {
    if (a.paused) void a.play();
    else a.pause();
    return;
  }
  const current = episode();
  if (current) savePosition(current.entryId, a.currentTime);
  setEpisode(ep);
  a.src = ep.src;
  a.playbackRate = rate();
  const resume = positions()[ep.entryId];
  if (resume) a.currentTime = resume;
  void a.play();
}

export function toggle(): void {
  const a = element();
  if (!episode()) return;
  if (a.paused) void a.play();
  else a.pause();
}

export function seek(seconds: number): void {
  const a = element();
  a.currentTime = Math.max(0, Math.min(seconds, a.duration || seconds));
  setTime(a.currentTime);
}

export const skip = (delta: number) => seek(element().currentTime + delta);

export function setRate(next: number): void {
  setRateSignal(next);
  element().playbackRate = next;
}

export function stop(): void {
  const a = element();
  const ep = episode();
  if (ep) savePosition(ep.entryId, a.currentTime);
  a.pause();
  a.removeAttribute("src");
  setEpisode(undefined);
}
