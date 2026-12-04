import { useNavigate } from "@solidjs/router";
import { createInfiniteQuery, focusManager, useQueryClient } from "@tanstack/solid-query";
import { createVirtualizer } from "@tanstack/solid-virtual";
import {
  batch,
  createComputed,
  createEffect,
  createMemo,
  createSignal,
  For,
  type JSX,
  on,
  onCleanup,
  onMount,
  Show,
  untrack,
} from "solid-js";
import type { EntrySummary } from "../../api/client";
import {
  entriesQuery,
  entryQuery,
  keys,
  listMark,
  refreshFromTop,
  setEntryState,
  showingList,
  useFullLibrary,
  useLibrary,
} from "../../api/queries";
import { confirmAction } from "../../components/Confirm";
import { Icon } from "../../components/Icon";
import { type MenuEntry, type MenuSpec, menuTrigger, openMenu } from "../../components/Menu";
import { Spinner } from "../../components/Spinner";
import { toastError } from "../../components/Toasts";
import { locale, t } from "../../i18n";
import { WAVES } from "../../lib/boxyWave";
import { createPresence, swapWave } from "../../lib/boxyWave/solid";
import { errorText } from "../../lib/errors";
import { lazyPart } from "../../lib/lazyPart";
import {
  groupByDate,
  hoverDelayMs,
  isPhone,
  markReadOnHover,
  markReadOnRender,
  markReadOnScroll,
  setShowShorts,
  setUnreadOnly,
  showShorts,
  unreadOnly,
  welcomeDone,
} from "../../lib/prefs";
import type { TimelineHandle } from "../commands/commands";
import { CATEGORY, hasOwnLayout, setShowsAsList, showsAsList } from "../layout/categories";
import {
  effectiveOrder,
  isCollection,
  isHiddenScope,
  isWideScope,
  type ReaderState,
  scopeTitle,
  scopeView,
} from "../layout/state";
import { arrivals, drawerOpen, searchOpen, setDrawerOpen, setSearchOpen } from "../layout/ui";
import { refreshScope } from "../library/actions";
import { hiddenLibrary } from "../library/tree";
import { hasVideoOrGif, isShort } from "../media/media";
import { setQuickLook } from "../reader/peek";
import { markAll, markRelative } from "./actions";
import { type CardLayout, EntryCard } from "./Cards";
import { setColumnWidth, toggleOrder } from "./display";
import { type EntryMenuContext, entryMenu } from "./entryMenu";
import {
  entriesToMark,
  fillGuard,
  newCount,
  type Placed,
  sameDay,
  type TimelineItem,
  timelineItems,
} from "./grouping";
import {
  AUDIO_ROW,
  fixedSizeLayout,
  HEADER_ROW,
  LIST_ROW,
  PHONE_LIST_ROW,
  rowMeasurer,
  VIDEO_LIST_ROW,
} from "./measure";

// First-run hints: only new accounts see them.
const WelcomePanel = lazyPart(() => import("../layout/Welcome").then((m) => ({ default: m.WelcomePanel })));

type Layout = CardLayout;

/**
 * How a category's list looks: its own layout (Social's posts, the Pictures,
 * Videos and Audio grids), or, when the person chose the list for it, rows
 * as in Articles (Audio's keep their play cover; ADR 0022).
 */
function layoutFor(view: number): Layout {
  if (showsAsList(view)) return view === CATEGORY.audio ? "audio" : "list";
  switch (view) {
    case CATEGORY.social:
      return "social";
    case CATEGORY.pictures:
      return "pictures";
    case CATEGORY.videos:
      return "videos";
    case CATEGORY.audio:
      return "audio-grid";
    case CATEGORY.notifications:
      return "notifications";
    default:
      return "list";
  }
}

/**
 * Grid columns for a pane width. Picture tiles are at least 200 px wide:
 * five across a typical laptop pane rather than six smaller ones.
 */
function columnsFor(layout: Layout, width: number): number {
  if (layout === "pictures") return Math.max(2, Math.floor(width / 200));
  if (layout === "videos" || layout === "audio-grid") return Math.max(1, Math.floor(width / 260));
  return 1;
}

export function Timeline(props: {
  state: ReaderState;
  /** Shares the loaded entries and the list's actions with the commands (Shift+A runs the same). */
  onLoaded: (handle: TimelineHandle) => void;
}) {
  const qc = useQueryClient();
  const navigate = useNavigate();
  const visible = useLibrary();
  const full = useFullLibrary();
  /** The feeds this list can show: the hidden ones in the Hidden tab, else the rest. */
  const library = {
    get data() {
      const hidden = isHiddenScope(props.state.scope());
      return hidden ? (full.data ? hiddenLibrary(full.data) : undefined) : visible.data;
    },
  };
  const query = createInfiniteQuery(() => ({
    ...entriesQuery(props.state.filter()),
    // A refetch keeps the first page only (entriesQuery): on focus or back
    // online it would shift the list under someone reading further down.
    // See the focus listener; back online, only when shown from the top.
    refetchOnWindowFocus: false,
    refetchOnReconnect: () => (scroller?.scrollTop ?? 0) < 1,
  }));
  const scope = () => props.state.scope();
  /** The category whose layout the list uses (a feed's or folder's own too). */
  const view = createMemo(() => scopeView(scope(), library.data));
  const layout = createMemo(() => layoutFor(view()));
  /** Social, Pictures and Videos fill the area beside the sidebar: entries open over the list. */
  const wide = createMemo(() => isWideScope(scope(), library.data));
  const openEntry = (id: number) => (wide() ? setQuickLook(id) : props.state.open(id));
  const all = createMemo(() => query.data?.pages.flatMap((p) => p.entries) ?? []);
  // The Videos grid shows only what has a video or a GIF to play (an
  // article filed under Videos stays in the list view), and Shorts only
  // when asked for.
  const entries = createMemo(() =>
    layout() === "videos" ? all().filter((e) => hasVideoOrGif(e) && (showShorts() || !isShort(e))) : all(),
  );
  /** Entries there, but none the grid shows (no video or GIF, or only Shorts). */
  const filteredAway = () => all().length > 0 && entries().length === 0;

  // Date headers in row and Social lists (not while searching); History
  // groups by when entries were read.
  // Checked every minute; the headers are rebuilt only when the day changes.
  const [now, setNow] = createSignal(new Date(), { equals: sameDay });
  const clock = setInterval(() => setNow(new Date()), 60_000);
  onCleanup(() => clearInterval(clock));
  const grouped = () =>
    groupByDate() &&
    !props.state.query() &&
    (layout() === "list" || layout() === "audio" || layout() === "social" || layout() === "notifications");
  const dateOf = (e: EntrySummary) => (scope().kind === "history" ? (e.read_at ?? e.sort_at) : e.sort_at);
  const items = createMemo<TimelineItem[]>(() =>
    timelineItems(entries(), grouped(), dateOf, now(), {
      today: t("timeline.today"),
      yesterday: t("timeline.yesterday"),
      locale: locale(),
    }),
  );

  let scroller: HTMLDivElement | undefined;
  const [width, setWidth] = createSignal(380);
  onMount(() => {
    if (!scroller || typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(([e]) => setWidth(e?.contentRect.width ?? 380));
    observer.observe(scroller);
    onCleanup(() => observer.disconnect());
  });
  const lanes = createMemo(() => columnsFor(layout(), width()));
  createEffect(() => setColumnWidth(width() / lanes()));
  // The folder's own order wins over the account's (Edit folder).
  const oldest = () => effectiveOrder(scope(), library.data) === "oldest";
  /** Pictures keep their shapes (masonry; each tile is measured). */
  const masonry = () => layout() === "pictures";
  /** Tiles all the same size (no measuring): the Videos and Audio grids. */
  const fixedGrid = () => layout() === "videos" || layout() === "audio-grid";
  /** Rows, tiles and headers all the size the layout gives them (measure.ts). */
  const fixedSize = () => fixedSizeLayout(layout());
  /** The Videos category as a list: shorter rows, titles only. */
  const shortRows = () => layout() === "list" && view() === CATEGORY.videos;
  const rowHeight = () => {
    const column = width() / lanes();
    switch (layout()) {
      case "pictures":
        return column;
      // A card (ADR 0022): its wrap's 6 px gutter on each side, a 1 px
      // border, the 16:9 picture, and a body of one-line title (and meta).
      case "videos":
      case "audio-grid":
        return ((column - 14) * 9) / 16 + 70;
      case "audio":
        return AUDIO_ROW;
      case "social":
        return 160;
      case "notifications":
        return 56;
      default:
        return shortRows() ? VIDEO_LIST_ROW : isPhone() ? PHONE_LIST_ROW : LIST_ROW;
    }
  };
  /** The layout toggle: what a click switches to. */
  const layoutLabel = () =>
    !showsAsList(view())
      ? t("timeline.show_list")
      : view() === CATEGORY.social
        ? t("timeline.show_posts")
        : t("timeline.show_grid");
  const layoutIcon = () =>
    !showsAsList(view())
      ? "list"
      : view() === CATEGORY.social
        ? "social"
        : view() === CATEGORY.pictures
          ? "masonry"
          : "grid";
  const virtual = createVirtualizer({
    get count() {
      return items().length;
    },
    get lanes() {
      return lanes();
    },
    getScrollElement: () => scroller ?? null,
    estimateSize: (i) => (items()[i]?.kind === "header" ? HEADER_ROW : rowHeight()),
    getItemKey: (i) => items()[i]?.key ?? i,
    measureElement: rowMeasurer(fixedSize),
    overscan: 10,
  });
  // Rows are measured as they render. Measured sizes are lost whenever the
  // cache is reset (`measure()`), and rows on screen get reused for other
  // entries when the list changes (a refetch after marking read, new entries
  // arriving): measure the rendered rows again in both cases, or rows keep
  // their estimated height and overlap.
  //
  // Measured together: each measurement moves the rows below it, so the
  // moves wait (`batch`) until every row is read. One at a time, each read
  // would lay the page out again (a layout per row).
  const measureRows = (rows: Iterable<HTMLElement>) =>
    batch(() => {
      for (const el of rows) if (el.isConnected) virtual.measureElement(el);
    });
  const remeasureRows = () =>
    requestAnimationFrame(() => {
      if (fixedSize() || !scroller) return;
      measureRows(scroller.querySelectorAll<HTMLElement>(".virtual-row[data-index]"));
    });
  createEffect(on(items, remeasureRows, { defer: true }));
  /** Rows rendered this tick, measured together in one microtask. */
  const newRows = new Set<HTMLElement>();
  const measureNewRow = (el: HTMLElement) => {
    if (newRows.size === 0)
      queueMicrotask(() => {
        measureRows(newRows);
        newRows.clear();
      });
    newRows.add(el);
  };
  // Grid tiles are sized from the pane: start over when a size input really
  // changes (memos, so a library refetch with the same values does nothing).
  // Rows of a list are one height whatever the width: dragging a pane edge
  // doesn't start them over on every frame.
  const sizeWidth = () => (layout() === "list" || layout() === "audio" ? 0 : width());
  const sizeInputs = createMemo(() => [lanes(), layout(), sizeWidth(), grouped(), shortRows()].join("|"));
  createEffect(
    on(
      sizeInputs,
      () => {
        virtual.measure();
        remeasureRows();
      },
      { defer: true },
    ),
  );

  // Load the next page when the last rows come into view, or when filtering
  // (the Videos grid) left nothing to scroll; but not page after page that
  // shows nothing (fillGuard): then "Load more" asks.
  const fill = fillGuard();
  const [stalled, setStalled] = createSignal(false);
  createEffect(() => {
    const shown = virtual.getVirtualItems();
    const last = shown[shown.length - 1];
    const nearEnd = last ? last.index >= items().length - 5 : entries().length === 0 && all().length > 0;
    if (nearEnd && query.hasNextPage && !query.isFetchingNextPage) {
      const allowed = fill.allow(query.data?.pages.length ?? 0, entries().length);
      setStalled(!allowed);
      if (allowed) void query.fetchNextPage();
    }
  });
  const loadMore = () => {
    fill.reset();
    setStalled(false);
    void query.fetchNextPage();
  };
  // Another list (tab, category, feed, folder): the old rows leave as ash
  // while the new ones settle in the same box. Not for searching, filters,
  // new entries or marking read: only when the list itself changes. A
  // computed, so it runs before the page shows the new list.
  createComputed(
    on(
      () => JSON.stringify(scope()),
      () =>
        swapWave(scroller, "timeline", WAVES.quick, {
          ready: () =>
            !query.isPending && (entries().length === 0 || !!scroller?.querySelector(".virtual-row")),
          endOnInput: true,
        }),
      { defer: true },
    ),
  );
  // Back to the top when the scope changes.
  createEffect(
    on(
      () => JSON.stringify(props.state.filter()),
      () => {
        scroller?.scrollTo({ top: 0 });
        marked.clear();
        fill.reset();
        setStalled(false);
      },
      { defer: true },
    ),
  );
  // Keep the keyboard selection in view; only when it changes, so loading
  // more entries doesn't pull the list back to it. Fetch the next entry
  // ahead, so `j` opens it at once.
  createEffect(
    on(
      () => props.state.selectedId(),
      (id) => {
        const index = untrack(items).findIndex((it) => it.kind === "entry" && it.entry.id === id);
        if (index >= 0) virtual.scrollToIndex(index, { align: "auto" });
        const list = untrack(entries);
        const next = list[list.findIndex((e) => e.id === id) + 1];
        if (id !== undefined && next) {
          void qc.prefetchQuery(entryQuery(next.id));
        }
      },
    ),
  );

  // Mark read as entries scroll past or (Social, Pictures) once fully shown,
  // in batches; each entry at most once per list, so marking one unread
  // again sticks.
  const marked = new Set<number>();
  const markBatch = (ids: number[]) => {
    const fresh = ids.filter((id) => !marked.has(id));
    if (fresh.length === 0) return;
    for (const id of fresh) marked.add(id);
    void setEntryState(qc, fresh, { read: true }).catch(toastError);
  };
  let sweepTimer: ReturnType<typeof setTimeout> | undefined;
  const renderMarks = () => markReadOnRender() && (layout() === "social" || layout() === "pictures");
  const sweep = () => {
    sweepTimer = undefined;
    if (!scroller) return;
    const list = items();
    const rows: Placed[] = [];
    for (const m of virtual.measurementsCache) {
      const it = list[m.index];
      if (it?.kind === "entry")
        rows.push({ id: it.entry.id, unread: !it.entry.read_at, start: m.start, end: m.end });
    }
    markBatch(
      entriesToMark(rows, scroller.scrollTop, scroller.clientHeight, {
        onScroll: markReadOnScroll(),
        onRender: renderMarks(),
      }),
    );
  };
  const scheduleSweep = () => {
    if (sweepTimer || !(markReadOnScroll() || renderMarks())) return;
    sweepTimer = setTimeout(sweep, renderMarks() ? 900 : 400);
  };
  onCleanup(() => clearTimeout(sweepTimer));
  // A list that fits on screen never scrolls: check once it renders.
  createEffect(on(items, () => untrack(scheduleSweep)));

  // Mark read on hover, after a delay (a real mouse only).
  let hoverTimer: ReturnType<typeof setTimeout> | undefined;
  const hoverStart = (e: PointerEvent, entry: EntrySummary) => {
    clearTimeout(hoverTimer);
    if (e.pointerType !== "mouse" || !markReadOnHover() || entry.read_at) return;
    hoverTimer = setTimeout(() => markBatch([entry.id]), hoverDelayMs());
  };
  const hoverEnd = () => clearTimeout(hoverTimer);
  onCleanup(hoverEnd);

  /**
   * What the list showed when its first page loaded (queries.ts listMark).
   * Not `dataUpdatedAt`: every page and every read or star patch moves that.
   */
  const mark = () => listMark(query.data, query.dataUpdatedAt || Date.now());
  const context = () => ({
    qc,
    scope: scope(),
    searching: !!props.state.query(),
    oldestFirst: props.state.filter().order === "oldest",
    loaded: entries(),
    mark: mark(),
  });
  const markAllRead = () => markAll(context()).catch(toastError);
  props.onLoaded({
    entries,
    markAllRead,
    markRelative: (id, above) => markRelative(context(), id, above).catch(toastError),
    hasMore: () => !!query.hasNextPage,
  });

  // "N new entries": what arrived for this list since it loaded, by the
  // mark "Mark all read" stops at.
  const fresh = createMemo(() =>
    props.state.query() ? 0 : newCount(scope(), library.data, arrivals(), mark()),
  );
  const showNew = () => {
    scroller?.scrollTo({ top: 0 });
    void refreshFromTop(qc, keys.entries(props.state.filter()));
  };
  // Changes made elsewhere (the sidebar's Mark as read, a rule, a feed's
  // settings) refetch this list only while it is shown from the top; further
  // down it keeps its pages and its place (queries.ts refreshLists).
  onCleanup(
    showingList({
      queryKey: () => keys.entries(props.state.filter()),
      atTop: () => (scroller?.scrollTop ?? 0) < 1,
      toTop: () => scroller?.scrollTo({ top: 0 }),
    }),
  );
  // Back to the window: a stale list refreshes from the top, if it's shown
  // from the top (refreshing under someone reading would shift the list;
  // what arrived meanwhile shows as "N new entries").
  onCleanup(
    focusManager.subscribe((focused) => {
      if (focused && query.isStale && !query.isFetching && (scroller?.scrollTop ?? 0) < 1)
        void refreshFromTop(qc, keys.entries(props.state.filter()));
    }),
  );
  const collection = () => isCollection(scope());
  // The entries' right-click menu.
  const menuContext = (): EntryMenuContext => ({
    qc,
    open: openEntry,
    goToFeed: (e) => navigate(`${isHiddenScope(scope()) ? "/hidden" : ""}/feed/${e.feed_id}?entry=${e.id}`),
    audio: layout() === "audio" || layout() === "audio-grid",
    markRelative: collection()
      ? undefined
      : (id, above) => void markRelative(context(), id, above).catch(toastError),
  });
  // A new account's empty list holds the welcome hints until they're dismissed.
  const firstRun = () =>
    !welcomeDone() && !isHiddenScope(scope()) && visible.data?.subscriptions.length === 0;
  // It fills the list: in place until its ash is gone, then the empty list's text.
  const welcome = createPresence(
    () => query.isSuccess && entries().length === 0 && firstRun(),
    "welcome",
    WAVES.large,
  );

  const title = () =>
    props.state.query()
      ? scope().kind === "all"
        ? t("timeline.search_results", { q: props.state.query() })
        : t("timeline.search_in", { q: props.state.query(), list: scopeTitle(scope(), library.data) })
      : scopeTitle(scope(), library.data);
  // Phones: the list's one bar (at the bottom, app.css): the title, Search,
  // More (what the wide head shows as cells, and Settings) and the drawer,
  // which is where categories are picked.
  const moreMenu = (): MenuSpec => {
    const plain = !props.state.query() && !collection();
    const items: MenuEntry[] = [];
    if (!collection())
      items.push({
        label: t("command.refresh"),
        icon: "refresh",
        run: () => void refreshScope(qc, scope(), library.data).catch(toastError),
      });
    if (plain) {
      items.push(
        {
          label: t("timeline.only_unread"),
          role: "checkbox",
          checked: unreadOnly(),
          run: () => setUnreadOnly(!unreadOnly()),
        },
        {
          label: t("timeline.oldest_first"),
          role: "checkbox",
          checked: oldest(),
          run: () => toggleOrder(scope(), library.data),
        },
      );
    }
    if (layout() === "videos")
      items.push({
        label: t("timeline.show_shorts"),
        role: "checkbox",
        checked: showShorts(),
        run: () => setShowShorts(!showShorts()),
      });
    if (hasOwnLayout(view()))
      items.push({
        label: layoutLabel(),
        icon: layoutIcon(),
        run: () => setShowsAsList(view(), !showsAsList(view())),
      });
    items.push({ kind: "separator" });
    // One tap from a sheet is easy to make by mistake: ask first.
    if (plain)
      items.push({
        label: t("action.mark_all_read"),
        icon: "checks",
        run: () =>
          void confirmAction(
            t("timeline.mark_all_confirm", { list: scopeTitle(scope(), library.data) }),
            t("action.mark_all_read"),
          ).then((yes) => {
            if (yes) void markAllRead();
          }),
      });
    items.push({ label: t("nav.settings"), icon: "settings", run: () => navigate("/settings") });
    return { label: t("timeline.more"), items };
  };
  const PhoneHead = (p: { title: string }) => (
    <header class="pane-head phone-head">
      <h1 class="pane-title">{p.title}</h1>
      <button
        type="button"
        class="icon-button"
        aria-label={t("timeline.search")}
        aria-pressed={searchOpen() || !!props.state.query()}
        onClick={() => setSearchOpen(!searchOpen())}
      >
        <Icon name="search" />
      </button>
      <button
        type="button"
        class="icon-button"
        aria-label={t("timeline.more")}
        aria-haspopup="menu"
        onClick={(e) => openMenu(moreMenu(), e.currentTarget.getBoundingClientRect(), e.currentTarget)}
      >
        <Icon name="more" />
      </button>
      <button
        type="button"
        class="icon-button phone-feeds"
        aria-label={t("nav.open_menu")}
        aria-expanded={drawerOpen()}
        onClick={() => setDrawerOpen(true)}
      >
        <Icon name="menu" />
      </button>
    </header>
  );

  return (
    <section class="timeline" aria-label={t("timeline.label")}>
      <Show when={!isPhone()} fallback={<PhoneHead title={title()} />}>
        <header class="pane-head">
          <h1 class="pane-title">{title()}</h1>
          <button
            type="button"
            class="icon-button"
            aria-label={t("timeline.search")}
            aria-pressed={searchOpen() || !!props.state.query()}
            onClick={() => setSearchOpen(!searchOpen())}
          >
            <Icon name="search" />
          </button>
          <Show when={!collection()}>
            <button
              type="button"
              class="icon-button"
              aria-label={t("command.refresh")}
              title={`${t("command.refresh")} (R)`}
              onClick={() => void refreshScope(qc, scope(), library.data).catch(toastError)}
            >
              <Icon name="refresh" />
            </button>
          </Show>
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
          {/* Grid or list (ADR 0022): the icon and name say what a click shows. */}
          <Show when={hasOwnLayout(view())}>
            <button
              type="button"
              class="icon-button layout-toggle"
              aria-label={layoutLabel()}
              title={layoutLabel()}
              onClick={() => setShowsAsList(view(), !showsAsList(view()))}
            >
              <Icon name={layoutIcon()} />
            </button>
          </Show>
          <Show when={!props.state.query() && !collection()}>
            <button
              type="button"
              class="icon-button"
              aria-pressed={oldest()}
              aria-label={t("timeline.oldest_first")}
              title={oldest() ? t("timeline.sorted_oldest") : t("timeline.sorted_newest")}
              onClick={() => toggleOrder(scope(), library.data)}
            >
              <Icon name={oldest() ? "sort-up" : "sort-down"} />
            </button>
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
      </Show>
      <Show when={searchOpen() || props.state.query()}>
        <SearchBox state={props.state} />
      </Show>
      <Show when={fresh() !== 0}>
        <button type="button" class="new-entries" onClick={showNew}>
          {fresh() === 1 ? t("timeline.new_entries_one") : t("timeline.new_entries_n", { n: fresh() })}
        </button>
      </Show>
      <div class="timeline-scroll" ref={scroller} onScroll={scheduleSweep}>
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
        <Show when={welcome.shown()}>
          <WelcomePanel ref={welcome.ref} />
        </Show>
        <Show
          when={
            query.isSuccess &&
            entries().length === 0 &&
            // Filtered to nothing so far: the next page may have some.
            !(filteredAway() && query.hasNextPage && !stalled()) &&
            !firstRun() &&
            !welcome.shown()
          }
        >
          <div class="pane-center muted">
            <Show
              when={filteredAway()}
              fallback={
                <p>
                  {emptyText(
                    props.state,
                    !isHiddenScope(scope()) && visible.data?.subscriptions.length === 0,
                  )}
                </p>
              }
            >
              <p>{t("timeline.grid_only_videos")}</p>
              <button type="button" class="button" onClick={() => setShowsAsList(view(), true)}>
                {t("timeline.show_list")}
              </button>
              <Show when={query.hasNextPage}>
                <button type="button" class="button" disabled={query.isFetchingNextPage} onClick={loadMore}>
                  {t("timeline.load_more")}
                </button>
              </Show>
            </Show>
            <Show when={props.state.query() && scope().kind !== "all"}>
              <button
                type="button"
                class="button"
                onClick={() => navigate(`/?q=${encodeURIComponent(props.state.query())}`)}
              >
                {t("timeline.search_everything")}
              </button>
            </Show>
          </div>
        </Show>
        <div
          class="virtual-space"
          data-layout={layout()}
          data-masonry={masonry() ? "" : undefined}
          data-fixed-rows={layout() === "list" || layout() === "audio" ? "" : undefined}
          data-short-rows={shortRows() ? "" : undefined}
          style={{ height: `${virtual.getTotalSize()}px` }}
        >
          <For each={virtual.getVirtualItems()}>
            {(row) => {
              const item = () => items()[row.index];
              const style = (): JSX.CSSProperties =>
                lanes() > 1
                  ? {
                      transform: `translate(${(row.lane * 100).toString()}%, ${row.start}px)`,
                      width: `${100 / lanes()}%`,
                      ...(fixedGrid() && { height: `${row.size}px` }),
                    }
                  : {
                      transform: `translateY(${row.start}px)`,
                      ...(fixedSize() && { height: `${row.size}px` }),
                    };
              return (
                <Show when={item()}>
                  {(it) => (
                    <div
                      class="virtual-row"
                      data-index={row.index}
                      ref={(el) => {
                        if (!fixedSize()) measureNewRow(el);
                      }}
                      style={style()}
                    >
                      <Show
                        when={
                          it().kind === "entry" && (it() as Extract<TimelineItem, { kind: "entry" }>).entry
                        }
                        fallback={
                          <h2 class="date-header">
                            {(it() as Extract<TimelineItem, { kind: "header" }>).label}
                          </h2>
                        }
                      >
                        {(e) => (
                          <div
                            data-entry-id={e().id}
                            onPointerEnter={(ev) => hoverStart(ev, e())}
                            onPointerLeave={hoverEnd}
                            ref={(el) => menuTrigger(el, () => entryMenu(menuContext(), e()))}
                          >
                            <EntryCard
                              layout={layout()}
                              entry={e()}
                              selected={props.state.selectedId() === e().id}
                              onOpen={() => openEntry(e().id)}
                              priority={row.index <= lanes()}
                              titleOnly={shortRows()}
                            />
                          </div>
                        )}
                      </Show>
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
        <Show when={stalled() && query.hasNextPage && !query.isFetchingNextPage && entries().length > 0}>
          <div class="pane-center small">
            <button type="button" class="button" onClick={loadMore}>
              {t("timeline.load_more")}
            </button>
          </div>
        </Show>
      </div>
    </section>
  );
}

/** What an empty list says, by what it is. */
function emptyText(state: ReaderState, noFeeds: boolean): string {
  const q = state.query();
  if (q) return t("timeline.no_results", { q });
  switch (state.scope().kind) {
    case "starred":
      return t("timeline.empty_starred");
    case "later":
      return t("timeline.empty_later");
    case "history":
      return t("timeline.empty_history");
    default:
      if (noFeeds) return t("timeline.empty_no_feeds");
      return unreadOnly() ? t("timeline.empty_unread") : t("timeline.empty");
  }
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
