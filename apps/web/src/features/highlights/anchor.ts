// Highlights in an article's text: turning a selection into an anchor
// (the passage, a little text around it and where it sits), finding anchors
// again after the text changed, and marking them with <mark> elements.
//
// The text is indexed once per pass (legacy rebuilt it for every highlight
// and compared every position: O(H·N·M)). Positions count UTF-16 units of
// the text with whitespace runs collapsed to one space, so they survive
// re-renders, reformatting and Spotlight / code-colour spans.

/** Characters of context kept before and after a passage. */
export const CONTEXT = 48;
/** Occurrences of one passage compared before giving up on finding a better one. */
const MAX_OCCURRENCES = 2000;

export interface TextIndex {
  /** The text nodes, in document order. */
  nodes: Text[];
  /** Where each node starts in the raw text. */
  starts: number[];
  /** The text with whitespace runs collapsed to one space. */
  text: string;
  /** For each character of `text`, its position in the raw text. */
  map: Int32Array;
  /** For each raw position (and the end), how many characters of `text` come before it. */
  before: Int32Array;
}

/** What a highlight needs to be found again. */
export interface Anchor {
  quote: string;
  prefix: string;
  suffix: string;
  start: number;
  end: number;
}

export interface Placed {
  id: number;
  start: number;
  end: number;
  color: string;
}

// Elements whose text isn't article text.
const SKIP = new Set(["SCRIPT", "STYLE", "NOSCRIPT", "TEMPLATE"]);
// Whitespace in these is layout, not text: never wrapped in a mark.
const NO_TEXT = new Set([
  "TABLE",
  "THEAD",
  "TBODY",
  "TFOOT",
  "TR",
  "COLGROUP",
  "UL",
  "OL",
  "DL",
  "PICTURE",
  "VIDEO",
  "AUDIO",
  "SELECT",
]);

/** Whether a UTF-16 unit is whitespace (as `\s`). */
function isSpace(c: number): boolean {
  return (
    c === 32 ||
    (c >= 9 && c <= 13) ||
    c === 0xa0 ||
    c === 0x1680 ||
    (c >= 0x2000 && c <= 0x200a) ||
    c === 0x2028 ||
    c === 0x2029 ||
    c === 0x202f ||
    c === 0x205f ||
    c === 0x3000 ||
    c === 0xfeff
  );
}

/** Collapses whitespace runs to one space (as the index does). */
export function collapse(s: string): string {
  return s.replace(/\s+/g, " ");
}

/** Indexes the text under `root`. */
export function indexText(root: Node): TextIndex {
  const nodes: Text[] = [];
  const starts: number[] = [];
  const parts: string[] = [];
  let length = 0;
  const walk = (node: Node) => {
    for (let c = node.firstChild; c; c = c.nextSibling) {
      if (c.nodeType === 3) {
        const data = (c as Text).data;
        nodes.push(c as Text);
        starts.push(length);
        parts.push(data);
        length += data.length;
      } else if (c.nodeType === 1 && !SKIP.has((c as Element).tagName)) walk(c);
    }
  };
  walk(root);
  const raw = parts.join("");
  const map = new Int32Array(raw.length);
  const before = new Int32Array(raw.length + 1);
  const out = new Uint16Array(raw.length);
  let n = 0;
  let space = false;
  for (let i = 0; i < raw.length; i++) {
    before[i] = n;
    const c = raw.charCodeAt(i);
    if (isSpace(c)) {
      if (space) continue;
      space = true;
      out[n] = 32;
    } else {
      space = false;
      out[n] = c;
    }
    map[n++] = i;
  }
  before[raw.length] = n;
  let text = "";
  for (let i = 0; i < n; i += 8192) {
    text += String.fromCharCode(...out.subarray(i, Math.min(n, i + 8192)));
  }
  return { nodes, starts, text, map: map.subarray(0, n), before };
}

/** The raw text position of a DOM boundary point, or undefined outside the indexed text. */
function rawOffset(index: TextIndex, container: Node, offset: number): number | undefined {
  const { nodes, starts } = index;
  if (container.nodeType === 3) {
    const at = nodes.indexOf(container as Text);
    if (at >= 0) return (starts[at] ?? 0) + Math.min(offset, (container as Text).length);
  }
  const doc = container.ownerDocument;
  if (!doc) return undefined;
  const point = doc.createRange();
  point.setStart(container, offset);
  // The first text node at or after the point.
  let lo = 0;
  let hi = nodes.length;
  while (lo < hi) {
    const mid = (lo + hi) >> 1;
    const node = nodes[mid] as Text;
    if (point.comparePoint(node, node.length) < 0) lo = mid + 1;
    else hi = mid;
  }
  if (lo >= nodes.length) return index.before.length - 1;
  const node = nodes[lo] as Text;
  // The point is inside this node (a Text container we didn't index) or before it.
  return point.comparePoint(node, 0) >= 0 ? (starts[lo] ?? 0) : (starts[lo] ?? 0) + offset;
}

/** The anchor for a selected range, or undefined when it holds no text. */
export function anchorFromRange(index: TextIndex, range: Range): Anchor | undefined {
  const a = rawOffset(index, range.startContainer, range.startOffset);
  const b = rawOffset(index, range.endContainer, range.endOffset);
  if (a === undefined || b === undefined || b <= a) return undefined;
  const text = index.text;
  let start = index.before[a] ?? 0;
  let end = index.before[b] ?? 0;
  while (start < end && text.charCodeAt(start) === 32) start++;
  while (end > start && text.charCodeAt(end - 1) === 32) end--;
  if (end <= start) return undefined;
  return {
    quote: text.slice(start, end),
    prefix: text.slice(Math.max(0, start - CONTEXT), start),
    suffix: text.slice(end, end + CONTEXT),
    start,
    end,
  };
}

/** Characters `a` and `b` share at their ends. */
function sharedTail(text: string, end: number, ctx: string): number {
  let n = 0;
  while (n < ctx.length && end - n - 1 >= 0 && text[end - n - 1] === ctx[ctx.length - n - 1]) n++;
  return n;
}
function sharedHead(text: string, start: number, ctx: string): number {
  let n = 0;
  while (n < ctx.length && start + n < text.length && text[start + n] === ctx[n]) n++;
  return n;
}

export interface Found {
  start: number;
  end: number;
  /** Found by its context only: the passage itself changed. */
  approximate: boolean;
}

/**
 * Where an anchor is in the indexed text. `sameText`: the text is the one
 * the highlight was made on, so its offsets are tried first.
 */
export function locate(
  text: string,
  h: { quote: string; prefix: string; suffix: string; start_offset: number },
  sameText: boolean,
): Found | undefined {
  const quote = collapse(h.quote).trim();
  if (!quote) return undefined;
  const prefix = collapse(h.prefix);
  const suffix = collapse(h.suffix);
  // Where it was: nothing moved.
  if (sameText && text.startsWith(quote, h.start_offset)) {
    return { start: h.start_offset, end: h.start_offset + quote.length, approximate: false };
  }
  // Every occurrence; the one whose surroundings match best (then the
  // nearest to where it was).
  let best = -1;
  let bestScore = -1;
  let bestDistance = Number.POSITIVE_INFINITY;
  let seen = 0;
  for (let at = text.indexOf(quote); at !== -1; at = text.indexOf(quote, at + 1)) {
    const score = sharedTail(text, at, prefix) + sharedHead(text, at + quote.length, suffix);
    const distance = Math.abs(at - h.start_offset);
    if (score > bestScore || (score === bestScore && distance < bestDistance)) {
      best = at;
      bestScore = score;
      bestDistance = distance;
    }
    if (++seen >= MAX_OCCURRENCES) break;
  }
  if (best >= 0) return { start: best, end: best + quote.length, approximate: false };
  return byContext(text, quote, prefix, suffix, h.start_offset);
}

/**
 * The passage was edited: find the text between its context, when both
 * sides are long enough to trust and the gap is about the passage's length.
 */
function byContext(
  text: string,
  quote: string,
  prefix: string,
  suffix: string,
  near: number,
): Found | undefined {
  const before = prefix.trimStart();
  const after = suffix.trimEnd();
  if (before.trim().length < 8 || after.trim().length < 8) return undefined;
  const min = Math.floor(quote.length / 2);
  const max = Math.ceil(quote.length * 1.5) + 16;
  let found: Found | undefined;
  let distance = Number.POSITIVE_INFINITY;
  let seen = 0;
  for (let p = text.indexOf(before); p !== -1; p = text.indexOf(before, p + 1)) {
    const from = p + before.length;
    const s = text.indexOf(after, from + min);
    if (s !== -1 && s - from <= max) {
      let start = from;
      let end = s;
      while (start < end && text.charCodeAt(start) === 32) start++;
      while (end > start && text.charCodeAt(end - 1) === 32) end--;
      if (end > start && Math.abs(start - near) < distance) {
        found = { start, end, approximate: true };
        distance = Math.abs(start - near);
      }
    }
    if (++seen >= 200) break;
  }
  return found;
}

/** Removes the marks `markAll` added. */
export function unmarkAll(root: Element): void {
  const parents = new Set<Node>();
  for (const mark of root.querySelectorAll("mark.hl")) {
    const parent = mark.parentNode;
    if (!parent) continue;
    while (mark.firstChild) parent.insertBefore(mark.firstChild, mark);
    mark.remove();
    parents.add(parent);
  }
  for (const p of parents) p.normalize();
}

interface Segment {
  from: number;
  to: number;
  top: Placed;
  ids: number[];
}

/**
 * Wraps each placed highlight's text in `<mark class="hl">` without
 * breaking the markup: one mark per text node piece, so a passage across
 * paragraphs, links or emphasis keeps them. Overlapping highlights split
 * into pieces; each piece shows the innermost (then newest) highlight and
 * names all of them in `data-hls`. `index` must be fresh (no marks yet).
 */
export function markAll(index: TextIndex, placed: readonly Placed[]): void {
  const { nodes, starts, map } = index;
  const ranges = placed
    .filter((p) => p.end > p.start && p.end <= map.length)
    .map((p) => ({ p, from: map[p.start] ?? 0, to: (map[p.end - 1] ?? 0) + 1 }))
    .sort((a, b) => a.from - b.from);
  if (ranges.length === 0) return;
  // Pieces where the set of highlights is the same.
  const points = [...new Set(ranges.flatMap((r) => [r.from, r.to]))].sort((a, b) => a - b);
  const segments: Segment[] = [];
  const active: typeof ranges = [];
  let next = 0;
  for (let i = 0; i < points.length - 1; i++) {
    const from = points[i] as number;
    const to = points[i + 1] as number;
    while (next < ranges.length && (ranges[next]?.from ?? 0) <= from)
      active.push(ranges[next++] as (typeof ranges)[0]);
    for (let j = active.length - 1; j >= 0; j--) if ((active[j]?.to ?? 0) <= from) active.splice(j, 1);
    if (active.length === 0) continue;
    let top = active[0] as (typeof ranges)[0];
    for (const r of active) {
      const len = r.to - r.from;
      const topLen = top.to - top.from;
      if (len < topLen || (len === topLen && r.p.id > top.p.id)) top = r;
    }
    segments.push({ from, to, top: top.p, ids: active.map((r) => r.p.id) });
  }
  // From the end backwards: splitting a text node keeps its head (and its
  // start) in place, so the earlier pieces' positions stay right.
  const doc = nodes[0]?.ownerDocument;
  if (!doc) return;
  for (let s = segments.length - 1; s >= 0; s--) {
    const seg = segments[s] as Segment;
    // The last node starting before the segment's end.
    let lo = 0;
    let hi = nodes.length - 1;
    while (lo < hi) {
      const mid = (lo + hi + 1) >> 1;
      if ((starts[mid] ?? 0) < seg.to) lo = mid;
      else hi = mid - 1;
    }
    for (let i = lo; i >= 0; i--) {
      const start = starts[i] ?? 0;
      const node = nodes[i] as Text;
      if (start + node.length <= seg.from) {
        if (start < seg.from) break;
        continue;
      }
      const a = Math.max(seg.from - start, 0);
      const b = Math.min(seg.to - start, node.length);
      if (b <= a) continue;
      if (b < node.length) node.splitText(b);
      const piece = a > 0 ? node.splitText(a) : node;
      const parent = piece.parentNode;
      if (!parent) continue;
      if (!/\S/.test(piece.data) && NO_TEXT.has((parent as Element).tagName)) continue;
      const mark = doc.createElement("mark");
      mark.className = "hl";
      mark.dataset.hl = String(seg.top.id);
      mark.dataset.color = seg.top.color;
      mark.dataset.hls = seg.ids.join(" ");
      if (seg.ids.length > 1) mark.dataset.overlap = "";
      parent.insertBefore(mark, piece);
      mark.append(piece);
    }
  }
}

/** The marks of one highlight (it may also be under another one). */
export function marksOf(root: Element, id: number): HTMLElement[] {
  return [...root.querySelectorAll<HTMLElement>(`mark.hl[data-hls~="${id}"]`)];
}
