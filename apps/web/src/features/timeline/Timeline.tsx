import { createInfiniteQuery, useQueryClient } from "@tanstack/solid-query";
import { createVirtualizer } from "@tanstack/solid-virtual";
import { createEffect, createMemo, For, on, Show } from "solid-js";
import type { EntrySummary } from "../../api/client";
import { fetchEntries, keys, markRead } from "../../api/queries";
import { Icon } from "../../components/Icon";
import { Spinner } from "../../components/Spinner";
import { relativeTime, t } from "../../i18n";
import { errorText } from "../../lib/errors";
import { setUnreadOnly, unreadOnly } from "../../lib/prefs";
import { type ReaderState, scopeMarkRead, scopeTitle, useLibrary } from "../layout/state";
import { newEntries, setDrawerOpen, setNewEntries } from "../layout/ui";

/** The loaded entries of the current timeline query, for keyboard navigation. */
export type LoadedEntries = () => EntrySummary[];

function thumbnail(e: EntrySummary): string | undefined {
  const media = e.media as unknown as { kind?: string; url?: string; preview_url?: string | null }[];
  const first = media.find((m) => m.kind === "image" || m.preview_url);
  return first?.preview_url ?? first?.url;
}

function Row(props: { entry: EntrySummary; selected: boolean; onOpen: () => void }) {
  const thumb = () => thumbnail(props.entry);
  return (
    <button
      type="button"
      class="entry-row"
      classList={{ unread: !props.entry.read_at, selected: props.selected }}
      aria-current={props.selected ? "true" : undefined}
      onClick={() => props.onOpen()}
    >
      <span class="entry-dot" aria-hidden="true" />
      <span class="entry-text">
        <span class="entry-meta">
          <span class="entry-feed">{props.entry.feed_title}</span>
          <time dateTime={props.entry.sort_at}>{relativeTime(props.entry.sort_at)}</time>
          <Show when={props.entry.starred_at}>
            <span class="entry-flag">
              <Icon name="star" size={12} filled />
              <span class="visually-hidden">{t("entry.starred")}</span>
            </span>
          </Show>
        </span>
        <span class="entry-title">{props.entry.title || t("entry.untitled")}</span>
        <Show when={props.entry.summary}>
          <span class="entry-summary">{props.entry.summary}</span>
        </Show>
      </span>
      <Show when={thumb()}>
        <img class="entry-thumb" src={thumb()} alt="" loading="lazy" referrerpolicy="no-referrer" />
      </Show>
    </button>
  );
}

export function Timeline(props: { state: ReaderState; onLoaded: (get: LoadedEntries) => void }) {
  const qc = useQueryClient();
  const library = useLibrary();
  const query = createInfiniteQuery(() => ({
    queryKey: keys.entries(props.state.filter()),
    queryFn: ({ pageParam }) => fetchEntries(props.state.filter(), pageParam),
    initialPageParam: undefined as string | undefined,
    getNextPageParam: (last) => last.next_cursor ?? undefined,
  }));
  const entries = createMemo(() => query.data?.pages.flatMap((p) => p.entries) ?? []);
  props.onLoaded(entries);

  let scroller: HTMLDivElement | undefined;
  const virtual = createVirtualizer({
    get count() {
      return entries().length;
    },
    getScrollElement: () => scroller ?? null,
    estimateSize: () => 88,
    overscan: 10,
  });

  // Load the next page when the last rows come into view.
  createEffect(() => {
    const items = virtual.getVirtualItems();
    const last = items[items.length - 1];
    if (last && last.index >= entries().length - 5 && query.hasNextPage && !query.isFetchingNextPage) {
      void query.fetchNextPage();
    }
  });
  // Back to the top when the scope changes.
  createEffect(
    on(
      () => JSON.stringify(props.state.filter()),
      () => scroller?.scrollTo({ top: 0 }),
      { defer: true },
    ),
  );
  // Keep the keyboard selection in view.
  createEffect(() => {
    const id = props.state.selectedId();
    const index = entries().findIndex((e) => e.id === id);
    if (index >= 0) virtual.scrollToIndex(index, { align: "auto" });
  });

  const markAllRead = async () => {
    const target = scopeMarkRead(props.state.scope());
    if (!target) return;
    // Only what was loaded: entries that arrived since stay unread.
    const until = new Date(query.dataUpdatedAt || Date.now()).toISOString();
    try {
      await markRead(qc, target, until);
    } catch (err) {
      alert(errorText(err));
    }
  };
  const showNew = () => {
    setNewEntries(false);
    scroller?.scrollTo({ top: 0 });
    void query.refetch();
  };

  return (
    <section class="timeline" aria-label={t("timeline.label")}>
      <header class="pane-head">
        <button
          type="button"
          class="icon-button only-narrow"
          aria-label={t("nav.open_menu")}
          onClick={() => setDrawerOpen(true)}
        >
          <Icon name="menu" />
        </button>
        <h1 class="pane-title">{scopeTitle(props.state.scope(), library.data)}</h1>
        <Show when={props.state.scope().kind !== "starred" && props.state.scope().kind !== "later"}>
          <button
            type="button"
            class="toggle"
            aria-pressed={unreadOnly()}
            onClick={() => setUnreadOnly(!unreadOnly())}
            title={t("timeline.unread_only")}
          >
            {unreadOnly() ? t("timeline.unread") : t("timeline.all")}
          </button>
          <button
            type="button"
            class="icon-button"
            aria-label={t("action.mark_all_read")}
            onClick={() => void markAllRead()}
          >
            <Icon name="checks" />
          </button>
        </Show>
      </header>
      <Show when={newEntries()}>
        <button type="button" class="new-entries" onClick={showNew}>
          {t("timeline.new_entries")}
        </button>
      </Show>
      <div class="timeline-scroll" ref={scroller}>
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
        <Show when={query.isSuccess && entries().length === 0}>
          <div class="pane-center muted">
            <p>{unreadOnly() ? t("timeline.empty_unread") : t("timeline.empty")}</p>
          </div>
        </Show>
        <div class="virtual-space" style={{ height: `${virtual.getTotalSize()}px` }}>
          <For each={virtual.getVirtualItems()}>
            {(item) => {
              const entry = () => entries()[item.index];
              return (
                <Show when={entry()}>
                  {(e) => (
                    <div
                      class="virtual-row"
                      data-index={item.index}
                      ref={(el) => queueMicrotask(() => virtual.measureElement(el))}
                      style={{ transform: `translateY(${item.start}px)` }}
                    >
                      <Row
                        entry={e()}
                        selected={props.state.selectedId() === e().id}
                        onOpen={() => props.state.open(e().id)}
                      />
                    </div>
                  )}
                </Show>
              );
            }}
          </For>
        </div>
        <Show when={query.isFetchingNextPage}>
          <div class="pane-center small">
            <Spinner label={t("status.loading")} />
          </div>
        </Show>
      </div>
    </section>
  );
}
