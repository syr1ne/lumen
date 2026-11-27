import { createInfiniteQuery, useQueryClient } from "@tanstack/solid-query";
import { createVirtualizer } from "@tanstack/solid-virtual";
import {
  createEffect,
  createMemo,
  createSignal,
  For,
  type JSX,
  Match,
  on,
  onCleanup,
  onMount,
  Show,
  Switch,
  untrack,
} from "solid-js";
import type { EntrySummary } from "../../api/client";
import { fetchEntries, keys, markRead, setEntryState, useLibrary, useSmartFolders } from "../../api/queries";
import { Icon } from "../../components/Icon";
import { Spinner } from "../../components/Spinner";
import { toastError } from "../../components/Toasts";
import { t } from "../../i18n";
import { errorText } from "../../lib/errors";
import { setShowShorts, setUnreadOnly, showShorts, unreadOnly } from "../../lib/prefs";
import { type ReaderState, scopeMarkRead, scopeTitle, scopeView, VIEW } from "../layout/state";
import { newEntries, searchOpen, setDrawerOpen, setNewEntries, setSearchOpen } from "../layout/ui";
import { isShort } from "../media/media";
import { PictureTile, Row, SocialCard, VideoTile } from "./Cards";

/** The loaded entries of the current timeline query, for keyboard navigation. */
export type LoadedEntries = () => EntrySummary[];

type Layout = "list" | "audio" | "social" | "pictures" | "videos";

function layoutFor(view: number): Layout {
  switch (view) {
    case VIEW.social:
      return "social";
    case VIEW.pictures:
      return "pictures";
    case VIEW.videos:
      return "videos";
    case VIEW.audio:
      return "audio";
    default:
      return "list";
  }
}

/** Grid columns for a pane width. */
function columnsFor(layout: Layout, width: number): number {
  if (layout === "pictures") return Math.max(2, Math.floor(width / 170));
  if (layout === "videos") return Math.max(1, Math.floor(width / 260));
  return 1;
}

export function Timeline(props: { state: ReaderState; onLoaded: (get: LoadedEntries) => void }) {
  const qc = useQueryClient();
  const library = useLibrary();
  const smartFolders = useSmartFolders();
  const query = createInfiniteQuery(() => ({
    queryKey: keys.entries(props.state.filter()),
    queryFn: ({ pageParam }) => fetchEntries(props.state.filter(), pageParam),
    initialPageParam: undefined as string | undefined,
    getNextPageParam: (last) => last.next_cursor ?? undefined,
  }));
  const layout = createMemo(() => layoutFor(scopeView(props.state.scope(), library.data)));
  const all = createMemo(() => query.data?.pages.flatMap((p) => p.entries) ?? []);
  // Shorts stay out of the Videos view unless asked for.
  const entries = createMemo(() =>
    layout() === "videos" && !showShorts() ? all().filter((e) => !isShort(e)) : all(),
  );
  props.onLoaded(entries);

  let scroller: HTMLDivElement | undefined;
  const [width, setWidth] = createSignal(380);
  onMount(() => {
    if (!scroller || typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(([e]) => setWidth(e?.contentRect.width ?? 380));
    observer.observe(scroller);
    onCleanup(() => observer.disconnect());
  });
  const lanes = createMemo(() => columnsFor(layout(), width()));
  const rowHeight = () => {
    switch (layout()) {
      case "pictures":
        return width() / lanes();
      case "videos":
        return ((width() / lanes()) * 9) / 16 + 64;
      case "social":
        return 160;
      default:
        return 88;
    }
  };
  const grid = () => layout() === "pictures" || layout() === "videos";
  const virtual = createVirtualizer({
    get count() {
      return entries().length;
    },
    get lanes() {
      return lanes();
    },
    getScrollElement: () => scroller ?? null,
    estimateSize: () => rowHeight(),
    overscan: 10,
  });
  // Grid tiles are sized from the pane: re-measure when it changes (the
  // virtualizer caches sizes per count and lanes, not per estimate).
  createEffect(on([lanes, layout, width], () => virtual.measure(), { defer: true }));

  // Load the next page when the last rows come into view, or when filtering
  // (hidden Shorts) left nothing to scroll.
  createEffect(() => {
    const items = virtual.getVirtualItems();
    const last = items[items.length - 1];
    const nearEnd = last ? last.index >= entries().length - 5 : entries().length === 0 && all().length > 0;
    if (nearEnd && query.hasNextPage && !query.isFetchingNextPage) {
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
  // Keep the keyboard selection in view; only when it changes, so loading
  // more entries doesn't pull the list back to it.
  createEffect(
    on(
      () => props.state.selectedId(),
      (id) => {
        const index = untrack(entries).findIndex((e) => e.id === id);
        if (index >= 0) virtual.scrollToIndex(index, { align: "auto" });
      },
    ),
  );

  const markAllRead = async () => {
    const target = scopeMarkRead(props.state.scope());
    if (!target) {
      // Smart folders and lists: mark what this list has loaded (1000 at a time).
      const ids = entries()
        .filter((e) => !e.read_at)
        .map((e) => e.id);
      try {
        for (let i = 0; i < ids.length; i += 1000) {
          await setEntryState(qc, ids.slice(i, i + 1000), { read: true });
        }
      } catch (err) {
        toastError(err);
      }
      return;
    }
    // Only what was loaded: entries that arrived since stay unread.
    const until = new Date(query.dataUpdatedAt || Date.now()).toISOString();
    try {
      await markRead(qc, target, until);
    } catch (err) {
      toastError(err);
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
        <h1 class="pane-title">
          {props.state.query()
            ? t("timeline.search_results", { q: props.state.query() })
            : scopeTitle(props.state.scope(), library.data, smartFolders.data)}
        </h1>
        <button
          type="button"
          class="icon-button"
          aria-label={t("timeline.search")}
          aria-pressed={searchOpen() || !!props.state.query()}
          onClick={() => setSearchOpen(!searchOpen())}
        >
          <Icon name="search" />
        </button>
        <Show when={layout() === "videos"}>
          <button
            type="button"
            class="toggle"
            aria-pressed={showShorts()}
            title={t("timeline.show_shorts_title")}
            onClick={() => setShowShorts(!showShorts())}
          >
            {t("timeline.show_shorts")}
          </button>
        </Show>
        <Show
          when={
            !props.state.query() &&
            props.state.scope().kind !== "starred" &&
            props.state.scope().kind !== "later"
          }
        >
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
      <Show when={searchOpen() || props.state.query()}>
        <SearchBox state={props.state} />
      </Show>
      <Show when={newEntries() && !props.state.query()}>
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
            <p>
              {props.state.query()
                ? t("timeline.no_results", { q: props.state.query() })
                : unreadOnly()
                  ? t("timeline.empty_unread")
                  : t("timeline.empty")}
            </p>
          </div>
        </Show>
        <div class="virtual-space" data-layout={layout()} style={{ height: `${virtual.getTotalSize()}px` }}>
          <For each={virtual.getVirtualItems()}>
            {(item) => {
              const entry = () => entries()[item.index];
              return (
                <Show when={entry()}>
                  {(e) => (
                    <div
                      class="virtual-row"
                      data-index={item.index}
                      ref={(el) => {
                        if (!grid()) queueMicrotask(() => virtual.measureElement(el));
                      }}
                      style={
                        grid()
                          ? {
                              transform: `translate(${(item.lane * 100).toString()}%, ${item.start}px)`,
                              width: `${100 / lanes()}%`,
                              height: `${item.size}px`,
                            }
                          : { transform: `translateY(${item.start}px)` }
                      }
                    >
                      <Card
                        layout={layout()}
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

function Card(props: { layout: Layout } & Parameters<typeof Row>[0]): JSX.Element {
  return (
    <Switch fallback={<Row {...props} />}>
      <Match when={props.layout === "audio"}>
        <Row {...props} audio />
      </Match>
      <Match when={props.layout === "social"}>
        <SocialCard {...props} />
      </Match>
      <Match when={props.layout === "pictures"}>
        <PictureTile {...props} />
      </Match>
      <Match when={props.layout === "videos"}>
        <VideoTile {...props} />
      </Match>
    </Switch>
  );
}

/** Searches the list on screen; Escape or an empty box returns to the list. */
function SearchBox(props: { state: ReaderState }) {
  let input: HTMLInputElement | undefined;
  let timer: ReturnType<typeof setTimeout> | undefined;
  onMount(() => {
    if (input) input.value = props.state.query();
    input?.focus();
  });
  onCleanup(() => clearTimeout(timer));
  // Follow the URL (back/forward), but leave what's being typed alone: the
  // stored query is trimmed, the input keeps its trailing space.
  createEffect(
    on(
      () => props.state.query(),
      (q) => {
        if (input && input.value.trim() !== q) input.value = q;
      },
      { defer: true },
    ),
  );
  const close = () => {
    props.state.setQuery("");
    setSearchOpen(false);
  };
  return (
    <form class="search-box" onSubmit={(e) => e.preventDefault()}>
      <Icon name="search" size={16} />
      <input
        ref={input}
        type="search"
        aria-label={t("timeline.search")}
        placeholder={t("timeline.search")}
        maxLength={200}
        onInput={(e) => {
          const value = e.currentTarget.value;
          clearTimeout(timer);
          timer = setTimeout(() => props.state.setQuery(value), 250);
        }}
        onKeyDown={(e) => {
          if (e.key === "Escape") {
            e.preventDefault();
            e.stopPropagation();
            close();
          }
        }}
      />
      <button type="button" class="icon-button small" aria-label={t("timeline.clear_search")} onClick={close}>
        <Icon name="x" size={14} />
      </button>
    </form>
  );
}
