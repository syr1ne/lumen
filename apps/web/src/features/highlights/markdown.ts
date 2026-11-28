// Highlights as Markdown: one entry's (the reader's panel) or all of them
// (the Highlights view), each passage as a quote with its note under it.
// Loaded on first use.

import { toast } from "../../components/Toasts";
import { t } from "../../i18n";
import { safeUrl } from "../../lib/html";
import { saveBlob } from "../../lib/save";
import { markdownLink } from "../reader/extras";
import { fetchHighlightPage, type HighlightFilter, type ListedHighlight } from "./data";

interface EntryInfo {
  title?: string | null | undefined;
  url?: string | null | undefined;
  feedTitle?: string | null | undefined;
}

interface Passage {
  quote: string;
  note: string;
  entry_id: number;
  start_offset: number;
}

function passages(list: readonly Passage[]): string {
  return [...list]
    .sort((a, b) => a.start_offset - b.start_offset)
    .map((h) => {
      const quote = `> ${h.quote.trim()}`;
      const note = h.note.trim();
      return note ? `${quote}\n\n${note}` : quote;
    })
    .join("\n\n");
}

function heading(level: string, entry: EntryInfo, untitled: string): string {
  const title = entry.title?.trim() || untitled;
  // A feed's link only when it's a web or mail address (never `javascript:`).
  const url = safeUrl(entry.url);
  const head = `${level} ${url ? markdownLink(title, url) : title}`;
  return entry.feedTitle ? `${head}\n\n*${entry.feedTitle}*` : head;
}

/** One entry's highlights, in reading order. */
export function entryMarkdown(entry: EntryInfo, list: readonly Passage[], untitled: string): string {
  return `${heading("#", entry, untitled)}\n\n${passages(list)}\n`;
}

/**
 * Highlights of many entries under one title: entries in the order their
 * newest highlight comes in `list`, passages in reading order.
 */
export function allMarkdown(
  title: string,
  list: readonly (Passage & {
    entry_title?: string | null;
    entry_url?: string | null;
    feed_title: string;
  })[],
  untitled: string,
): string {
  const groups = new Map<number, (typeof list)[number][]>();
  for (const h of list) {
    const group = groups.get(h.entry_id);
    if (group) group.push(h);
    else groups.set(h.entry_id, [h]);
  }
  const parts = [`# ${title}`];
  for (const group of groups.values()) {
    const first = group[0];
    if (!first) continue;
    const entry = { title: first.entry_title, url: first.entry_url, feedTitle: first.feed_title };
    parts.push(`${heading("##", entry, untitled)}\n\n${passages(group)}`);
  }
  return `${parts.join("\n\n")}\n`;
}

/** Downloads every highlight the filter matches as one Markdown file. */
export async function exportAll(filter: HighlightFilter): Promise<void> {
  const all: ListedHighlight[] = [];
  let cursor: string | undefined;
  do {
    const page = await fetchHighlightPage(filter, cursor, 500);
    all.push(...page.items);
    cursor = page.next_cursor ?? undefined;
  } while (cursor);
  if (all.length === 0) {
    toast({ title: t("highlights.none") });
    return;
  }
  const text = allMarkdown(t("highlights.title"), all, t("entry.untitled"));
  await saveBlob(new Blob([text], { type: "text/markdown" }), "lumen-highlights.md");
  toast({ title: t("highlights.exported", { n: all.length }) });
}
