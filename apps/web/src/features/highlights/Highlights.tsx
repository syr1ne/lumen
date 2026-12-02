// The reader's highlights for the open entry: loads them, and loads the
// highlight layer (marks in the text, the editor, the notes panel) once the
// entry has any or one is being made. Highlighting from the selection
// toolbar or the keyboard starts here.

import { createQuery, useQueryClient } from "@tanstack/solid-query";
import { createEffect, createMemo, createSignal, on, Show } from "solid-js";
import type { Entry } from "../../api/client";
import { toast, toastError } from "../../components/Toasts";
import { t } from "../../i18n";
import { lazyPart } from "../../lib/lazyPart";
import { highlightColor } from "../../lib/prefs";
import { provideCommand } from "../commands/handlers";
import { createHighlight, entryHighlightsQuery, type HighlightBody, setEditing } from "./data";

const Layer = lazyPart(() => import("./Layer"));

export interface HighlightActions {
  /** Highlights a selected range of the article (`note`: then edit its note). */
  create: (range: Range, opts?: { color?: string; note?: boolean }) => Promise<void>;
}

export interface HighlightsProps {
  entry: Entry;
  /** The article's text element. */
  body: () => HTMLElement | undefined;
  /** Bumps each time the text is rendered again (marks are then redone). */
  rendered: () => number;
  /** Which text is on screen. */
  text: () => HighlightBody;
  /** The positioned element the editor is placed in. */
  container: () => HTMLElement | undefined;
  scroller: () => HTMLElement | undefined;
  /** Show the full text (a highlight was made on it). */
  onWantFull?: (() => void) | undefined;
  onReady: (actions: HighlightActions) => void;
}

/** The selection, when it lies in `root`. */
function selectionIn(root: HTMLElement | undefined): Range | undefined {
  const sel = document.getSelection();
  if (!root || !sel || sel.isCollapsed || sel.rangeCount === 0) return undefined;
  const range = sel.getRangeAt(0);
  return root.contains(range.commonAncestorContainer) ? range.cloneRange() : undefined;
}

export function Highlights(props: HighlightsProps) {
  const qc = useQueryClient();
  const query = createQuery(() => entryHighlightsQuery(props.entry.id));
  const list = () => query.data ?? [];
  const [busy, setBusy] = createSignal(false);
  // A new entry (not a refetch of this one): nothing is being edited.
  const entryId = createMemo(() => props.entry.id);
  createEffect(on(entryId, () => setEditing(undefined), { defer: true }));

  const create: HighlightActions["create"] = async (range, opts = {}) => {
    const root = props.body();
    if (!root || busy()) return;
    setBusy(true);
    try {
      const { anchorFromRange, indexText } = await import("./anchor");
      const anchor = anchorFromRange(indexText(root), range);
      if (!anchor) {
        toast({ title: t("highlights.select_first") });
        return;
      }
      document.getSelection()?.removeAllRanges();
      const created = await createHighlight(qc, props.entry.id, {
        quote: anchor.quote,
        prefix: anchor.prefix,
        suffix: anchor.suffix,
        start_offset: anchor.start,
        end_offset: anchor.end,
        body: props.text(),
        color: opts.color ?? highlightColor(),
      });
      if (opts.note) setEditing({ id: created.id, note: true });
    } catch (err) {
      toastError(err);
    } finally {
      setBusy(false);
    }
  };
  props.onReady({ create });

  const fromSelection = (note: boolean) => {
    const range = selectionIn(props.body());
    if (range) void create(range, { note });
    else toast({ title: t("highlights.select_first") });
  };
  provideCommand("entry.highlight", () => fromSelection(false));
  provideCommand("entry.note", () => fromSelection(true));
  provideCommand("entry.highlights_markdown", () => {
    if (list().length === 0) {
      toast({ title: t("highlights.none_here") });
      return;
    }
    void Promise.all([import("./markdown"), import("../media/share")])
      .then(([md, share]) =>
        share.copyLink(
          md.entryMarkdown(
            { title: props.entry.title, url: props.entry.url, feedTitle: props.entry.feed_title },
            list(),
            t("entry.untitled"),
          ),
          t("highlights.markdown_copied"),
        ),
      )
      .catch(toastError);
  });

  return (
    <Show when={list().length > 0}>
      <Layer {...props} list={list} />
    </Show>
  );
}
