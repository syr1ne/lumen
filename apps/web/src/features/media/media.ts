// What an entry carries for the media views, read from the loosely typed
// JSON the server stores (lumen-core's Media / Attachment).

import type { EntrySummary } from "../../api/client";
import { isDesktop, shellImageKey, shellSchemeBase, shellServerOrigin } from "../../api/transport";
import { proxyImages, thumbsViaServer } from "../../lib/prefs";

interface Media {
  kind: "image" | "video" | "audio";
  url: string;
  mime?: string | null;
  width?: number | null;
  height?: number | null;
  preview_url?: string | null;
  duration_secs?: number | null;
}

interface Attachment {
  url: string;
  mime?: string | null;
  size?: number | null;
  title?: string | null;
  duration_secs?: number | null;
  rel?: string | null;
}

function mediaOf(e: Pick<EntrySummary, "media">): Media[] {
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

/**
 * The pictures the reader shows as a grid above the text (legacy
 * reader.rs:444-455, 591): all of a Pictures entry's (its text's own
 * pictures are hidden then), else the ones the text doesn't already show.
 */
export function readerGallery(e: Pick<EntrySummary, "media">, bodyHtml: string, pictures: boolean): Media[] {
  const images = imagesOf(e);
  if (pictures) return images;
  return images.filter(
    (m) => !inBody(bodyHtml, m.url) && !(m.preview_url && inBody(bodyHtml, m.preview_url)),
  );
}

/**
 * Whether the text already shows a picture. By its address without the
 * query: the HTML writes `&` as `&amp;`, and feeds often add size or
 * quality parameters to the same picture (The Verge does both).
 */
function inBody(bodyHtml: string, url: string): boolean {
  const bare = url.split(/[?#]/, 1)[0] ?? url;
  return bodyHtml.includes(bare.length > 12 ? bare : url);
}

/** How long an entry's video is, when the feed says (seconds). */
export function videoDurationOf(e: Pick<EntrySummary, "media">): number | undefined {
  const d = mediaOf(e).find((m) => m.kind === "video" && m.duration_secs)?.duration_secs;
  return d && d > 0 ? d : undefined;
}

/** The YouTube video id in a watch, short, embed, live, `/v/` or youtu.be address. */
export function youtubeId(url: string | null | undefined): string | undefined {
  const u = parse(url);
  if (!u) return undefined;
  const host = u.hostname.replace(/^(www|m)\./, "");
  let id: string | null | undefined;
  if (host === "youtu.be") id = u.pathname.slice(1);
  else if (host === "youtube.com" || host === "youtube-nocookie.com") {
    id = u.searchParams.get("v") ?? u.pathname.match(/^\/(?:shorts|embed|live|v)\/([^/?]+)/)?.[1];
  }
  return id && /^[\w-]{6,20}$/.test(id) ? id : undefined;
}

/** The highest start time passed to the player (the server's `embed::MAX_START`). */
const MAX_START = 999_999;

/** A YouTube link's start time in seconds: `t=90`, `t=1m30s`, `start=90` (also after `#`). */
export function youtubeStart(url: string | null | undefined): number | undefined {
  const u = parse(url);
  if (!u) return undefined;
  const hash = new URLSearchParams(u.hash.slice(1));
  const raw = u.searchParams.get("t") ?? u.searchParams.get("start") ?? hash.get("t") ?? hash.get("start");
  const m = raw?.match(/^(?:(\d{1,3})h)?(?:(\d{1,4})m)?(?:(\d{1,6})s?)?$/);
  if (!m) return undefined;
  const [, h, min, sec] = m;
  const s = Number(h ?? 0) * 3600 + Number(min ?? 0) * 60 + Number(sec ?? 0);
  return s > 0 && s <= MAX_START ? s : undefined;
}

function parse(url: string | null | undefined): URL | undefined {
  if (!url) return undefined;
  try {
    return new URL(url);
  } catch {
    return undefined;
  }
}

/** YouTube Shorts are hidden from the Videos view unless asked for. */
export function isShort(e: Pick<EntrySummary, "url">): boolean {
  return !!e.url && /youtube\.com\/shorts\//.test(e.url);
}

/**
 * The desktop app's YouTube player: the server's `/embed/youtube/<id>`
 * page, which frames the privacy-enhanced player. YouTube refuses to play
 * without a referrer ("Error 153") and the app's `tauri://` page sends
 * none; framed by the server's page, the player gets the server's origin.
 * Undefined in browsers (they send one), or without a server or valid id.
 */
export function serverYoutubeEmbed(url: string | null | undefined, autoplay = false): string | undefined {
  const server = shellServerOrigin();
  const id = youtubeId(url);
  if (!server || !id || !/^[\w-]{11}$/.test(id)) return undefined;
  return `${server}/embed/youtube/${id}${youtubeParams(url, autoplay)}`;
}

function youtubeParams(url: string | null | undefined, autoplay: boolean): string {
  const start = youtubeStart(url);
  const params = [autoplay ? "autoplay=1" : "", start ? `start=${start}` : ""].filter(Boolean);
  return params.length ? `?${params.join("&")}` : "";
}

/**
 * The privacy-friendly player address for a YouTube, Vimeo or Bilibili
 * link (hosts the sanitiser and the CSP allow), or `undefined`. YouTube in
 * the desktop app plays through the server (`serverYoutubeEmbed`).
 */
export function embedUrl(url: string | null | undefined, autoplay = false): string | undefined {
  const yt = youtubeId(url);
  if (yt)
    return (
      serverYoutubeEmbed(url, autoplay) ??
      `https://www.youtube-nocookie.com/embed/${yt}${youtubeParams(url, autoplay)}`
    );
  const u = parse(url);
  if (!u || !/^https?:$/.test(u.protocol)) return undefined;
  const host = u.hostname.replace(/^www\./, "");
  if (host === "vimeo.com" || host === "player.vimeo.com") {
    const id = u.pathname.match(/^\/(?:video\/)?(\d{1,12})(?:\/|$)/)?.[1];
    if (id) return `https://player.vimeo.com/video/${id}?dnt=1${autoplay ? "&autoplay=1" : ""}`;
  }
  if (host === "bilibili.com" || host === "m.bilibili.com" || host === "player.bilibili.com") {
    const raw =
      u.pathname.match(/^\/video\/([\w]+)/)?.[1] ?? u.searchParams.get("bvid") ?? u.searchParams.get("aid");
    const play = `&high_quality=1&autoplay=${autoplay ? 1 : 0}`;
    if (raw && /^BV[0-9A-Za-z]{10}$/.test(raw))
      return `https://player.bilibili.com/player.html?bvid=${raw}${play}`;
    const aid = raw?.match(/^(?:av)?(\d{1,12})$/i)?.[1];
    if (aid) return `https://player.bilibili.com/player.html?aid=${aid}${play}`;
  }
  return undefined;
}

/** A video file the browser plays itself, by MIME type or extension. */
export function isDirectVideo(url: string, mime?: string | null): boolean {
  if (mime?.toLowerCase().startsWith("video/")) return true;
  const path = url.split(/[?#]/)[0]?.toLowerCase() ?? "";
  return /\.(mp4|webm|mov|m4v|ogv)$/.test(path);
}

type Video = { embed: string; poster?: string | undefined } | { src: string; poster?: string | undefined };

/**
 * How to play an entry's video, if it has one: a video media item (a
 * player page or a file), else the entry's own link, else a video
 * attachment. `autoplay` asks the player to start by itself.
 */
export function videoOf(
  e: Pick<EntrySummary, "url" | "media"> & { attachments?: unknown },
  autoplay = false,
): Video | undefined {
  const media = mediaOf(e);
  const poster =
    media.find((m) => m.kind === "video" && m.preview_url)?.preview_url ??
    media.find((m) => m.kind === "image")?.url;
  const withPoster = <T extends Video>(v: T): T => (poster ? { ...v, poster } : v);
  for (const m of media) {
    if (m.kind !== "video") continue;
    const embed = embedUrl(m.url, autoplay);
    if (embed) return withPoster({ embed });
    if (isDirectVideo(m.url, m.mime)) return withPoster({ src: m.url });
  }
  const fromLink = embedUrl(e.url, autoplay) ?? media.map((m) => embedUrl(m.url, autoplay)).find(Boolean);
  if (fromLink) return withPoster({ embed: fromLink });
  const file = attachmentsOf({ attachments: e.attachments }).find(
    (a) => a.rel !== "transcript" && isDirectVideo(a.url, a.mime),
  );
  return file ? withPoster({ src: file.url }) : undefined;
}

/** A GIF (by MIME type or extension; imgur's .gifv is a video page). */
function isGif(m: Media): boolean {
  if (m.mime?.toLowerCase() === "image/gif") return true;
  const path = m.url.split(/[?#]/)[0]?.toLowerCase() ?? "";
  return /\.gifv?$/.test(path);
}

/**
 * Whether an entry has something that moves: a video (videoOf) or a GIF.
 * The Videos grid shows only these; the list shows everything.
 */
export function hasVideoOrGif(e: Pick<EntrySummary, "url" | "media">): boolean {
  return videoOf(e) !== undefined || mediaOf(e).some(isGif);
}

/** Hosts whose frames are video players (a body framing one already shows its video). */
const VIDEO_FRAME =
  /^https:\/\/(?:www\.)?(?:youtube(?:-nocookie)?\.com|player\.vimeo\.com|player\.bilibili\.com|dailymotion\.com|player\.twitch\.tv)\//i;

/** Whether article HTML already has a video player (`<video>`, or a video site's frame). */
export function bodyHasVideo(html: string | null | undefined): boolean {
  if (!html) return false;
  if (/<video[\s>]/i.test(html)) return true;
  // The desktop app's YouTube frames point at the server (`serverYoutubeEmbed`).
  const server = shellServerOrigin();
  for (const m of html.matchAll(/<iframe\b[^>]*?\ssrc\s*=\s*["']([^"']+)["']/gi)) {
    const src = m[1]?.replace(/&amp;/g, "&") ?? "";
    if (VIDEO_FRAME.test(src) || (server && src.startsWith(`${server}/embed/youtube/`))) return true;
  }
  return false;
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

/** The server's image proxy (signed-in only: browsers send the session cookie). */
const PROXY_PATH = "/api/v1/proxy/image";

/**
 * The desktop shell's URI scheme for pictures: it loads them through the
 * same proxy with the device token (apps/desktop `images.rs`), which an
 * `<img>` from the app's page can't carry.
 */
const IMAGE_SCHEME = "lumen-image";

/**
 * Where an `<img>` reaches the image proxy: `/api/v1/proxy/image` in
 * browsers; in the desktop app, the shell's `lumen-image://localhost/`
 * (`http://lumen-image.localhost/` on Windows).
 */
export function proxyBase(): string {
  return shellSchemeBase(IMAGE_SCHEME) ?? PROXY_PATH;
}

/**
 * A picture through the image proxy; with `w`, a thumbnail that wide. In
 * the desktop app the address carries the shell's key, which frames in the
 * page don't have.
 */
export function proxiedSrc(url: string, w?: number): string {
  const key = shellImageKey();
  return `${proxyBase()}?url=${encodeURIComponent(url)}${w ? `&w=${w}` : ""}${key ? `&k=${key}` : ""}`;
}

/** Is this address the image proxy's (the picture already went through the server)? */
function isProxied(src: string): boolean {
  try {
    return src.startsWith(new URL(proxyBase(), document.baseURI).href);
  } catch {
    return false;
  }
}

/**
 * The address to load an image from: through the server when people ask
 * for it, or for `http:` images on an `https:` page (browsers block those;
 * the desktop app's CSP allows pictures only over `https:`).
 */
export function imageSrc(url: string): string {
  if (!/^https?:/i.test(url)) return url;
  const insecure =
    /^http:/i.test(url) &&
    (isDesktop() || (typeof location !== "undefined" && location.protocol === "https:"));
  return proxyImages() || insecure ? proxiedSrc(url) : url;
}

/** The widths the server makes thumbnails at (lumen-api `thumbnail::WIDTHS`). */
const THUMB_WIDTHS = [160, 320, 480, 640, 960, 1280] as const;
const MAX_THUMB_WIDTH = 1280;

/** The thumbnail width for `px` device pixels: the next size up, at most the largest. */
export function snapWidth(px: number): number {
  return THUMB_WIDTHS.find((w) => w >= px) ?? MAX_THUMB_WIDTH;
}

/**
 * The address of a picture shown `cssWidth` pixels wide in a tile, card or
 * list: a thumbnail the server makes (downscaled, cached; so image hosts
 * don't see the reader's address either), unless that is turned off. The
 * desktop app asks through its `lumen-image:` scheme. Full-size views use
 * `imageSrc`.
 */
export function thumbSrc(url: string, cssWidth: number): string {
  if (!thumbsViaServer() || !/^https?:/i.test(url)) return imageSrc(url);
  const dpr = typeof devicePixelRatio === "number" && devicePixelRatio > 0 ? devicePixelRatio : 1;
  return proxiedSrc(url, snapWidth(Math.ceil(Math.max(1, cssWidth) * dpr)));
}

/**
 * The widths of the lightbox's screen-sized copies (lumen-api
 * `thumbnail::VIEW_WIDTHS`): few, so each picture has few copies and the
 * browser's cache serves the next opening.
 */
const VIEW_WIDTHS = [1280, 1920, 2560, 3840] as const;
const MAX_VIEW_WIDTH = 3840;

/** The lightbox copy's width for a screen `px` device pixels wide: the next size up, at most the largest. */
export function viewWidth(px: number): number {
  return VIEW_WIDTHS.find((w) => w >= px) ?? MAX_VIEW_WIDTH;
}

/** The window's width in device pixels: as wide as a fitted picture can be shown. */
export function screenWidthPx(): number {
  const dpr = typeof devicePixelRatio === "number" && devicePixelRatio > 0 ? devicePixelRatio : 1;
  const css = typeof innerWidth === "number" && innerWidth > 0 ? innerWidth : 1280;
  return Math.ceil(css * dpr);
}

/**
 * The address the lightbox shows a picture from: a copy the server makes
 * as wide as the screen (`viewWidth`, kept and cached like thumbnails),
 * rather than the original, which can be a 17 MB, 50-megapixel photo that
 * is slow to load and to decode for a screen a few thousand pixels wide.
 * The original (`imageSrc`) without server thumbnails or for addresses
 * that aren't the web's. Zooming in past the copy's own pixels and
 * Download get the original.
 */
export function viewSrc(url: string, width = viewWidth(screenWidthPx())): string {
  if (!thumbsViaServer() || !/^https?:/i.test(url)) return imageSrc(url);
  return proxiedSrc(url, width);
}

/** Device pixels per CSS pixel (1 where the browser doesn't say). */
const pixelRatio = () =>
  typeof devicePixelRatio === "number" && devicePixelRatio > 0 ? devicePixelRatio : 1;

/**
 * The address of a picture shown at most `cssWidth` pixels wide in a
 * reading column (the article's text, its picture grid): a copy at least
 * that many device pixels wide, a thumbnail width up to the largest and a
 * lightbox width above it. It lays out as the original would (the server
 * never enlarges a picture; one that wouldn't get smaller comes back as it
 * is), for a fraction of the bytes and of the decoding. The original
 * beyond the largest copy, and without server thumbnails.
 */
export function columnSrc(url: string, cssWidth: number): string {
  const px = Math.ceil(Math.max(1, cssWidth) * pixelRatio());
  if (px <= MAX_THUMB_WIDTH) return thumbSrc(url, cssWidth);
  return px > MAX_VIEW_WIDTH ? imageSrc(url) : viewSrc(url, viewWidth(px));
}

/**
 * The widest an article's column is by default (styles: `.article`'s
 * `max-width`): the guess while there is nothing to measure, rather than
 * the window (a 1920 px window would ask for copies three times too wide).
 */
const READING_COLUMN_MAX = 720;

/**
 * How wide a reading column is, in CSS pixels, for its pictures' copies:
 * the article's text (`body`) once it is laid out; before that (the first
 * article, or one that wasn't loaded yet) a hidden copy of the article's
 * frame measured in its scroll area (`pane`), so the reading width
 * setting, padding and the phone layout count; else at most the default
 * column.
 */
export function readingColumnWidth(body: Element | undefined, pane: Element | undefined): number {
  if (body?.clientWidth) return body.clientWidth;
  const probed = pane ? probeColumnWidth(pane) : 0;
  if (probed) return probed;
  const viewport = typeof innerWidth === "number" && innerWidth > 0 ? innerWidth : READING_COLUMN_MAX;
  return Math.min(viewport, READING_COLUMN_MAX);
}

/** The text width of an article laid out in `pane` (0 where nothing is laid out). */
function probeColumnWidth(pane: Element): number {
  const article = document.createElement("article");
  article.className = "article";
  // In the flow, so it is as wide as the article would be; nothing shows.
  article.style.cssText = "visibility:hidden;height:0;padding-block:0;overflow:hidden;animation:none";
  article.setAttribute("aria-hidden", "true");
  const main = article.appendChild(document.createElement("div"));
  main.className = "article-main";
  const text = main.appendChild(document.createElement("div"));
  text.className = "article-body";
  pane.append(article);
  const width = text.clientWidth;
  article.remove();
  return width;
}

/**
 * How wide each of the reader's picture grid tiles is (misc.css
 * `.reader-gallery`): the column for one picture, half for two, else as
 * many columns of at least 160 px (4 px apart) as fit. Gaps are left in:
 * a little wider is still sharp.
 */
export function galleryTileWidth(count: number, column: number): number {
  if (count <= 1) return column;
  if (count === 2) return column / 2;
  return column / Math.max(1, Math.floor((column + 4) / 164));
}

/**
 * What the lightbox shows while a picture loads: the feed's own preview,
 * else the low-resolution copy grid tiles showed (usually in the browser's
 * cache already). None without server thumbnails (that would be the
 * original itself).
 */
export function previewSrc(slide: { src: string; preview?: string | undefined }): string | undefined {
  if (slide.preview) return imageSrc(slide.preview);
  if (!thumbsViaServer() || !/^https?:/i.test(slide.src)) return undefined;
  return lowThumbSrc(slide.src);
}

/**
 * The width of the low-resolution copy grid tiles show first, while their
 * sharp one loads (lumen-api `thumbnail::LOW_WIDTH`; the server makes both
 * from one fetch of the original).
 */
const LOW_THUMB_WIDTH = 160;

/**
 * The low-resolution copy of a picture for a grid tile: a few kilobytes,
 * shown at once and replaced by `thumbSrc`'s sharp one when that has
 * loaded. Without server thumbnails, the same address as `thumbSrc`.
 */
export function lowThumbSrc(url: string): string {
  if (!thumbsViaServer() || !/^https?:/i.test(url)) return imageSrc(url);
  return proxiedSrc(url, LOW_THUMB_WIDTH);
}

/**
 * For a picture's `error` event: when a thumbnail failed (the server
 * couldn't fetch it, or it isn't a raster image), tries the picture the
 * usual way once, and returns true. False: it failed for good. With the
 * fallback below, a picture tries at most three addresses: the thumbnail,
 * the original, the original through the server.
 */
export function retryWithoutThumb(img: HTMLImageElement, url: string): boolean {
  // The fallback already went from the original to the server: nothing left.
  if (img.dataset.thumbRetried || img.dataset.proxyRetried) return false;
  img.dataset.thumbRetried = "1";
  const next = imageSrc(url);
  if (img.getAttribute("src") === next) return false;
  img.src = next;
  return true;
}

/** How many times a thumbnail still being made is asked for again before the picture is loaded the usual way. */
export const PENDING_TRIES = 40;
/**
 * How long to wait before asking again for a thumbnail still being made
 * (the server already held the request up to 1.5 s).
 */
export const PENDING_RETRY_MS = 400;

/**
 * Is this loaded picture the server's "not ready yet" answer to a thumbnail
 * request (lumen-api `thumbnail::PENDING_PNG`: a 1×1 picture, while a copy
 * of a large original is still being made)?
 */
export function isPendingThumb(img: HTMLImageElement): boolean {
  if (img.naturalWidth !== 1 || img.naturalHeight !== 1) return false;
  const src = img.currentSrc || img.src;
  if (!isProxied(src)) return false;
  try {
    return new URL(src, document.baseURI).searchParams.has("w");
  } catch {
    return false;
  }
}

/**
 * A thumbnail's address for the `n`th ask: a new address, which the browser
 * fetches again (the server ignores `try`).
 */
export function nthTry(src: string, n: number): string {
  try {
    const url = new URL(src, document.baseURI);
    url.searchParams.set("try", String(n));
    return url.href;
  } catch {
    return src;
  }
}

/**
 * Pictures from other sites that fail to load are tried once more through
 * the server. Some hosts refuse to be shown on other sites (PortSwigger
 * sends `Cross-Origin-Resource-Policy: same-site`, so browsers cancel the
 * load) or check the referrer; the server's fetch isn't bound by either.
 * One listener covers article text, galleries and tiles. It runs while the
 * event is still on its way to the picture, so a component that hides
 * broken pictures only hears about the second failure. The desktop app
 * retries through its `lumen-image:` scheme.
 *
 * A thumbnail the server is still making answers "not ready yet"
 * (`isPendingThumb`): the picture keeps its place, nothing else hears of
 * it, and it is asked for again shortly, until the copy is ready (or, after
 * `PENDING_TRIES`, it fails like any other thumbnail and falls back).
 */
export function installImageFallback(doc: Document = document): void {
  doc.addEventListener(
    "load",
    (e) => {
      const img = e.target;
      if (!(img instanceof HTMLImageElement) || !isPendingThumb(img)) return;
      e.stopPropagation();
      const tries = Number(img.dataset.pendingTries ?? 0) + 1;
      img.dataset.pendingTries = String(tries);
      if (tries > PENDING_TRIES) {
        img.dispatchEvent(new Event("error"));
        return;
      }
      const src = img.getAttribute("src") ?? "";
      setTimeout(() => {
        if (img.isConnected && img.getAttribute("src") === src) img.src = nthTry(src, tries);
      }, PENDING_RETRY_MS);
    },
    true,
  );
  doc.addEventListener(
    "error",
    (e) => {
      const img = e.target;
      if (!(img instanceof HTMLImageElement) || img.dataset.proxyRetried) return;
      // A thumbnail in feed HTML (article.ts prepareHtml): the picture itself next.
      if (img.dataset.thumbOf && retryWithoutThumb(img, img.dataset.thumbOf)) {
        e.stopPropagation();
        return;
      }
      const src = img.currentSrc || img.src;
      if (isProxied(src)) return;
      let url: URL;
      try {
        url = new URL(src);
      } catch {
        return;
      }
      if (!/^https?:$/.test(url.protocol) || url.origin === doc.location.origin) return;
      img.dataset.proxyRetried = "1";
      e.stopPropagation();
      img.removeAttribute("srcset");
      img.src = proxiedSrc(url.href);
    },
    true,
  );
}

/** "1:02:03" / "4:05". */
export function clock(seconds: number): string {
  const s = Math.max(0, Math.floor(seconds));
  const h = Math.floor(s / 3600);
  const m = Math.floor((s % 3600) / 60);
  const sec = String(s % 60).padStart(2, "0");
  return h > 0 ? `${h}:${String(m).padStart(2, "0")}:${sec}` : `${m}:${sec}`;
}
