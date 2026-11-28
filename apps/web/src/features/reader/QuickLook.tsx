// Quick look: an entry in a window over the list, without opening it in the
// reader (`p` toggles it; ← / → or j / k step through the list; Space scrolls).
// In Social, Pictures and Videos, which have no reader column, it is how an
// entry opens: the list stays where it was underneath. Loaded the first time
// it opens.

import { createQuery, useQueryClient } from "@tanstack/solid-query";
import { createEffect, createMemo, createSignal, on, Show } from "solid-js";
import type { EntrySummary } from "../../api/client";
import { fetchEntry, keys, setEntryState, toggleEntryFlag } from "../../api/queries";
import { Dialog } from "../../components/Dialog";
import { Icon } from "../../components/Icon";
import { Spinner } from "../../components/Spinner";
import { toastError } from "../../components/Toasts";
import { t } from "../../i18n";
import { errorText } from "../../lib/errors";
import { safeUrl, textParagraph } from "../../lib/html";
import { inlineStyles, markReadOnOpen } from "../../lib/prefs";
import { prepareHtml } from "../media/article";
import { Article } from "./Article";
import { focusOwnsKey } from "./extras";
import { openExternal } from "./links";
import { quickLook, setQuickLook } from "./peek";

export default function QuickLook(props: {
  /** The list on screen, for ← / →. */
  entries: () => readonly EntrySummary[];
  /** Opens the entry in the reader. */
  onOpen: (id: number) => void;
  /** Social, Pictures and Videos: no reader to open it in. */
  media: boolean;
}) {
  const qc = useQueryClient();
  const id = () => quickLook();
  const query = createQuery(() => ({
    queryKey: keys.entry(id() ?? 0),
    queryFn: () => fetchEntry(id() ?? 0),
    enabled: id() !== undefined,
  }));
  const [scroller, setScroller] = createSignal<HTMLDivElement>();
  const [tocOpen, setTocOpen] = createSignal(false);
  const html = createMemo(() => {
    const e = query.data;
    if (!e) return "";
    return prepareHtml(e.content_html ?? (e.summary ? textParagraph(e.summary) : ""), {
      inlineStyles: inlineStyles(),
    });
  });
  const close = () => setQuickLook(undefined);
  const index = () => props.entries().findIndex((e) => e.id === id());
  const step = (delta: number) => {
    const next = props.entries()[index() + delta];
    if (next) setQuickLook(next.id);
  };

  // Reading it in quick look counts as reading (the "mark read on open" setting).
  // The open entry's id: effects keyed on it run once per opening, not on
  // every refetch of the entry (which made a scrolled article jump to the top
  // and undid "mark as unread").
  const openId = createMemo(() => query.data?.id);
  createEffect(
    on(openId, (entryId) => {
      setTocOpen(false);
      const el = scroller();
      el?.scrollTo({ top: 0 });
      el?.focus({ preventScroll: true });
      const e = query.data;
      if (entryId !== undefined && e && !e.read_at && markReadOnOpen())
        void setEntryState(qc, [entryId], { read: true }).catch(() => {});
    }),
  );

  const onKeyDown = (e: KeyboardEvent) => {
    if (e.metaKey || e.ctrlKey || e.altKey) return;
    // Text fields and a video's or audio's own controls keep their keys.
    if (focusOwnsKey(e.target, e.key)) return;
    // j / k keep stepping through the list, as they do outside (legacy keys.rs:19-21).
    if (e.key === "ArrowRight" || e.key === "j") step(1);
    else if (e.key === "ArrowLeft" || e.key === "k") step(-1);
    else return;
    e.preventDefault();
  };

  return (
    <Dialog open={id() !== undefined} onClose={close} title={t("reader.quick_look")} class="quick-look">
      {/* biome-ignore lint/a11y/noStaticElementInteractions: ← / → step through the list anywhere in the window. */}
      <div class="quick-look-frame" onKeyDown={onKeyDown}>
        <div class="quick-look-tools cells">
          <button
            type="button"
            class="icon-button"
            disabled={index() <= 0}
            aria-label={t("lightbox.previous")}
            title={t("lightbox.previous")}
            onClick={() => step(-1)}
          >
            <Icon name="back" />
          </button>
          <button
            type="button"
            class="icon-button"
            disabled={index() < 0 || index() >= props.entries().length - 1}
            aria-label={t("lightbox.next")}
            title={t("lightbox.next")}
            onClick={() => step(1)}
          >
            <Icon name="chevron" />
          </button>
          <Show when={query.data}>
            {(e) => (
              <>
                <button
                  type="button"
                  class="icon-button"
                  aria-pressed={!!e().starred_at}
                  aria-label={e().starred_at ? t("entry.unstar") : t("entry.star")}
                  title={e().starred_at ? t("entry.unstar") : t("entry.star")}
                  onClick={() => void toggleEntryFlag(qc, e(), "starred").catch(toastError)}
                >
                  <Icon name="star" filled={!!e().starred_at} />
                </button>
                <button
                  type="button"
                  class="icon-button"
                  aria-pressed={!!e().read_later_at}
                  aria-label={e().read_later_at ? t("entry.remove_later") : t("entry.read_later")}
                  title={e().read_later_at ? t("entry.remove_later") : t("entry.read_later")}
                  onClick={() => void toggleEntryFlag(qc, e(), "read_later").catch(toastError)}
                >
                  <Icon name="bookmark" filled={!!e().read_later_at} />
                </button>
                <Show when={safeUrl(e().url)}>
                  {(url) => (
                    <button
                      type="button"
                      class="icon-button"
                      aria-label={t("entry.open_original")}
                      title={t("entry.open_original")}
                      onClick={() => openExternal(url())}
                    >
                      <Icon name="external" />
                    </button>
                  )}
                </Show>
                <Show when={!props.media}>
                  <button
                    type="button"
                    class="cell quick-look-open"
                    onClick={() => {
                      close();
                      props.onOpen(e().id);
                    }}
                  >
                    {t("reader.open_in_reader")}
                  </button>
                </Show>
              </>
            )}
          </Show>
        </div>
        <div class="quick-look-scroll" ref={setScroller} tabIndex={-1}>
          <Show when={query.isPending}>
            <div class="pane-center">
              <Spinner label={t("status.loading")} />
            </div>
          </Show>
          <Show when={query.isError}>
            <div class="pane-center">
              <p role="alert">{errorText(query.error)}</p>
            </div>
          </Show>
          <Show when={query.data}>
            {(e) => (
              <Article
                entry={e()}
                html={html()}
                scroller={scroller}
                tocOpen={tocOpen}
                setTocOpen={setTocOpen}
                onNavigate={close}
              />
            )}
          </Show>
        </div>
      </div>
    </Dialog>
  );
}
