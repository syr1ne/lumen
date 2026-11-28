// The Highlights view (sidebar › Highlights, `g n`): every passage you
// highlighted, newest first, with its note and entry; on a category tab only
// that category's (ADR 0021); search, a feed filter and a Markdown export. Opening one shows its entry in the reader, scrolled
// to the passage. Loaded on first visit; it takes the timeline's place.

import { createInfiniteQuery } from "@tanstack/solid-query";
import { createEffect, createMemo, createSignal, createUniqueId, For, on, onCleanup, Show } from "solid-js";
import { useFullLibrary, useLibrary } from "../../api/queries";
import { Icon } from "../../components/Icon";
import { Spinner } from "../../components/Spinner";
import { toastError } from "../../components/Toasts";
import { dateTime, t } from "../../i18n";
import { errorText } from "../../lib/errors";
import { isHiddenScope, type ReaderState, scopeTitle } from "../layout/state";
import { searchOpen, setPane, setSearchOpen } from "../layout/ui";
import { hiddenLibrary } from "../library/tree";
import {
  fetchHighlightPage,
  type HighlightFilter,
  highlightKeys,
  type ListedHighlight,
  setJumpTo,
} from "./data";
import { exportAll } from "./markdown";

export default function HighlightsPane(props: { state: ReaderState }) {
  const library = useLibrary();
  const full = useFullLibrary();
  /** Hidden › Highlights: the hidden feeds' only (ADR 0021). */
  const hidden = () => isHiddenScope(props.state.scope());
  const [q, setQ] = createSignal("");
  const [feedId, setFeedId] = createSignal<number>();
  /** The tab's category (`/view/0/highlights`); none on Everything. */
  const view = () => {
    const s = props.state.scope();
    return s.kind === "highlights" ? s.view : undefined;
  };
  // Another tab: its feeds, so a feed chosen on the last one no longer applies.
  createEffect(on([view, hidden], () => setFeedId(undefined), { defer: true }));
  const filter = createMemo<HighlightFilter>(() => {
    const f: HighlightFilter = {};
    const words = q();
    const feed = feedId();
    const category = view();
    if (words) f.q = words;
    if (feed !== undefined) f.feedId = feed;
    if (category !== undefined) f.view = category;
    if (hidden()) f.hidden = true;
    return f;
  });
  const query = createInfiniteQuery(() => ({
    queryKey: highlightKeys.list(filter()),
    queryFn: ({ pageParam }) => fetchHighlightPage(filter(), pageParam),
    initialPageParam: undefined as string | undefined,
    getNextPageParam: (last) => last.next_cursor ?? undefined,
  }));
  const items = createMemo(() => query.data?.pages.flatMap((p) => p.items) ?? []);
  const feeds = createMemo(() =>
    (hidden()
      ? full.data
        ? hiddenLibrary(full.data).subscriptions
        : []
      : (library.data?.subscriptions ?? [])
    )
      .filter((s) => view() === undefined || s.view_type === view())
      .sort((a, b) => a.title.localeCompare(b.title)),
  );
  const [exporting, setExporting] = createSignal(false);

  let timer: ReturnType<typeof setTimeout> | undefined;
  onCleanup(() => clearTimeout(timer));

  const open = (h: ListedHighlight) => {
    setJumpTo({ entryId: h.entry_id, id: h.id });
    props.state.open(h.entry_id);
    setPane("reader");
  };
  const searchId = createUniqueId();
  let input: HTMLInputElement | undefined;
  // `/` and the phone's Search cell search here.
  createEffect(() => {
    if (!searchOpen()) return;
    setSearchOpen(false);
    input?.focus();
  });

  return (
    <section class="timeline highlights-pane" aria-label={t("highlights.title")}>
      <header class="pane-head">
        <h1 class="pane-title">
          {view() === undefined && !hidden()
            ? t("highlights.title")
            : scopeTitle(props.state.scope(), library.data)}
        </h1>
        <button
          type="button"
          class="icon-button"
          aria-label={t("highlights.export_all")}
          title={t("highlights.export_all")}
          aria-busy={exporting()}
          disabled={exporting()}
          onClick={() => {
            setExporting(true);
            void exportAll(filter())
              .catch(toastError)
              .finally(() => setExporting(false));
          }}
        >
          <Icon name="download" />
        </button>
      </header>
      <form class="hl-filters cells" onSubmit={(e) => e.preventDefault()}>
        <label class="search-box" for={searchId}>
          <Icon name="search" size={16} />
          <input
            ref={input}
            id={searchId}
            type="search"
            aria-label={t("highlights.search")}
            placeholder={t("highlights.search")}
            maxLength={200}
            onInput={(e) => {
              const value = e.currentTarget.value.trim();
              clearTimeout(timer);
              timer = setTimeout(() => setQ(value), 250);
            }}
          />
        </label>
        <select
          class="hl-feed"
          aria-label={t("highlights.feed_filter")}
          value={feedId() ?? ""}
          onChange={(e) => {
            const v = e.currentTarget.value;
            setFeedId(v ? Number(v) : undefined);
          }}
        >
          <option value="">{t("highlights.all_feeds")}</option>
          <For each={feeds()}>{(s) => <option value={s.feed_id}>{s.title}</option>}</For>
        </select>
      </form>
      <div class="timeline-scroll">
        <Show when={query.isPending}>
          <div class="pane-center">
            <Spinner label={t("status.loading")} />
          </div>
        </Show>
        <Show when={query.isError}>
          <div class="pane-center">
            <p role="alert">{errorText(query.error)}</p>
            <button type="button" class="button" onClick={() => void query.refetch()}>
              {t("action.retry")}
            </button>
          </div>
        </Show>
        <Show when={query.isSuccess && items().length === 0}>
          <div class="pane-center muted">
            <p>{q() || feedId() !== undefined ? t("highlights.no_results") : t("highlights.empty")}</p>
          </div>
        </Show>
        <ul class="hl-list">
          <For each={items()}>
            {(h) => (
              <li data-color={h.color}>
                <button
                  type="button"
                  class="hl-row"
                  aria-current={props.state.selectedId() === h.entry_id ? "true" : undefined}
                  onClick={() => open(h)}
                >
                  <span class="hl-row-source label">
                    <span>{h.feed_title}</span>
                    <time dateTime={h.created_at}>{dateTime(h.created_at)}</time>
                  </span>
                  <span class="hl-row-title">{h.entry_title || t("entry.untitled")}</span>
                  <span class="hl-row-quote">{h.quote}</span>
                  <Show when={h.note}>
                    <span class="hl-row-note">{h.note}</span>
                  </Show>
                </button>
              </li>
            )}
          </For>
        </ul>
        <Show when={query.hasNextPage}>
          <div class="hl-more">
            <button
              type="button"
              class="button"
              disabled={query.isFetchingNextPage}
              onClick={() => void query.fetchNextPage()}
            >
              {query.isFetchingNextPage ? t("status.loading") : t("highlights.load_more")}
            </button>
          </div>
        </Show>
      </div>
    </section>
  );
}
