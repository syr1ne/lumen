// Pure helpers behind the timeline: date group headers, which entries to mark
// read as they scroll by, and how many new entries the current list has.
// Kept apart from the components so they can be tested without a page.

import type { EntrySummary, Library } from "../../api/client";
import type { Scope } from "../layout/state";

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

/**
 * The day an entry falls on, as a key and a label: "Today", "Yesterday", a
 * weekday within the last week, then a date (with the year when it isn't
 * this year). Future times count as today. Local time.
 */
export function dayGroup(iso: string, now: Date, words: DayWords): { key: string; label: string } {
  const at = new Date(iso);
  const day = startOfDay(at);
  const key = String(day);
  // Rounded: a day is 23 or 25 hours long when the clocks change.
  const days = Math.round((startOfDay(now) - day) / DAY);
  if (days <= 0) return { key, label: words.today };
  if (days === 1) return { key, label: words.yesterday };
  if (days < 7) return { key, label: new Intl.DateTimeFormat(words.locale, { weekday: "long" }).format(at) };
  const sameYear = at.getFullYear() === now.getFullYear();
  const options: Intl.DateTimeFormatOptions = sameYear
    ? { weekday: "short", month: "short", day: "numeric" }
    : { year: "numeric", month: "short", day: "numeric" };
  return { key, label: new Intl.DateTimeFormat(words.locale, options).format(at) };
}

/**
 * The rows of a timeline. With `group`, a header goes before the first
 * entry of each day; `dateOf` picks the time that orders the list (when it
 * was read, in History).
 */
export function timelineItems(
  entries: readonly EntrySummary[],
  group: boolean,
  dateOf: (e: EntrySummary) => string,
  now: Date,
  words: DayWords,
): TimelineItem[] {
  const out: TimelineItem[] = [];
  let last: string | undefined;
  for (const entry of entries) {
    if (group) {
      const day = dayGroup(dateOf(entry), now, words);
      if (day.key !== last) {
        // Keys must be unique: a list ordered by another time can come back
        // to a day it already showed.
        out.push({ kind: "header", key: `d${day.key}-${out.length}`, label: day.label });
        last = day.key;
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
}

/** A folder and all its subfolders. */
function folderAndBelow(library: Library, id: number): Set<number> {
  const out = new Set([id]);
  let grew = true;
  while (grew) {
    grew = false;
    for (const f of library.folders) {
      if (f.parent_id != null && out.has(f.parent_id) && !out.has(f.id)) {
        out.add(f.id);
        grew = true;
      }
    }
  }
  return out;
}

/**
 * How many entries arrived for this list since it loaded (`since`, ms).
 * `library` holds the feeds the list can show: without hidden feeds, or
 * only those for the Hidden tab's lists.
 */
export function newCount(
  scope: Scope,
  library: Library | undefined,
  arrivals: readonly Arrival[],
  since: number,
): number {
  const recent = arrivals.filter((a) => a.at > since);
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
      const folders = library ? folderAndBelow(library, scope.folderId) : new Set<number>();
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
