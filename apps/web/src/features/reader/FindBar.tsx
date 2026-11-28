// Find in the article (⌘F while the reader has the keyboard): matches are
// painted with the CSS Custom Highlight API, so the article's DOM is never
// changed; the current one is scrolled into view. Enter / Shift+Enter step.
// Browsers without the API still count and scroll to each match.

import { createEffect, createSignal, on, onCleanup, onMount } from "solid-js";
import { Icon } from "../../components/Icon";
import { t } from "../../i18n";
import { uiZoom } from "../../lib/uiZoom";
import { findRanges, stepMatch } from "./extras";

const ALL = "lumen-find";
const CURRENT = "lumen-find-current";

interface HighlightApi {
  set(name: string, value: unknown): void;
  delete(name: string): void;
}
const registry = (): HighlightApi | undefined =>
  typeof CSS !== "undefined" ? (CSS as unknown as { highlights?: HighlightApi }).highlights : undefined;
const HighlightCtor = (): (new (...r: Range[]) => unknown) | undefined =>
  (globalThis as { Highlight?: new (...r: Range[]) => unknown }).Highlight;

function paint(ranges: Range[], current: number) {
  const reg = registry();
  const Ctor = HighlightCtor();
  if (!reg || !Ctor) return;
  reg.set(ALL, new Ctor(...ranges));
  const cur = ranges[current];
  if (cur) reg.set(CURRENT, new Ctor(cur));
  else reg.delete(CURRENT);
}

function clearPaint() {
  registry()?.delete(ALL);
  registry()?.delete(CURRENT);
}

export default function FindBar(props: {
  root: () => HTMLElement | undefined;
  scroller: () => HTMLElement | undefined;
  /** Changes when the article's text does (matches are found again). */
  version: () => unknown;
  /** Asks for the input to take focus again (⌘F while open). */
  focusSignal: () => number;
  onClose: () => void;
  /** The bar's element (for its dissolve). */
  ref?: (el: HTMLElement) => void;
}) {
  const [query, setQuery] = createSignal("");
  const [ranges, setRanges] = createSignal<Range[]>([]);
  const [index, setIndex] = createSignal(-1);
  let input: HTMLInputElement | undefined;

  const reveal = (i: number) => {
    const r = ranges()[i];
    const scroller = props.scroller();
    if (!r || !scroller) return;
    const box = r.getBoundingClientRect();
    const view = scroller.getBoundingClientRect();
    // Window pixels; the scroll position is in the zoomed app's.
    if (box.top < view.top + 64 || box.bottom > view.bottom - 24)
      scroller.scrollBy({ top: (box.top - view.top - view.height / 3) / uiZoom(scroller) });
  };
  const go = (delta: number) => {
    const next = stepMatch(index(), ranges().length, delta);
    setIndex(next);
    reveal(next);
  };

  // Search again when the words or the article change.
  createEffect(
    on([query, props.root, props.version], ([q, root]) => {
      const found = root && q.trim() ? findRanges(root, q) : [];
      setRanges(found);
      setIndex(found.length > 0 ? 0 : -1);
      if (found.length > 0) queueMicrotask(() => reveal(0));
    }),
  );
  createEffect(() => paint(ranges(), index()));
  onCleanup(clearPaint);

  const focus = () => {
    input?.focus();
    input?.select();
  };
  onMount(focus);
  createEffect(on(props.focusSignal, focus, { defer: true }));

  const count = () => {
    const n = ranges().length;
    if (!query().trim()) return "";
    return n === 0 ? t("reader.find_none") : t("reader.find_count", { n: index() + 1, total: n });
  };

  return (
    <search ref={(el) => props.ref?.(el)} class="find-bar cells" aria-label={t("reader.find")}>
      <input
        ref={input}
        type="search"
        class="find-input"
        placeholder={t("reader.find_placeholder")}
        aria-label={t("reader.find")}
        aria-invalid={query().trim() !== "" && ranges().length === 0}
        value={query()}
        onInput={(e) => setQuery(e.currentTarget.value)}
        onKeyDown={(e) => {
          const mod = e.metaKey || e.ctrlKey;
          if (e.key === "Enter" || (mod && e.key.toLowerCase() === "g")) {
            e.preventDefault();
            go(e.shiftKey ? -1 : 1);
          } else if (e.key === "Escape") {
            e.preventDefault();
            e.stopPropagation();
            props.onClose();
          } else if (mod && e.key.toLowerCase() === "f") {
            e.preventDefault();
            focus();
          }
        }}
      />
      <span class="find-count label" aria-live="polite">
        {count()}
      </span>
      <button
        type="button"
        class="icon-button"
        disabled={ranges().length === 0}
        aria-label={t("reader.find_prev")}
        title={t("reader.find_prev")}
        onClick={() => go(-1)}
      >
        <Icon name="chevron-up" />
      </button>
      <button
        type="button"
        class="icon-button"
        disabled={ranges().length === 0}
        aria-label={t("reader.find_next")}
        title={t("reader.find_next")}
        onClick={() => go(1)}
      >
        <Icon name="chevron-down" />
      </button>
      <button
        type="button"
        class="icon-button"
        aria-label={t("reader.find_close")}
        title={t("reader.find_close")}
        onClick={() => props.onClose()}
      >
        <Icon name="x" />
      </button>
    </search>
  );
}
