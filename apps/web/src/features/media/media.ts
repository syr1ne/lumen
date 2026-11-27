// What an entry carries for the media views, read from the loosely typed
// JSON the server stores (lumen-core's Media / Attachment).

import type { EntrySummary } from "../../api/client";
import { isDesktop } from "../../api/transport";
import { proxyImages } from "../../lib/prefs";

export interface Media {
  kind: "image" | "video" | "audio";
  url: string;
  mime?: string | null;
  width?: number | null;
  height?: number | null;
  preview_url?: string | null;
  duration_secs?: number | null;
}

export interface Attachment {
  url: string;
  mime?: string | null;
  size?: number | null;
  title?: string | null;
  duration_secs?: number | null;
  rel?: string | null;
}

export function mediaOf(e: Pick<EntrySummary, "media">): Media[] {
  const raw = e.media as unknown;
  return Array.isArray(raw) ? (raw.filter((m) => m && typeof m.url === "string") as Media[]) : [];
}

export function attachmentsOf(e: { attachments: unknown }): Attachment[] {
  return Array.isArray(e.attachments)
    ? (e.attachments.filter((a) => a && typeof a.url === "string") as Attachment[])
    : [];
}

export const imagesOf = (e: Pick<EntrySummary, "media">) => mediaOf(e).filter((m) => m.kind === "image");

/** The picture to show for an entry in a grid or list. */
export function thumbnailOf(e: Pick<EntrySummary, "media">): string | undefined {
  const media = mediaOf(e);
  const first = media.find((m) => m.kind === "image") ?? media.find((m) => m.preview_url);
  return first?.preview_url ?? first?.url;
}

/** The YouTube video id in a watch, short, embed or youtu.be address. */
export function youtubeId(url: string | null | undefined): string | undefined {
  if (!url) return undefined;
  let u: URL;
  try {
    u = new URL(url);
  } catch {
    return undefined;
  }
  const host = u.hostname.replace(/^(www|m)\./, "");
  let id: string | null | undefined;
  if (host === "youtu.be") id = u.pathname.slice(1);
  else if (host === "youtube.com" || host === "youtube-nocookie.com") {
    id = u.searchParams.get("v") ?? u.pathname.match(/^\/(?:shorts|embed|live)\/([^/?]+)/)?.[1];
  }
  return id && /^[\w-]{6,20}$/.test(id) ? id : undefined;
}

/** YouTube Shorts are hidden from the Videos view unless asked for. */
export function isShort(e: Pick<EntrySummary, "url">): boolean {
  return !!e.url && /youtube\.com\/shorts\//.test(e.url);
}

export type Video = { embed: string } | { src: string; poster?: string | undefined };

/** How to play an entry's video, if it has one. */
export function videoOf(e: Pick<EntrySummary, "url" | "media">): Video | undefined {
  const yt =
    youtubeId(e.url) ??
    mediaOf(e)
      .map((m) => youtubeId(m.url))
      .find(Boolean);
  if (yt) return { embed: `https://www.youtube-nocookie.com/embed/${yt}` };
  const file = mediaOf(e).find((m) => m.kind === "video" && /\.(mp4|webm|m4v|mov)(\?|$)/i.test(m.url));
  if (file) return { src: file.url, poster: file.preview_url ?? thumbnailOf(e) };
  return undefined;
}

/** The episode's audio file, if any. */
export function audioOf(e: {
  media: unknown;
  attachments?: unknown;
}): { url: string; duration?: number } | undefined {
  const m = mediaOf(e as Pick<EntrySummary, "media">).find((x) => x.kind === "audio");
  if (m) return { url: m.url, ...(m.duration_secs ? { duration: m.duration_secs } : {}) };
  const a = attachmentsOf({ attachments: e.attachments }).find((x) => x.mime?.startsWith("audio/"));
  return a ? { url: a.url, ...(a.duration_secs ? { duration: a.duration_secs } : {}) } : undefined;
}

export function hasTranscript(e: { attachments: unknown }): boolean {
  return attachmentsOf(e).some((a) => a.rel === "transcript");
}

/**
 * The address to load an image from: through the server when people ask
 * for it, or for `http:` images on an `https:` page (browsers block those).
 * The desktop app loads images directly.
 */
export function imageSrc(url: string): string {
  if (isDesktop() || !/^https?:/i.test(url)) return url;
  const insecure =
    url.startsWith("http:") && typeof location !== "undefined" && location.protocol === "https:";
  return proxyImages() || insecure ? `/api/v1/proxy/image?url=${encodeURIComponent(url)}` : url;
}

/** "1:02:03" / "4:05". */
export function clock(seconds: number): string {
  const s = Math.max(0, Math.floor(seconds));
  const h = Math.floor(s / 3600);
  const m = Math.floor((s % 3600) / 60);
  const sec = String(s % 60).padStart(2, "0");
  return h > 0 ? `${h}:${String(m).padStart(2, "0")}:${sec}` : `${m}:${sec}`;
}
