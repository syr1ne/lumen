// Highlights on the server and in the query cache, plus the little state
// the reader, its highlight layer and the Highlights view share. Kept small:
// it is in the main bundle (the reader asks for an entry's highlights).

import type { QueryClient } from "@tanstack/solid-query";
import { createSignal } from "solid-js";
import { api, type Schemas, unwrap } from "../../api/client";
import { isHiddenLocked } from "../../api/queries";
import { noteHiddenLocked } from "../hidden/lock";

export type Highlight = Schemas["Highlight"];
export type ListedHighlight = Schemas["ListedHighlight"];
export type HighlightBody = Schemas["HighlightBody"];

export const COLORS = ["yellow", "green", "blue", "pink", "purple"] as const;
export type HighlightColor = (typeof COLORS)[number];

export interface HighlightFilter {
  q?: string;
  feedId?: number;
  /** One category's feeds (Highlights on a category tab). */
  view?: number;
  /** Only hidden feeds' (Hidden › Highlights; needs them unlocked). */
  hidden?: boolean;
}

export const highlightKeys = {
  all: ["highlights"] as const,
  entry: (id: number) => ["highlights", "entry", id] as const,
  list: (f: HighlightFilter) => ["highlights", "list", f] as const,
};

export const entryHighlightsQuery = (entryId: number) => ({
  queryKey: highlightKeys.entry(entryId),
  queryFn: async () =>
    (await unwrap(api.GET("/api/v1/entries/{id}/highlights", { params: { path: { id: entryId } } }))).items,
  // Another device's changes arrive as `highlights_changed`.
  staleTime: 60_000,
});

export async function fetchHighlightPage(f: HighlightFilter, cursor: string | undefined, limit = 50) {
  try {
    return await fetchHighlights(f, cursor, limit);
  } catch (e) {
    // Locked meanwhile (another tab, the server's idle window): follow it.
    if (f.hidden && isHiddenLocked(e)) noteHiddenLocked();
    throw e;
  }
}

function fetchHighlights(f: HighlightFilter, cursor: string | undefined, limit: number) {
  return unwrap(
    api.GET("/api/v1/highlights", {
      params: {
        query: {
          ...(f.q && { q: f.q }),
          ...(f.feedId !== undefined && { feed_id: f.feedId }),
          ...(f.view !== undefined && { view: f.view }),
          ...(f.hidden && { hidden_feeds: true }),
          ...(cursor && { cursor }),
          limit,
        },
      },
    }),
  );
}

interface NewHighlight {
  quote: string;
  prefix: string;
  suffix: string;
  start_offset: number;
  end_offset: number;
  body: HighlightBody;
  color: string;
  note?: string;
}

const byPosition = (a: Highlight, b: Highlight) => a.start_offset - b.start_offset || a.id - b.id;

/** Puts a highlight into its entry's cached list (or takes it out). */
function patchEntry(qc: QueryClient, entryId: number, change: (list: Highlight[]) => Highlight[]) {
  qc.setQueryData<Highlight[]>(highlightKeys.entry(entryId), (old) => change(old ?? []).sort(byPosition));
  // The Highlights view refetches when next shown.
  void qc.invalidateQueries({ queryKey: ["highlights", "list"], refetchType: "none" });
}

export async function createHighlight(qc: QueryClient, entryId: number, input: NewHighlight) {
  const created = await unwrap(
    api.POST("/api/v1/entries/{id}/highlights", { params: { path: { id: entryId } }, body: input }),
  );
  patchEntry(qc, entryId, (list) => [...list.filter((h) => h.id !== created.id), created]);
  return created;
}

export async function updateHighlight(
  qc: QueryClient,
  h: Highlight,
  patch: { color?: string; note?: string },
) {
  const updated = await unwrap(
    api.PATCH("/api/v1/highlights/{id}", { params: { path: { id: h.id } }, body: patch }),
  );
  patchEntry(qc, h.entry_id, (list) => list.map((x) => (x.id === updated.id ? updated : x)));
  return updated;
}

export async function deleteHighlight(qc: QueryClient, h: Highlight) {
  await unwrap(api.DELETE("/api/v1/highlights/{id}", { params: { path: { id: h.id } } }));
  patchEntry(qc, h.entry_id, (list) => list.filter((x) => x.id !== h.id));
}

/** Creates a deleted highlight again (undo); it gets a new id. */
export function restoreHighlight(qc: QueryClient, h: Highlight) {
  return createHighlight(qc, h.entry_id, {
    quote: h.quote,
    prefix: h.prefix,
    suffix: h.suffix,
    start_offset: h.start_offset,
    end_offset: h.end_offset,
    body: h.body,
    color: h.color,
    note: h.note,
  });
}

/** A highlight to scroll to once its entry is open (the Highlights view sets it). */
export const [jumpTo, setJumpTo] = createSignal<{ entryId: number; id: number }>();
/** The highlight whose editor is open in the reader (`note`: start in the note). */
export const [editing, setEditing] = createSignal<{ id: number; note?: boolean }>();
