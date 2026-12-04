// The reader's helpers that don't need a component: the table of contents,
// find in article, the external-link check, the selection toolbar's
// placement and the text it copies, the attachment list's facts, and which
// keys the focused control keeps (quick look, the lightbox).

// ── Table of contents ────────────────────────────────────────────────────

export interface Heading {
  id: string;
  text: string;
  level: 2 | 3;
}

/** Articles get contents from this many headings (legacy: three). */
export const TOC_MIN = 3;

/**
 * The article's h2/h3 headings, each given an id to jump to (feed HTML
 * keeps no ids of its own). Empty headings are skipped, long ones cut.
 * `prefix` keeps the ids apart when two articles are on the page (quick
 * look over the reader).
 */
export function collectHeadings(root: ParentNode, prefix = "lumen-h"): Heading[] {
  const out: Heading[] = [];
  root.querySelectorAll("h2, h3").forEach((h, i) => {
    const text = (h.textContent ?? "").replace(/\s+/g, " ").trim();
    if (!text) return;
    const id = `${prefix}-${i}`;
    h.id = id;
    out.push({
      id,
      text: text.length > 120 ? `${text.slice(0, 119)}…` : text,
      level: h.tagName === "H2" ? 2 : 3,
    });
  });
  return out;
}

/**
 * The heading the reader is in: the last one whose top is above `offset`
 * (tops are relative to the scroller's top, in document order). -1 before
 * the first.
 */
export function currentHeading(tops: readonly number[], offset: number): number {
  let at = -1;
  for (let i = 0; i < tops.length; i++) {
    if ((tops[i] ?? Number.POSITIVE_INFINITY) <= offset) at = i;
    else break;
  }
  return at;
}

// ── Find in article ──────────────────────────────────────────────────────

/** Where `query` occurs in `text` (case-insensitive), as [start, end) pairs. */
export function matchOffsets(text: string, query: string): [number, number][] {
  const q = query.trim();
  if (!q) return [];
  const re = new RegExp(q.replace(/[.*+?^${}()|[\]\\]/g, "\\$&").replace(/\s+/g, "\\s+"), "giu");
  const out: [number, number][] = [];
  for (const m of text.matchAll(re)) {
    if (m[0].length === 0) continue;
    out.push([m.index, m.index + m[0].length]);
    if (out.length >= 1000) break;
  }
  return out;
}

/**
 * The matches of `query` in the text under `root`, as DOM ranges (a match
 * may span elements: "first story" across `<b>first</b> story`).
 */
export function findRanges(root: Node, query: string): Range[] {
  const doc = root.ownerDocument ?? (root as Document);
  const walker = doc.createTreeWalker(root, NodeFilter.SHOW_TEXT);
  const nodes: Text[] = [];
  const starts: number[] = [];
  let text = "";
  for (let n = walker.nextNode(); n; n = walker.nextNode()) {
    nodes.push(n as Text);
    starts.push(text.length);
    text += n.nodeValue ?? "";
  }
  // The text node holding global offset `at` (an end offset may sit at a
  // node's end): the last one starting before it (binary search).
  const locate = (at: number, end: boolean): [Text, number] | undefined => {
    let lo = 0;
    let hi = nodes.length - 1;
    let found = -1;
    while (lo <= hi) {
      const mid = (lo + hi) >> 1;
      const s = starts[mid] ?? 0;
      if (end ? s < at : s <= at) {
        found = mid;
        lo = mid + 1;
      } else hi = mid - 1;
    }
    if (found < 0) return undefined;
    const node = nodes[found] as Text;
    return [node, Math.min(at - (starts[found] ?? 0), node.length)];
  };
  const ranges: Range[] = [];
  for (const [s, e] of matchOffsets(text, query)) {
    const a = locate(s, false);
    const b = locate(e, true);
    if (!a || !b) continue;
    const r = doc.createRange();
    r.setStart(a[0], a[1]);
    r.setEnd(b[0], b[1]);
    ranges.push(r);
  }
  return ranges;
}

/** The next match index after `current`, wrapping around (`delta` ±1). */
export function stepMatch(current: number, count: number, delta: number): number {
  if (count === 0) return -1;
  if (current < 0) return delta > 0 ? 0 : count - 1;
  return (((current + delta) % count) + count) % count;
}

// ── External links ───────────────────────────────────────────────────────

/** A link's host name, lower case and without `www.`, or undefined. */
export function hostOf(url: string | null | undefined): string | undefined {
  if (!url) return undefined;
  try {
    const host = new URL(url).hostname.toLowerCase();
    return host ? host.replace(/^www\./, "") : undefined;
  } catch {
    return undefined;
  }
}

/**
 * Should following `url` ask first? Only with the setting on, only for
 * http(s) links to another site, and not for trusted domains (or their
 * subdomains).
 */
export function needsLinkWarning(
  url: string,
  opts: { enabled: boolean; here: string; trusted: readonly string[] },
): boolean {
  if (!opts.enabled) return false;
  let u: URL;
  try {
    u = new URL(url);
  } catch {
    return false;
  }
  if (u.protocol !== "http:" && u.protocol !== "https:") return false;
  const host = u.hostname.toLowerCase();
  if (host === opts.here.toLowerCase()) return false;
  return !opts.trusted.some((d) => {
    const domain = d
      .trim()
      .toLowerCase()
      .replace(/^www\./, "");
    return domain !== "" && (host === domain || host.endsWith(`.${domain}`) || host === `www.${domain}`);
  });
}

/** A domain as typed (or pasted as a link) for the trusted list, or undefined. */
export function cleanDomain(input: string): string | undefined {
  const raw = input.trim().toLowerCase();
  if (!raw) return undefined;
  const host = hostOf(/^[a-z][a-z0-9+.-]*:\/\//.test(raw) ? raw : `https://${raw}`);
  return host && /^[a-z0-9.-]+\.[a-z0-9-]+$|^[a-z0-9-]+$/.test(host) ? host : undefined;
}

// ── Copying ──────────────────────────────────────────────────────────────

/** `[title](url)`, with the brackets in the title escaped. */
export function markdownLink(title: string, url: string): string {
  const href = url.replace(/[()\s]/g, (c) => (c === "(" ? "%28" : c === ")" ? "%29" : "%20"));
  return `[${title.replace(/([[\]\\])/g, "\\$1")}](${href})`;
}

/**
 * A link to the selected passage (a text fragment, `#:~:text=`). Long
 * passages use their first and last words (`start,end`), which browsers
 * match across the text between.
 */
export function passageLink(url: string, selected: string): string {
  const text = selected.replace(/\s+/g, " ").trim();
  const enc = (s: string) => encodeURIComponent(s).replace(/-/g, "%2D").replace(/,/g, "%2C");
  const base = url.split("#")[0] ?? url;
  if (!text) return base;
  const words = text.split(" ");
  const fragment =
    text.length <= 80 || words.length < 8
      ? enc(text)
      : `${enc(words.slice(0, 4).join(" "))},${enc(words.slice(-4).join(" "))}`;
  return `${base}#:~:text=${fragment}`;
}

/** A Markdown quote of `text`, with its source as a link when there is one. */
export function quoteMarkdown(text: string, title: string, url?: string): string {
  const quoted = text
    .trim()
    .split(/\r?\n/)
    .map((l) => `> ${l}`.trimEnd())
    .join("\n");
  const source = url ? markdownLink(title, url) : title;
  return `${quoted}\n\n— ${source}`;
}

// ── Selection toolbar ────────────────────────────────────────────────────

interface Box {
  top: number;
  left: number;
  width: number;
  height: number;
}

/**
 * Where the selection toolbar goes, relative to its container: centred over
 * the selection, kept inside the container's width, and below the selection
 * when there is no room above in the visible area (or when `below` is asked
 * for: touch screens show their own menu above a selection).
 */
export function barPosition(
  sel: Box,
  container: Box,
  bar: { width: number; height: number },
  opts: { visibleTop: number; gap?: number; below?: boolean },
): { top: number; left: number; below: boolean } {
  const gap = opts.gap ?? 8;
  const centre = sel.left + sel.width / 2 - container.left;
  const maxLeft = Math.max(0, container.width - bar.width);
  const left = Math.min(maxLeft, Math.max(0, centre - bar.width / 2));
  const above = sel.top - gap - bar.height;
  const below = opts.below || above < opts.visibleTop;
  const top = below ? sel.top + sel.height + gap : above;
  return { top: top - container.top, left, below };
}

// ── Attachments ──────────────────────────────────────────────────────────

/** A file's name from its address ("episode 1.mp3"), or undefined. */
export function fileName(url: string): string | undefined {
  let path: string;
  try {
    path = new URL(url).pathname;
  } catch {
    path = url.split(/[?#]/)[0] ?? url;
  }
  const last = path.replace(/\/+$/, "").split("/").pop() ?? "";
  if (!last) return undefined;
  try {
    return decodeURIComponent(last) || undefined;
  } catch {
    return last;
  }
}

/** "512 B", "13 KB", "4.2 MB", "1.25 GB" (decimal units, as legacy). */
export function humanSize(bytes: number): string {
  if (bytes < 1_000) return `${bytes} B`;
  if (bytes < 1_000_000) return `${Math.round(bytes / 1e3)} KB`;
  if (bytes < 1_000_000_000) return `${(bytes / 1e6).toFixed(1)} MB`;
  return `${(bytes / 1e9).toFixed(2)} GB`;
}

// ── Keys in windows over the list ───────────────────────────────────────

/**
 * Whether the focused element keeps `key` from a window's own shortcuts
 * (quick look's and the lightbox's arrows, j / k, Space): a video or audio
 * player's controls take every key, text fields too, and Space or Enter on
 * a button or link presses it.
 */
export function focusOwnsKey(target: EventTarget | null, key: string): boolean {
  if (!(target instanceof Element)) return false;
  if (target instanceof HTMLMediaElement) return true;
  if (target.closest("input, textarea, select, [contenteditable]:not([contenteditable=false])")) return true;
  return (key === " " || key === "Enter") && !!target.closest("button, a[href], summary");
}

/** The longest headline made from a post's text. */
const HEADLINE_MAX = 90;

/** An HTML fragment's text, a space between blocks. Inert: nothing loads or runs. */
export function plainText(html: string): string {
  const spaced = html.replace(/<\/(p|div|li|h[1-6]|blockquote)>|<br\s*\/?>/gi, "$& ");
  return new DOMParser().parseFromString(spaced, "text/html").body.textContent ?? "";
}

/**
 * A headline for an entry without a title (social posts mostly): the start
 * of its text, cut at a word, else its author. `undefined` when it has none.
 */
export function untitledHeadline(e: {
  content_html?: string | null;
  summary?: string | null;
  author?: string | null;
}): string | undefined {
  const source = e.content_html ? plainText(e.content_html) : e.summary;
  const text = source?.replace(/\s+/g, " ").trim();
  if (text) {
    if (text.length <= HEADLINE_MAX) return text;
    const cut = text.slice(0, HEADLINE_MAX);
    const space = cut.lastIndexOf(" ");
    return `${(space > HEADLINE_MAX / 2 ? cut.slice(0, space) : cut).replace(/[\s,.;:!?–—-]+$/, "")}…`;
  }
  return e.author?.trim() || undefined;
}

/** Files that can't play anywhere now (YouTube feeds still list a Flash player). */
export const deadAttachment = (a: { mime?: string | null }) => a.mime === "application/x-shockwave-flash";
