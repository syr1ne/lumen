// The toolbar over selected text in an article: highlight it (in a colour,
// or with a note), copy it, copy a link to the passage, copy it as a quote,
// or save a quote card. It follows the
// selection however it was made (mouse, keyboard or touch), and sits in the
// article right after the text, so Tab from a selection reaches it.

import { createSignal, For, onCleanup, onMount, Show } from "solid-js";
import type { EntrySummary } from "../../api/client";
import { Icon } from "../../components/Icon";
import { toastError } from "../../components/Toasts";
import { t } from "../../i18n";
import { WAVES } from "../../lib/boxyWave";
import { createOverlayWave } from "../../lib/boxyWave/solid";
import { safeUrl } from "../../lib/html";
import { highlightColor, setHighlightColor } from "../../lib/prefs";
import { uiZoom } from "../../lib/uiZoom";
import { COLORS } from "../highlights/data";
import { copyLink } from "../media/share";
import { barPosition, passageLink, quoteMarkdown } from "./extras";

const coarse = () => typeof matchMedia === "function" && matchMedia("(pointer: coarse)").matches;

export default function SelectionBar(props: {
  /** The article text: only selections inside it count. */
  root: () => HTMLElement | undefined;
  /** The positioned element the bar is placed in. */
  container: () => HTMLElement | undefined;
  scroller: () => HTMLElement | undefined;
  entry: Pick<EntrySummary, "title" | "url">;
  /** Highlights the selection (the reader only). */
  onHighlight?: ((range: Range, opts: { color?: string; note?: boolean }) => unknown) | undefined;
}) {
  const [pos, setPos] = createSignal<{ top: number; left: number; below: boolean }>();
  const [text, setText] = createSignal("");
  // The colour choices, shown in place of the other buttons.
  const [colors, setColors] = createSignal(false);
  let saved: Range | undefined;
  let bar: HTMLDivElement | undefined;
  let pointerDown = false;
  let timer: ReturnType<typeof setTimeout> | undefined;
  // It floats over the article: captured as it goes, the ash carries on alone.
  const waveRef = createOverlayWave(() => pos() !== undefined, "selection-bar", WAVES.quickSmall);

  const hide = () => {
    setPos(undefined);
    setText("");
    setColors(false);
    saved = undefined;
  };
  const update = () => {
    const root = props.root();
    const container = props.container();
    const sel = document.getSelection();
    if (!root || !container || !sel || sel.isCollapsed || sel.rangeCount === 0) return hide();
    const range = sel.getRangeAt(0);
    if (!root.contains(range.commonAncestorContainer)) return hide();
    const selected = sel.toString().trim();
    if ([...selected].length < 2) return hide();
    const rects = range.getClientRects();
    const box = rects.length > 0 ? range.getBoundingClientRect() : undefined;
    if (!box || (box.width === 0 && box.height === 0)) return hide();
    const visibleTop = props.scroller()?.getBoundingClientRect().top ?? 0;
    if (selected !== text()) setColors(false);
    saved = range.cloneRange();
    setText(selected);
    // Placed in window pixels, set in the zoomed app's (interface size).
    const k = uiZoom(container);
    const p = barPosition(
      box,
      container.getBoundingClientRect(),
      { width: (bar?.offsetWidth || 320) * k, height: (bar?.offsetHeight || 48) * k },
      // Touch screens show their own menu above a selection.
      { visibleTop, below: coarse() },
    );
    setPos({ ...p, top: p.top / k, left: p.left / k });
  };
  // Selections change while dragging: wait until the pointer is up and the
  // selection has settled (touch handles fire many changes).
  const schedule = () => {
    clearTimeout(timer);
    if (pointerDown) return;
    timer = setTimeout(() => {
      const wasShown = pos() !== undefined;
      update();
      // Just shown: place it again with its real size before it is painted
      // (its dissolve starts after this), and once more on the next frame.
      if (!wasShown && pos()) update();
      if (pos()) requestAnimationFrame(update);
    }, 120);
  };
  const onDown = (e: PointerEvent) => {
    if (bar?.contains(e.target as Node)) return;
    pointerDown = true;
  };
  const onUp = () => {
    if (!pointerDown) return;
    pointerDown = false;
    schedule();
  };
  onMount(() => {
    // Loaded by the first selection: show for it too.
    schedule();
    document.addEventListener("selectionchange", schedule);
    document.addEventListener("pointerdown", onDown, true);
    document.addEventListener("pointerup", onUp, true);
    document.addEventListener("pointercancel", onUp, true);
  });
  onCleanup(() => {
    clearTimeout(timer);
    document.removeEventListener("selectionchange", schedule);
    document.removeEventListener("pointerdown", onDown, true);
    document.removeEventListener("pointerup", onUp, true);
    document.removeEventListener("pointercancel", onUp, true);
  });

  const url = () => safeUrl(props.entry.url);
  const title = () => props.entry.title?.trim() || t("entry.untitled");
  const run = (work: () => Promise<void>) => {
    const done = work();
    hide();
    void done.catch(toastError);
  };
  // Buttons keep the selection: pressing them mustn't move focus first.
  const keep = (e: Event) => e.preventDefault();
  const highlight = (opts: { color?: string; note?: boolean }) => {
    const r = saved;
    hide();
    if (r) void props.onHighlight?.(r, opts);
  };

  return (
    <Show when={pos()}>
      {(p) => (
        <div
          ref={(el) => {
            bar = el;
            waveRef(el);
          }}
          class="selection-bar cells"
          role="toolbar"
          aria-label={t("reader.selection")}
          data-below={p().below ? "" : undefined}
          // A measured position (from the selection's box), so physical `left`.
          style={{ top: `${p().top}px`, left: `${p().left}px` }}
          onKeyDown={(e) => {
            if (e.key === "Escape") {
              e.stopPropagation();
              hide();
            }
          }}
        >
          <Show when={props.onHighlight && colors()}>
            <For each={COLORS}>
              {(c) => (
                <button
                  type="button"
                  class="cell hl-swatch"
                  data-color={c}
                  aria-pressed={highlightColor() === c}
                  aria-label={t(`highlights.color_${c}` as "highlights.color_yellow")}
                  title={t(`highlights.color_${c}` as "highlights.color_yellow")}
                  onPointerDown={keep}
                  onClick={() => {
                    setHighlightColor(c);
                    highlight({ color: c });
                  }}
                >
                  <span class="hl-dot" aria-hidden="true" />
                </button>
              )}
            </For>
            <button
              type="button"
              class="cell"
              aria-label={t("action.back")}
              title={t("action.back")}
              onPointerDown={keep}
              onClick={() => setColors(false)}
            >
              <Icon name="x" size={16} />
            </button>
          </Show>
          <Show when={props.onHighlight && !colors()}>
            <button type="button" class="cell" onPointerDown={keep} onClick={() => highlight({})}>
              <span class="hl-dot" data-color={highlightColor()} aria-hidden="true" />
              {t("highlights.highlight")}
            </button>
            <button
              type="button"
              class="cell"
              aria-label={t("highlights.choose_color")}
              title={t("highlights.choose_color")}
              onPointerDown={keep}
              onClick={() => setColors(true)}
            >
              <Icon name="chevron-down" size={16} />
            </button>
            <button type="button" class="cell" onPointerDown={keep} onClick={() => highlight({ note: true })}>
              <Icon name="edit" size={16} />
              {t("highlights.add_note")}
            </button>
          </Show>
          <Show when={!colors()}>
            <button
              type="button"
              class="cell"
              onPointerDown={keep}
              onClick={() => run(() => copyLink(text(), t("reader.copied")))}
            >
              <Icon name="copy" size={16} />
              {t("reader.copy_text")}
            </button>
            <Show when={url()}>
              {(u) => (
                <button
                  type="button"
                  class="cell"
                  onPointerDown={keep}
                  onClick={() => run(() => copyLink(passageLink(u(), text()), t("reader.passage_copied")))}
                >
                  <Icon name="link" size={16} />
                  {t("reader.passage_link")}
                </button>
              )}
            </Show>
            <button
              type="button"
              class="cell"
              onPointerDown={keep}
              onClick={() =>
                run(() => copyLink(quoteMarkdown(text(), title(), url()), t("reader.quote_copied")))
              }
            >
              <Icon name="quote" size={16} />
              {t("reader.quote")}
            </button>
            <button
              type="button"
              class="cell"
              onPointerDown={keep}
              aria-label={t("reader.quote_card")}
              title={t("reader.quote_card")}
              onClick={() => {
                const quote = text();
                run(() => import("./quoteCard").then((m) => m.saveQuoteCard(quote, title())));
              }}
            >
              <Icon name="image" size={16} />
            </button>
          </Show>
        </div>
      )}
    </Show>
  );
}
