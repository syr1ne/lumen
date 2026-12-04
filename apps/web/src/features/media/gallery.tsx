// What the lightbox shows, and its host. The viewer itself (gestures, zoom,
// actions) is loaded the first time something opens.

import { useQueryClient } from "@tanstack/solid-query";
import { createSignal, Show } from "solid-js";
import type { EntrySummary } from "../../api/client";
import { setEntryState } from "../../api/queries";
import { lazyPart } from "../../lib/lazyPart";
import { markReadOnOpen } from "../../lib/prefs";
import { imagesOf, videoOf } from "./media";

// Copy and share are small and used by several lazy views (lightbox,
// transcript): kept in the main bundle so those don't split it.
export { copyLink, shareLink } from "./share";

export interface Slide {
  kind: "image" | "video" | "embed";
  /** The original address (images load through `imageSrc`). */
  src: string;
  /** A smaller image to show first (or a video's poster). */
  preview?: string | undefined;
  /** Alt text, a caption or the entry's title. */
  caption?: string | undefined;
  /** The entry the slide belongs to ("Open entry", marking read, star, read later). */
  entryId?: number | undefined;
  /** The entry's feed, shown with the caption. */
  feed?: string | undefined;
}

interface Gallery {
  slides: Slide[];
  index: number;
}

const [gallery, setGallery] = createSignal<Gallery>();

export { gallery };

/** Opens the lightbox on `slides` (or image addresses), starting at `index`. */
export function openLightbox(
  items: readonly (string | Slide)[],
  index = 0,
  extra: { caption?: string | undefined; entryId?: number | undefined } = {},
): void {
  const slides = items.map((s) => (typeof s === "string" ? { kind: "image" as const, src: s, ...extra } : s));
  if (slides.length > 0) setGallery({ slides, index: Math.max(0, Math.min(index, slides.length - 1)) });
}

export function closeLightbox(): void {
  setGallery(undefined);
}

/** Moves to the next (1) or previous (-1) slide; stops at the ends. */
export function stepLightbox(delta: number): void {
  const g = gallery();
  if (!g) return;
  const index = Math.max(0, Math.min(g.slides.length - 1, g.index + delta));
  if (index !== g.index) setGallery({ ...g, index });
}

/** Every picture of the given entries, as slides. */
export function pictureSlides(entries: readonly EntrySummary[]): Slide[] {
  return entries.flatMap((e) =>
    imagesOf(e).map((m) => ({
      kind: "image" as const,
      src: m.url,
      preview: m.preview_url ?? undefined,
      caption: e.title ?? undefined,
      entryId: e.id,
      feed: e.feed_title,
    })),
  );
}

/** Each entry's video, as slides. */
function videoSlides(entries: readonly EntrySummary[]): Slide[] {
  return entries.flatMap((e) => {
    // Opened from a thumbnail: the video starts playing.
    const v = videoOf(e, true);
    if (!v) return [];
    const caption = e.title ?? undefined;
    const feed = e.feed_title;
    return [
      "embed" in v
        ? { kind: "embed" as const, src: v.embed, preview: v.poster, caption, entryId: e.id, feed }
        : { kind: "video" as const, src: v.src, preview: v.poster, caption, entryId: e.id, feed },
    ];
  });
}

/** The list on screen (set by the layout), for browsing all of it. */
let listEntries: () => readonly EntrySummary[] = () => [];
export function setLightboxList(fn: () => readonly EntrySummary[]): void {
  listEntries = fn;
}
/** The list on screen, in order (the phone reader's Previous / Next). */
export const listOnScreen = (): readonly EntrySummary[] => listEntries();

/** A slide's entry as the list on screen has it (its star and read-later state follow changes). */
export function slideEntry(id: number | undefined): EntrySummary | undefined {
  return id === undefined ? undefined : listEntries().find((e) => e.id === id);
}

/**
 * Opens every picture (or video) of the list on screen, starting at
 * `entry`'s first one. Falls back to `entry` alone.
 */
export function openStream(entry: EntrySummary, kind: "pictures" | "videos"): boolean {
  let list = listEntries();
  if (!list.some((e) => e.id === entry.id)) list = [entry];
  const slides = kind === "pictures" ? pictureSlides(list) : videoSlides(list);
  const index = slides.findIndex((s) => s.entryId === entry.id);
  if (index < 0) return false;
  openLightbox(slides, index);
  return true;
}

const Lightbox = lazyPart(() => import("./Lightbox"));

/** Mounts the viewer while something is open; each slide marks its entry read. */
export function LightboxHost(props: { onOpenEntry: (id: number) => void }) {
  const qc = useQueryClient();
  const seen = (id: number) => {
    if (!markReadOnOpen()) return;
    // The list on screen has it; other cached lists only for a slide that left it.
    const known =
      slideEntry(id) ??
      qc
        .getQueriesData<{ pages?: { entries: EntrySummary[] }[] }>({ queryKey: ["entries"] })
        .flatMap(([, d]) => d?.pages?.flatMap((p) => p.entries) ?? [])
        .find((e) => e.id === id);
    if (known && !known.read_at) void setEntryState(qc, [id], { read: true }).catch(() => {});
  };
  return (
    <Show when={gallery()}>
      <Lightbox onOpenEntry={props.onOpenEntry} onSeen={seen} />
    </Show>
  );
}
