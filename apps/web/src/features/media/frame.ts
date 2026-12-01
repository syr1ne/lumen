// A frame of the video as its picture, for video entries whose feed gives
// none (lu-lnk): a paused, muted `<video>` that loads only its metadata and
// the frame at `FRAME_AT` (the `#t=` fragment: WebKit paints nothing
// before playback without it), copied to a canvas (VideoFrame.tsx). The
// server has no video decoder; the browser fetches what the frame needs.

import type { EntrySummary } from "../../api/client";
import { proxyImages } from "../../lib/prefs";
import { attachmentsOf, isDirectVideo, snapWidth } from "./media";

/** Where the frame is taken, in seconds: past most fades from black; later costs more download (all of it from the keyframe before). */
export const FRAME_AT = 0.5;

/** Frames loading at once; the rest wait their turn (low-end machines, slow links). */
export const MAX_FRAME_LOADS = 3;

/** The widest a frame is kept at (device pixels). */
const MAX_STILL_WIDTH = 640;

/** The width to keep a frame at for a picture `cssWidth` wide (a thumbnail width, as for pictures). */
export function stillWidth(cssWidth: number, dpr: number): number {
  const px = Math.ceil((cssWidth > 0 ? cssWidth : 320) * (dpr > 0 ? dpr : 1));
  return Math.min(MAX_STILL_WIDTH, snapWidth(px));
}

/** A frame not shown by then is given up (the tile keeps its empty frame). */
export const FRAME_TIMEOUT_MS = 15_000;

interface NetworkInformation {
  saveData?: boolean;
  effectiveType?: string;
}

/** Whether loading video files for their frames is all right on this connection. */
function framesAllowed(): boolean {
  if (typeof navigator === "undefined") return true;
  const net = (navigator as Navigator & { connection?: NetworkInformation }).connection;
  if (net?.saveData) return false;
  return !(net?.effectiveType === "slow-2g" || net?.effectiveType === "2g");
}

/** The entry's first video file a browser plays itself (`http(s):` only). */
export function videoFileOf(e: Pick<EntrySummary, "media"> & { attachments?: unknown }): string | undefined {
  const web = (url: string) => /^https?:\/\//i.test(url);
  const media = Array.isArray(e.media) ? (e.media as unknown[]) : [];
  for (const raw of media) {
    const m = raw as { kind?: unknown; url?: unknown; mime?: string | null } | null;
    if (m?.kind === "video" && typeof m.url === "string" && web(m.url) && isDirectVideo(m.url, m.mime))
      return m.url;
  }
  return attachmentsOf({ attachments: e.attachments }).find(
    (a) => a.rel !== "transcript" && web(a.url) && isDirectVideo(a.url, a.mime),
  )?.url;
}

/**
 * The video file whose frame stands in for an entry's picture, when it has
 * none to show (`picture` undefined: none in the feed, or it failed to
 * load). None while pictures load through the server (the video host would
 * see the reader's address) or the connection asks to save data.
 */
export function frameOf(
  e: Pick<EntrySummary, "media"> & { attachments?: unknown },
  picture: string | undefined,
): string | undefined {
  if (picture || proxyImages() || !framesAllowed()) return undefined;
  return videoFileOf(e);
}

/** The file's address for its frame: `#t=` makes the browser fetch and paint that moment. */
export function frameSrc(url: string, at = FRAME_AT): string {
  return `${url.split("#")[0]}#t=${at}`;
}

let loading = 0;
const waiting: Array<() => void> = [];

function next(): void {
  while (loading < MAX_FRAME_LOADS && waiting.length > 0) waiting.shift()?.();
}

/**
 * Runs `start` once fewer than `MAX_FRAME_LOADS` frames are loading. The
 * returned function gives the turn back (the frame showed, failed, or its
 * tile went away), or drops it from the queue if it hasn't started.
 */
export function takeFrameTurn(start: () => void): () => void {
  let state: "waiting" | "loading" | "done" = "waiting";
  const go = () => {
    state = "loading";
    loading++;
    start();
  };
  if (loading < MAX_FRAME_LOADS) go();
  else waiting.push(go);
  return () => {
    if (state === "waiting") {
      const i = waiting.indexOf(go);
      if (i >= 0) waiting.splice(i, 1);
    } else if (state === "loading") {
      loading--;
      next();
    }
    state = "done";
  };
}
