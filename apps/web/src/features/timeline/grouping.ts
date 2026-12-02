// Pure helpers behind the timeline: date group headers, which entries to mark
// read as they scroll by, and how many new entries the current list has.
// Kept apart from the components so they can be tested without a page.

import type { EntrySummary, Library } from "../../api/client";
import type { ListMark } from "../../api/queries";
import type { Scope } from "../layout/state";
import { folderSubtree } from "../library/tree";

/** One row of a timeline: a date header or an entry. */
export type TimelineItem =
  | { kind: "header"; key: string; label: string }
  | { kind: "entry"; entry: EntrySummary; key: string };

/** Words the day labels need, in the current language. */
interface DayWords {
  today: string;
  yesterday: string;
  locale: string;
}

const DAY = 86_400_000;

/** Midnight (local time) of the day `at` falls on. */
function startOfDay(at: Date): number {
  return new Date(at.getFullYear(), at.getMonth(), at.getDate()).getTime();
}

/** Whether two times fall on the same local day (date headers change only then). */
export function sameDay(a: Date, b: Date): boolean {
  return startOfDay(a) === startOfDay(b);
}

/** Date formats, made once per language and style (making one is slow). */
const formats = new Map<string, Intl.DateTimeFormat>();
function format(locale: string, options: Intl.DateTimeFormatOptions): Intl.DateTimeFormat {
  const key = `${locale}|${JSON.stringify(options)}`;
  let f = formats.get(key);
  if (!f) {
    f = new Intl.DateTimeFormat(locale, options);
    formats.set(key, f);
  }
  return f;
}

const WEEKDAY: Intl.DateTimeFormatOptions = { weekday: "long" };
const THIS_YEAR: Intl.DateTimeFormatOptions = { weekday: "short", month: "short", day: "numeric" };
const OTHER_YEAR: Intl.DateTimeFormatOptions = { year: "numeric", month: "short", day: "numeric" };

/** The label of the day starting at `day` (local midnight, ms). */
function dayLabel(day: number, now: Date, words: DayWords): string {
  // Rounded: a day is 23 or 25 hours long when the clocks change.
  const days = Math.round((startOfDay(now) - day) / DAY);
  if (days <= 0) return words.today;
  if (days === 1) return words.yesterday;
  const at = new Date(day);
  if (days < 7) return format(words.locale, WEEKDAY).format(at);
  return format(words.locale, at.getFullYear() === now.getFullYear() ? THIS_YEAR : OTHER_YEAR).format(at);
}

/**
 * The day an entry falls on, as a key and a label: "Today", "Yesterday", a
 * weekday within the last week, then a date (with the year when it isn't
 * this year). Future times count as today. Local time.
 */
export function dayGroup(iso: string, now: Date, words: DayWords): { key: string; label: string } {
  const day = startOfDay(new Date(iso));
  return { key: String(day), label: dayLabel(day, now, words) };
}

/**
 * The rows of a timeline. With `group`, a header goes before the first
 * entry of each day; `dateOf` picks the time that orders the list (when it
 * was read, in History). Only headers get a label (lists run to thousands
 * of entries).
 */
export function timelineItems(
  entries: readonly EntrySummary[],
  group: boolean,
  dateOf: (e: EntrySummary) => string,
  now: Date,
  words: DayWords,
): TimelineItem[] {
  const out: TimelineItem[] = [];
  let last: number | undefined;
  for (const entry of entries) {
    if (group) {
      const day = startOfDay(new Date(dateOf(entry)));
      if (!Object.is(day, last)) {
        // Keys must be unique: a list ordered by another time can come back
        // to a day it already showed.
        out.push({ kind: "header", key: `d${day}-${out.length}`, label: dayLabel(day, now, words) });
        last = day;
      }
    }
    out.push({ kind: "entry", entry, key: `e${entry.id}` });
  }
  return out;
}

/** Where a row of the list is (pixels from the top of the list). */
export interface Placed {
  id: number;
  unread: boolean;
  start: number;
  end: number;
}

/**
 * Unread entries to mark read as the list scrolls: those scrolled past the
 * top (`onScroll`), and those fully on screen (`onRender`). Nothing is
 * scrolled past before the list moves.
 */
export function entriesToMark(
  rows: readonly Placed[],
  top: number,
  height: number,
  opts: { onScroll: boolean; onRender: boolean },
): number[] {
  const out: number[] = [];
  for (const r of rows) {
    if (!r.unread) continue;
    const passed = opts.onScroll && top > 0 && r.end <= top;
    const shown = opts.onRender && r.start >= top - 1 && r.end <= top + height + 1;
    if (passed || shown) out.push(r.id);
  }
  return out;
}

/**
 * Whether the timeline may load another page by itself, when its last rows
 * are in view. A list that also filters on this device (the Videos grid
 * draws only what it can play, a little less than the server's
 * `with_videos` lets through) can get pages that add nothing it shows; its
 * last rows then stay in view and each page would ask for the next, to the
 * feed's first entry (lu-21i). After `max` such pages in a row it stops
 * until `reset` (the person scrolls, or asks for more). Pages are counted
 * as they arrive, so asking twice for the same one counts once; fewer
 * pages (refetched from the top) start over.
 */
export function fillGuard(max = 3) {
  let pages = 0;
  let shown = 0;
  let misses = 0;
  return {
    /** `loaded`: pages loaded; `showing`: entries the list shows. */
    allow(loaded: number, showing: number): boolean {
      if (loaded < pages) misses = 0;
      else if (loaded > pages) misses = showing > shown ? 0 : misses + 1;
      pages = loaded;
      shown = showing;
      return misses < max;
    },
    reset() {
      pages = 0;
      shown = 0;
      misses = 0;
    },
  };
}

/** "Mark above" / "below": which side of the entry, by its timeline time. */
export function relativeBound(above: boolean, oldestFirst: boolean): "newer_than" | "older_than" {
  // Newest first, the entries above are newer; oldest first, older.
  return above !== oldestFirst ? "newer_than" : "older_than";
}

/** The ids above (or below) `id` in a loaded list, still unread. */
export function loadedAround(entries: readonly EntrySummary[], id: number, above: boolean): number[] {
  const at = entries.findIndex((e) => e.id === id);
  if (at < 0) return [];
  const side = above ? entries.slice(0, at) : entries.slice(at + 1);
  return side.filter((e) => !e.read_at).map((e) => e.id);
}

/** Entries that arrived (live `entries_added` events), per feed. */
export interface Arrival {
  feedId: number;
  count: number;
  /** When it arrived (ms). */
  at: number;
  /** The number the server stored them with (`stored_seq`). */
  storedSeq?: number;
}

/** Whether an arrival is newer than what a list showed when it loaded. */
function after(a: Arrival, mark: ListMark): boolean {
  return a.storedSeq !== undefined && mark.storedUpTo !== undefined
    ? a.storedSeq > mark.storedUpTo
    : a.at > mark.loadedAt;
}

/**
 * How many entries arrived for this list since it loaded (`mark`: the same
 * mark "Mark all read" stops at, so what this counts stays unread).
 * `library` holds the feeds the list can show: without hidden feeds, or
 * only those for the Hidden tab's lists.
 */
export function newCount(
  scope: Scope,
  library: Library | undefined,
  arrivals: readonly Arrival[],
  mark: ListMark,
): number {
  const recent = arrivals.filter((a) => after(a, mark));
  if (recent.length === 0) return 0;
  const subs = library?.subscriptions ?? [];
  let feeds: ((feedId: number) => boolean) | undefined;
  switch (scope.kind) {
    case "all":
    case "hidden": {
      const set = new Set(subs.map((s) => s.feed_id));
      feeds = (f) => set.has(f);
      break;
    }
    case "feed":
      feeds = (f) => f === scope.feedId;
      break;
    case "view": {
      const set = new Set(subs.filter((s) => s.view_type === scope.view).map((s) => s.feed_id));
      feeds = (f) => set.has(f);
      break;
    }
    case "folder": {
      const folders = library ? folderSubtree(library, scope.folderId) : new Set<number>();
      const set = new Set(
        subs.filter((s) => s.folder_id != null && folders.has(s.folder_id)).map((s) => s.feed_id),
      );
      feeds = (f) => set.has(f);
      break;
    }
    default:
      // Starred, read later, history: new entries don't land there.
      return 0;
  }
  return recent.filter((a) => feeds(a.feedId)).reduce((n, a) => n + a.count, 0);
}
