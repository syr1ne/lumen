// The open entry's highlights on screen (loaded once an entry has any):
// marks over the article's text, redone whenever the text is rendered again
// (full text, Spotlight, code colours) or the list changes; the editor that
// opens from a mark (colour, note, delete with undo); and the notes panel
// under the article.

import { useQueryClient } from "@tanstack/solid-query";
import {
  createEffect,
  createMemo,
  createSignal,
  createUniqueId,
  For,
  on,
  onCleanup,
  onMount,
  Show,
  untrack,
} from "solid-js";
import { Icon } from "../../components/Icon";
import { toast, toastError } from "../../components/Toasts";
import { t } from "../../i18n";
import { setHighlightColor } from "../../lib/prefs";
import { saveBlob } from "../../lib/save";
import { uiZoom } from "../../lib/uiZoom";
import { offerUndo } from "../../lib/undo";
import { copyLink } from "../media/share";
import { barPosition } from "../reader/extras";
import { type Found, indexText, locate, markAll, marksOf, type Placed, unmarkAll } from "./anchor";
import {
  COLORS,
  deleteHighlight,
  editing,
  type Highlight,
  type HighlightColor,
  jumpTo,
  restoreHighlight,
  setEditing,
  setJumpTo,
  updateHighlight,
} from "./data";
import type { HighlightsProps } from "./Highlights";
import { entryMarkdown } from "./markdown";

type LayerProps = Omit<HighlightsProps, "onReady"> & { list: () => Highlight[] };

const colorLabel = (c: string) => t(`highlights.color_${c}` as "highlights.color_yellow");

/** Notes save a moment after typing stops, and when the field is left. */
function useNoteSaver(save: (note: string) => Promise<unknown>) {
  let timer: ReturnType<typeof setTimeout> | undefined;
  let pending: string | undefined;
  const flush = () => {
    clearTimeout(timer);
    if (pending === undefined) return;
    const note = pending;
    pending = undefined;
    void save(note).catch(toastError);
  };
  onCleanup(flush);
  return {
    input(note: string) {
      pending = note;
      clearTimeout(timer);
      timer = setTimeout(flush, 700);
    },
    flush,
  };
}

/** Shows `value` in a note field, except while someone types in it. */
function followNote(el: () => HTMLTextAreaElement | undefined, value: () => string | undefined) {
  createEffect(() => {
    const field = el();
    const note = value();
    if (field && note !== undefined && document.activeElement !== field && field.value !== note) {
      field.value = note;
    }
  });
}

export default function Layer(props: LayerProps) {
  const qc = useQueryClient();
  // Where each highlight is in the text on screen; undefined until marked.
  const [found, setFound] = createSignal<ReadonlyMap<number, Found>>();

  // Mark the highlights: after every render of the text, and when they change.
  createEffect(() => {
    props.rendered();
    const root = props.body();
    const list = props.list();
    const text = props.text();
    // The list and the text must be the same entry's (they load separately).
    if (!root || list.some((h) => h.entry_id !== props.entry.id)) return;
    untrack(() => {
      unmarkAll(root);
      const index = indexText(root);
      const where = new Map<number, Found>();
      const placed: Placed[] = [];
      for (const h of list) {
        const f = locate(index.text, h, h.body === text);
        if (!f) continue;
        where.set(h.id, f);
        placed.push({ id: h.id, start: f.start, end: f.end, color: h.color });
      }
      markAll(index, placed);
      setFound(where);
    });
  });
  onCleanup(() => {
    const root = props.body();
    if (root) unmarkAll(root);
  });

  const missing = createMemo(() => props.list().filter((h) => !found()?.has(h.id)));
  // Made on the full text but the feed's is on screen: show the full text,
  // once per entry (people can switch back).
  let autoFullFor: number | undefined;
  createEffect(
    on(found, (where) => {
      if (!where || autoFullFor === props.entry.id || props.text() === "full") return;
      autoFullFor = props.entry.id;
      if (missing().some((h) => h.body === "full")) props.onWantFull?.();
    }),
  );

  const scrollTo = (id: number) => {
    const root = props.body();
    const first = root ? marksOf(root, id)[0] : undefined;
    if (!first) return false;
    first.scrollIntoView({ block: "center" });
    for (const m of marksOf(root as HTMLElement, id)) {
      m.dataset.flash = "";
      setTimeout(() => delete m.dataset.flash, 1200);
    }
    return true;
  };

  // The Highlights view asked for one of these.
  createEffect(
    on([found, jumpTo], ([where, jump]) => {
      if (!where || !jump || jump.entryId !== props.entry.id) return;
      const h = props.list().find((x) => x.id === jump.id);
      if (h && !where.has(h.id) && h.body === "full" && props.text() !== "full" && props.onWantFull) {
        props.onWantFull();
        return;
      }
      setJumpTo(undefined);
      if (!h || !scrollTo(h.id)) toast({ title: t("highlights.not_found") });
    }),
  );

  // A click on a mark opens its editor (not on links, not while selecting).
  createEffect(() => {
    const root = props.body();
    if (!root) return;
    const onClick = (e: MouseEvent) => {
      const mark = (e.target as Element | null)?.closest?.("mark.hl");
      if (!(mark instanceof HTMLElement) || mark.closest("a[href]")) return;
      if (document.getSelection()?.isCollapsed === false) return;
      const id = Number(mark.dataset.hl);
      if (Number.isFinite(id)) setEditing({ id });
    };
    root.addEventListener("click", onClick);
    onCleanup(() => root.removeEventListener("click", onClick));
  });

  const remove = async (h: Highlight) => {
    if (editing()?.id === h.id) setEditing(undefined);
    await deleteHighlight(qc, h);
    offerUndo(t("highlights.deleted"), () => restoreHighlight(qc, h));
  };
  const recolor = (h: Highlight, color: HighlightColor) => {
    setHighlightColor(color);
    void updateHighlight(qc, h, { color }).catch(toastError);
  };

  const markdown = () =>
    entryMarkdown(
      { title: props.entry.title, url: props.entry.url, feedTitle: props.entry.feed_title },
      props.list(),
      t("entry.untitled"),
    );

  const current = () => {
    const e = editing();
    return e ? props.list().find((h) => h.id === e.id) : undefined;
  };

  return (
    <>
      <Show when={current()}>
        {(h) => (
          <Editor
            highlight={h()}
            startInNote={editing()?.note === true}
            body={props.body}
            container={props.container}
            scroller={props.scroller}
            onColor={(c) => recolor(h(), c)}
            onNote={(note) => updateHighlight(qc, h(), { note })}
            onDelete={() => void remove(h()).catch(toastError)}
            onClose={() => setEditing(undefined)}
          />
        )}
      </Show>
      <Panel
        list={props.list()}
        scroller={props.scroller}
        found={found() ?? new Map()}
        text={props.text()}
        onWantFull={props.onWantFull}
        onShow={(h) => scrollTo(h.id)}
        onColor={recolor}
        onNote={(h, note) => updateHighlight(qc, h, { note })}
        onDelete={(h) => void remove(h).catch(toastError)}
        onCopy={() => void copyLink(markdown(), t("highlights.markdown_copied"))}
        onDownload={() =>
          void saveBlob(
            new Blob([markdown()], { type: "text/markdown" }),
            `lumen-highlights-${props.entry.id}.md`,
          ).catch(toastError)
        }
      />
    </>
  );
}

/** Colour cells, the chosen one pressed. */
function Colors(props: { value: string; onPick: (c: HighlightColor) => void; small?: boolean }) {
  return (
    <For each={COLORS}>
      {(c) => (
        <button
          type="button"
          class="cell hl-swatch"
          classList={{ small: !!props.small }}
          data-color={c}
          aria-pressed={props.value === c}
          aria-label={colorLabel(c)}
          title={colorLabel(c)}
          onClick={() => props.onPick(c)}
        >
          <span class="hl-dot" aria-hidden="true" />
        </button>
      )}
    </For>
  );
}

/** Colour, note and delete for one highlight, next to its mark. */
function Editor(props: {
  highlight: Highlight;
  startInNote: boolean;
  body: () => HTMLElement | undefined;
  container: () => HTMLElement | undefined;
  scroller: () => HTMLElement | undefined;
  onColor: (c: HighlightColor) => void;
  onNote: (note: string) => Promise<unknown>;
  onDelete: () => void;
  onClose: () => void;
}) {
  const id = createUniqueId();
  let box: HTMLDivElement | undefined;
  const [note, setNote] = createSignal<HTMLTextAreaElement>();
  const [pos, setPos] = createSignal<{ top: number; left: number }>();
  const saver = useNoteSaver((text) => props.onNote(text));
  followNote(note, () => props.highlight.note);
  const place = () => {
    const root = props.body();
    const container = props.container();
    const marks = root ? marksOf(root, props.highlight.id) : [];
    const first = marks[0];
    if (!first || !container) {
      setPos(undefined);
      return;
    }
    const a = first.getBoundingClientRect();
    const z = (marks[marks.length - 1] as HTMLElement).getBoundingClientRect();
    const sel = { left: a.left, top: a.top, width: a.width, height: z.bottom - a.top };
    // Placed in window pixels, set in the zoomed app's (interface size).
    const k = uiZoom(container);
    const p = barPosition(
      sel,
      container.getBoundingClientRect(),
      { width: (box?.offsetWidth || 320) * k, height: (box?.offsetHeight || 200) * k },
      { visibleTop: props.scroller()?.getBoundingClientRect().top ?? 0, below: true },
    );
    setPos({ top: p.top / k, left: p.left / k });
  };
  // Placed again when the marks are redone (another colour, a new render).
  createEffect(
    on(
      () => [props.highlight.id, props.highlight.color],
      () => requestAnimationFrame(place),
    ),
  );
  onMount(() => {
    requestAnimationFrame(() => {
      place();
      if (props.startInNote) note()?.focus({ preventScroll: true });
      else box?.querySelector<HTMLElement>("[aria-pressed=true]")?.focus({ preventScroll: true });
    });
    const away = (e: PointerEvent) => {
      const target = e.target as Node;
      if (box?.contains(target)) return;
      if (target instanceof Element && target.closest("mark.hl")) return;
      close();
    };
    document.addEventListener("pointerdown", away, true);
    onCleanup(() => document.removeEventListener("pointerdown", away, true));
  });
  const close = () => {
    saver.flush();
    props.onClose();
  };
  /** Closed from the keyboard or its buttons: focus goes back to the article, not to the page. */
  const closeHere = () => {
    close();
    props.scroller()?.focus({ preventScroll: true });
  };
  return (
    <div
      ref={box}
      class="hl-editor"
      role="dialog"
      aria-labelledby={id}
      hidden={!pos()}
      // A measured position (from the mark's box), so physical `left`.
      style={pos() ? { top: `${pos()?.top}px`, left: `${pos()?.left}px` } : undefined}
      onKeyDown={(e) => {
        if (e.key === "Escape") {
          e.stopPropagation();
          closeHere();
        }
      }}
    >
      <div class="hl-editor-head">
        <h2 id={id} class="label">
          {t("highlights.edit")}
        </h2>
        <button type="button" class="icon-button small" aria-label={t("action.close")} onClick={closeHere}>
          <Icon name="x" size={14} />
        </button>
      </div>
      <fieldset class="cells hl-colors" aria-label={t("highlights.color")}>
        <Colors value={props.highlight.color} onPick={props.onColor} />
      </fieldset>
      <textarea
        ref={setNote}
        class="hl-note-input"
        rows={3}
        maxLength={10_000}
        aria-label={t("highlights.note")}
        placeholder={t("highlights.note_placeholder")}
        onInput={(e) => saver.input(e.currentTarget.value)}
        onBlur={() => saver.flush()}
      />
      <div class="cells hl-editor-actions">
        <button
          type="button"
          class="cell danger"
          onClick={() => {
            props.onDelete();
            props.scroller()?.focus({ preventScroll: true });
          }}
        >
          <Icon name="trash" size={16} />
          {t("highlights.delete")}
        </button>
        <button type="button" class="cell" onClick={closeHere}>
          {t("highlights.done")}
        </button>
      </div>
    </div>
  );
}

/** The entry's highlights and notes, under the article. */
function Panel(props: {
  list: Highlight[];
  /** The article's scroller: focus goes there when the last highlight is deleted. */
  scroller: () => HTMLElement | undefined;
  found: ReadonlyMap<number, Found>;
  text: string;
  onWantFull?: (() => void) | undefined;
  onShow: (h: Highlight) => void;
  onColor: (h: Highlight, c: HighlightColor) => void;
  onNote: (h: Highlight, note: string) => Promise<unknown>;
  onDelete: (h: Highlight) => void;
  onCopy: () => void;
  onDownload: () => void;
}) {
  const id = createUniqueId();
  // Keyed by id: a saved note or colour mustn't recreate the item (and its
  // focused note field).
  const byId = createMemo(() => new Map(props.list.map((h) => [h.id, h])));
  const ids = createMemo(() => props.list.map((h) => h.id));
  return (
    <section class="hl-panel" aria-labelledby={id}>
      <div class="hl-panel-head cells">
        <h2 id={id} class="label">
          <Icon name="highlight" size={14} /> {t("highlights.title")}
          <span class="count">{props.list.length}</span>
        </h2>
        <button
          type="button"
          class="icon-button"
          aria-label={t("highlights.copy_markdown")}
          title={t("highlights.copy_markdown")}
          onClick={() => props.onCopy()}
        >
          <Icon name="copy" />
        </button>
        <button
          type="button"
          class="icon-button"
          aria-label={t("highlights.download_markdown")}
          title={t("highlights.download_markdown")}
          onClick={() => props.onDownload()}
        >
          <Icon name="download" />
        </button>
      </div>
      <ul class="hl-items">
        <For each={ids()}>
          {(hid) => {
            // The last known version, while a deleted one is on its way out.
            let last = byId().get(hid) as Highlight;
            const h = () => {
              last = byId().get(hid) ?? last;
              return last;
            };
            const [field, setField] = createSignal<HTMLTextAreaElement>();
            const saver = useNoteSaver((note) => props.onNote(h(), note));
            followNote(field, () => byId().get(hid)?.note);
            const shown = () => props.found.has(hid);
            const inFull = () => h().body === "full" && props.text !== "full";
            return (
              <li class="hl-item" data-color={h().color} data-missing={shown() ? undefined : ""}>
                <button
                  type="button"
                  class="hl-quote"
                  title={shown() ? t("highlights.show_in_article") : undefined}
                  aria-disabled={!shown()}
                  onClick={() => {
                    if (shown()) props.onShow(h());
                  }}
                >
                  {h().quote}
                </button>
                <Show when={!shown()}>
                  <p class="hl-missing small muted">
                    {inFull() ? t("highlights.in_full_text") : t("highlights.not_in_text")}
                    <Show when={inFull() && props.onWantFull}>
                      {(want) => (
                        <button type="button" class="button small" onClick={() => want()()}>
                          {t("reader.show_full_text")}
                        </button>
                      )}
                    </Show>
                  </p>
                </Show>
                <textarea
                  ref={setField}
                  class="hl-note-input"
                  rows={1}
                  maxLength={10_000}
                  aria-label={t("highlights.note_for", { quote: h().quote.slice(0, 40) })}
                  placeholder={t("highlights.note_placeholder")}
                  onInput={(e) => saver.input(e.currentTarget.value)}
                  onBlur={() => saver.flush()}
                />
                <fieldset class="cells hl-item-tools" aria-label={t("highlights.color")}>
                  <Colors value={h().color} onPick={(c) => props.onColor(h(), c)} small />
                  <button
                    type="button"
                    class="icon-button small hl-delete"
                    aria-label={t("highlights.delete")}
                    title={t("highlights.delete")}
                    onClick={(e) => {
                      // Its row goes: the focus moves on to the next highlight
                      // (or the one before; the article after the last), not
                      // to the page.
                      const row = e.currentTarget.closest("li");
                      const near = (
                        row?.nextElementSibling ?? row?.previousElementSibling
                      )?.querySelector<HTMLElement>(".hl-quote");
                      (near ?? props.scroller())?.focus({ preventScroll: true });
                      props.onDelete(h());
                    }}
                  >
                    <Icon name="trash" size={16} />
                  </button>
                </fieldset>
              </li>
            );
          }}
        </For>
      </ul>
    </section>
  );
}
