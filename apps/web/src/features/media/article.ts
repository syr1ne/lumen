// Feed HTML on its way into the page (the reader's article, social cards):
// images are routed before the browser sees them, frames are sandboxed and
// load lazily, media fetch only their metadata, and clicks on links open
// outside Lumen.

import { safeUrl } from "../../lib/html";
import { openExternal } from "../reader/links";
import { openLightbox, type Slide } from "./gallery";
import { columnSrc, embedUrl, imageSrc, serverYoutubeEmbed, thumbSrc } from "./media";

/** Matches the server's sanitiser (lumen-core `IFRAME_SANDBOX`), for HTML stored before it. */
const IFRAME_SANDBOX = "allow-scripts allow-same-origin allow-popups allow-presentation";

/**
 * Rewrites sanitised feed HTML before it is inserted: images load through
 * the server when people ask for it (the original address stays in
 * `data-src` for the lightbox), lazily and without a referrer. Parsing
 * happens in an inert template, so nothing loads from the original
 * addresses first. `inlineStyles: false` drops the feed's own styles.
 * `thumbWidth` (CSS px) loads pictures as server thumbnails that wide,
 * enough for a card's column; `columnWidth` (CSS px), as copies at least
 * as wide as the reader's column (`columnSrc`), so they lay out as the
 * originals would. The lightbox still opens the original.
 */
export function prepareHtml(
  html: string,
  opts: { inlineStyles?: boolean; thumbWidth?: number; columnWidth?: number } = {},
): string {
  if (!html || typeof document === "undefined") return html;
  const tpl = document.createElement("template");
  tpl.innerHTML = html;
  const root = tpl.content;
  const sized = (url: string) => {
    if (opts.thumbWidth) return thumbSrc(url, opts.thumbWidth);
    if (opts.columnWidth) return columnSrc(url, opts.columnWidth);
    return imageSrc(url);
  };
  for (const img of root.querySelectorAll("img")) {
    // A picture given only by `srcset` would load straight from its site.
    const original = img.getAttribute("src") ?? firstCandidate(img.getAttribute("srcset"));
    if (original) {
      const src = sized(original);
      if (src !== original) {
        img.dataset.src = original;
        img.removeAttribute("srcset");
        img.setAttribute("src", src);
      }
      // A thumbnail the server can't make falls back to the picture itself
      // (installImageFallback).
      if (src !== imageSrc(original)) img.dataset.thumbOf = original;
    }
    img.setAttribute("loading", "lazy");
    img.setAttribute("decoding", "async");
    img.setAttribute("referrerpolicy", "no-referrer");
  }
  // `<picture>` sources would load directly (the original, not the copy
  // asked for); the `<img>` inside is enough.
  for (const source of root.querySelectorAll("picture source")) {
    const set = firstCandidate(source.getAttribute("srcset"));
    if (set && sized(set) !== set) source.remove();
  }
  // A video's poster is a picture too.
  for (const video of root.querySelectorAll("video[poster]")) {
    const poster = video.getAttribute("poster") ?? "";
    const src = imageSrc(poster);
    if (src !== poster) video.setAttribute("poster", src);
  }
  if (opts.inlineStyles === false) {
    for (const el of root.querySelectorAll("[style]")) el.removeAttribute("style");
  }
  // A feed's `preload="auto"` downloads whole files as the text shows. The
  // metadata (length, a first frame) is enough until someone presses play,
  // as for Lumen's own players; feed HTML never autoplays (the server drops
  // `autoplay`). `none` is lighter still and stays.
  for (const media of root.querySelectorAll("video, audio")) {
    if (media.getAttribute("preload") !== "none") media.setAttribute("preload", "metadata");
  }
  for (const frame of root.querySelectorAll("iframe")) {
    // Players and maps further down load when scrolled to, not all at once.
    frame.setAttribute("loading", "lazy");
    frame.setAttribute("sandbox", IFRAME_SANDBOX);
    frame.setAttribute("referrerpolicy", "strict-origin-when-cross-origin");
    // The desktop app plays YouTube through the server's page; the player
    // inside it asks for these, so this frame must allow them too.
    const viaServer = serverYoutubeEmbed(frame.getAttribute("src"));
    if (viaServer) {
      frame.setAttribute("src", viaServer);
      frame.setAttribute("allow", "autoplay; encrypted-media; picture-in-picture; fullscreen");
      frame.setAttribute("allowfullscreen", "");
    }
    // Video players fill a 16:9 box instead of their fixed width and height:
    // they scale with the column, and can undo the interface zoom.
    if (viaServer || embedUrl(frame.getAttribute("src"))) {
      frame.removeAttribute("width");
      frame.removeAttribute("height");
      if (!frame.parentElement?.classList.contains("video-frame")) {
        const box = frame.ownerDocument.createElement("div");
        box.className = "video-frame";
        frame.replaceWith(box);
        box.append(frame);
      }
    }
  }
  // A table wider than the column scrolls sideways in a box of its own
  // (keeping its table semantics), instead of widening the article so the
  // whole reader scrolls sideways on a phone.
  for (const table of root.querySelectorAll("table")) {
    if (table.parentElement?.closest("table, .table-scroll")) continue;
    const box = table.ownerDocument.createElement("div");
    box.className = "table-scroll";
    table.replaceWith(box);
    box.append(table);
  }
  return tpl.innerHTML;
}

/** The first address in a `srcset` ("a.jpg 1x, b.jpg 2x" → "a.jpg"). */
function firstCandidate(srcset: string | null): string | undefined {
  return srcset?.trim().split(/\s+/)[0]?.replace(/,$/, "") || undefined;
}

/** Images smaller than this are tracking pixels or icons, not pictures. */
const MIN_PICTURE = 48;

/**
 * The block's pictures as lightbox slides: original addresses, without
 * tracking pixels or repeats, captioned with their alt text (or figure
 * caption, or the entry's title). `clicked` always stays.
 */
export function articleSlides(block: HTMLElement, clicked?: HTMLImageElement): Slide[] {
  const entryId = Number(block.dataset.entryId) || undefined;
  const title = block.dataset.title || undefined;
  const seen = new Set<string>();
  const slides: Slide[] = [];
  for (const img of block.querySelectorAll("img")) {
    const src = img.dataset.src ?? img.getAttribute("src") ?? "";
    if (!src || seen.has(src)) continue;
    const tiny =
      img.complete &&
      img.naturalWidth > 0 &&
      (img.naturalWidth < MIN_PICTURE || img.naturalHeight < MIN_PICTURE);
    if (tiny && img !== clicked) continue;
    seen.add(src);
    const figure = img.closest("figure")?.querySelector("figcaption")?.textContent?.trim();
    slides.push({ kind: "image", src, caption: img.alt.trim() || figure || title, entryId });
  }
  return slides;
}

/**
 * Clicks inside feed HTML: an image opens the lightbox with all of the
 * block's pictures; a link opens in a new tab (the desktop shell sends it to
 * the system browser), asking first when the link warning is on. Unsafe
 * links do nothing.
 */
export function feedHtmlClick(e: MouseEvent) {
  const target = e.target as HTMLElement;
  const block = e.currentTarget as HTMLElement;
  const img = target.closest("img");
  if (img && !target.closest("a")) {
    const slides = articleSlides(block, img);
    const src = img.dataset.src ?? img.getAttribute("src") ?? "";
    openLightbox(
      slides,
      slides.findIndex((s) => s.src === src),
    );
    return;
  }
  const a = target.closest("a");
  if (!a) return;
  e.preventDefault();
  // Links inside the article (`#notes`) scroll there instead.
  const raw = a.getAttribute("href") ?? "";
  if (raw.startsWith("#") && raw.length > 1) {
    block
      .querySelector(`[id="${CSS.escape(raw.slice(1))}"], [name="${CSS.escape(raw.slice(1))}"]`)
      ?.scrollIntoView();
    return;
  }
  openExternal(safeUrl(a.hasAttribute("href") ? a.href : undefined));
}
