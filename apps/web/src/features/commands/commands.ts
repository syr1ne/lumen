// What each command in the registry (registry.ts) does. The shortcuts, the
// command palette, the help sheet and the phone's bottom bar all run these.

import { useNavigate } from "@solidjs/router";
import { useQueryClient } from "@tanstack/solid-query";
import {
  api,
  type Entry,
  type EntrySummary,
  type Library,
  type Subscription,
  unwrap,
} from "../../api/client";
import { dropFeedsFromLists, type EntryFlag, keys, refreshReading, toggleEntryFlag } from "../../api/queries";
import { confirmAction } from "../../components/Confirm";
import { toast, toastError } from "../../components/Toasts";
import { t } from "../../i18n";
import { safeUrl } from "../../lib/html";
import {
  groupByDate,
  layout,
  setGroupByDate,
  setLayout,
  setShowShorts,
  setSidebarHidden,
  setSidebarSide,
  setTheme,
  setUnreadOnly,
  showShorts,
  sidebarHidden,
  sidebarSide,
  toggleTheme,
  unreadOnly,
} from "../../lib/prefs";
import { undoLast } from "../../lib/undo";
import { signOut } from "../auth/signOut";
import { hiddenUnlocked } from "../hidden/lock";
import {
  collectionPath,
  hasOwnLayout,
  setShowsAsList,
  showsAsList,
  stepTab,
  stripTabs,
  type Tab,
  tabPath,
  visibleCategories,
} from "../layout/categories";
import { tabTarget } from "../layout/memory";
import { collectionOf, currentTab, type ReaderState, scopeView } from "../layout/state";
import {
  drawerOpen,
  helpOpen,
  paletteOpen,
  pane,
  setAddFeedOpen,
  setDiscover,
  setDrawerOpen,
  setEditing,
  setFeedManagerOpen,
  setHelpOpen,
  setMoveTarget,
  setNewFolderOpen,
  setPaletteOpen,
  setPane,
  setSearchOpen,
} from "../layout/ui";
import { refetchSubscription, refreshFeeds, refreshScope } from "../library/actions";
import { collapseAll, collapsed, expandAll, selectedIds, toggleFolder } from "../library/sidebarState";
import { buildTree, categoryLibrary, hiddenLibrary, visibleLibrary } from "../library/tree";
import { rateLabel } from "../media/PlayerBar";
import {
  episode,
  expanded,
  nextRate,
  playFromList,
  rate,
  setExpanded,
  setRate,
  skipAhead,
  skipBackward,
  stop,
  toggleMute,
  toggle as togglePlayer,
} from "../media/player";
import { copyEntry, openGallery, shareEntry } from "../reader/actions";
import { openExternal, openNow } from "../reader/links";
import { pointedEntry, quickLook, setQuickLook } from "../reader/peek";
import { toggleOrder } from "../timeline/display";
import { runProvided } from "./handlers";
import { scopeRow, stepRow, type TreeKey, visibleRows } from "./nav";
import { COMMANDS, type CommandDef, type CommandId, type Pane } from "./registry";

export interface Command extends CommandDef {
  run: () => void;
}

/** What the timeline on screen shares with the commands. */
export interface TimelineHandle {
  /** The loaded entries, in order. */
  entries: () => EntrySummary[];
  /** The header's "mark all as read" (the same function, so both behave alike). */
  markAllRead: () => Promise<void>;
  /** Marks everything above (or below) an entry read, with undo. */
  markRelative: (id: number, above: boolean) => Promise<void>;
  /** More entries load as the list scrolls. */
  hasMore: () => boolean;
}

const phone = () => typeof matchMedia !== "undefined" && matchMedia("(max-width: 700px)").matches;

/**
 * The sidebar's rows (links, category groups too), in screen order: the
 * keyboard cursor moves over them. Not the rows of a folder that is closing
 * (inert while its dissolve plays).
 */
function treeLinks(): HTMLElement[] {
  return [
    ...document.querySelectorAll<HTMLElement>(
      ".reader-layout .sidebar-scroll :is(.nav-item, .group-link):not([inert], [inert] *)",
    ),
  ];
}

/** The sidebar row the keyboard is on: the focused link, else the open list's. */
function treeCursor(): HTMLElement | undefined {
  const links = treeLinks();
  const focused = document.activeElement;
  return links.find((a) => a === focused) ?? links.find((a) => a.classList.contains("active"));
}

/** The feed or folder a sidebar link opens. */
function linkRow(el: Element | undefined): TreeKey | undefined {
  const href = el?.getAttribute("href") ?? "";
  const feed = /^(?:\/hidden)?\/feed\/(\d+)$/.exec(href);
  if (feed) return { kind: "feed", feedId: Number(feed[1]) };
  const folder = /^(?:\/hidden)?\/folder\/(\d+)$/.exec(href);
  if (folder) return { kind: "folder", id: Number(folder[1]) };
  return undefined;
}

function openUrl(url: string | null | undefined): void {
  const safe = safeUrl(url);
  if (safe) openNow(safe);
}

export function useCommands(state: ReaderState, timeline: () => TimelineHandle | undefined): () => Command[] {
  const qc = useQueryClient();
  const navigate = useNavigate();

  const loaded = () => timeline()?.entries() ?? [];
  const library = () => qc.getQueryData<Library>(keys.library);
  const current = (): EntrySummary | undefined => {
    const id = state.selectedId();
    if (id === undefined) return undefined;
    return qc.getQueryData<Entry>(keys.entry(id)) ?? loaded().find((e) => e.id === id);
  };
  const needEntry = (): EntrySummary | undefined => {
    const e = current();
    if (!e) toast({ title: t("command.select_entry_first") });
    return e;
  };
  const openIndex = (index: number) => {
    const e = loaded()[index];
    if (e) state.open(e.id);
  };
  const step = (delta: number) => {
    const list = loaded();
    if (list.length === 0) return;
    const index = list.findIndex((e) => e.id === state.selectedId());
    // Legacy said so at the ends (the last one only when nothing more loads).
    if (index === 0 && delta < 0) toast({ title: t("timeline.at_first") });
    else if (index === list.length - 1 && delta > 0 && !timeline()?.hasMore())
      toast({ title: t("timeline.at_last") });
    openIndex(index < 0 ? 0 : Math.min(list.length - 1, Math.max(0, index + delta)));
  };
  const markSide = (above: boolean) => {
    const e = needEntry();
    if (e) void timeline()?.markRelative(e.id, above);
  };
  const withEntry = (work: (e: EntrySummary) => Promise<void>) => {
    const e = needEntry();
    if (e) void work(e).catch(toastError);
  };
  const toggle = (flag: EntryFlag) => {
    const e = needEntry();
    if (e) void toggleEntryFlag(qc, e, flag).catch(toastError);
  };

  // Panes
  const focusPane = (p: Pane) => {
    setPane(p);
    if (p === "sidebar") {
      if (phone()) setDrawerOpen(true);
      treeCursor()?.focus();
      if (!document.activeElement?.closest(".sidebar")) treeLinks()[0]?.focus();
      return;
    }
    const active = document.activeElement;
    if (active instanceof HTMLElement && active.closest(".sidebar")) active.blur();
    if (drawerOpen()) setDrawerOpen(false);
  };
  const scrollReader = (pages: number) => {
    const el = document.querySelector<HTMLElement>(".reader-layout .reader-scroll");
    if (!el) return;
    el.scrollBy({ top: el.clientHeight * pages });
  };

  // Sidebar cursor (the sidebar has the keyboard)
  const moveCursor = (delta: number) => {
    const links = treeLinks();
    if (links.length === 0) return;
    const at = links.indexOf(treeCursor() ?? (links[0] as HTMLElement));
    links[Math.min(links.length - 1, Math.max(0, at + delta))]?.focus();
  };
  const expandCursor = (open: boolean) => {
    const twisty = treeCursor()?.closest(".tree-row")?.querySelector<HTMLElement>(".twisty");
    if (twisty && (twisty.getAttribute("aria-expanded") === "true") !== open) twisty.click();
  };

  /** The feed or folder actions apply to: the sidebar cursor, else the open one. */
  const currentRow = (): TreeKey | undefined => {
    if (pane() === "sidebar") {
      const row = linkRow(treeCursor());
      if (row) return row;
    }
    return scopeRow(state.scope());
  };
  const currentSub = (): Subscription | undefined => {
    const row = currentRow();
    return row?.kind === "feed" ? library()?.subscriptions.find((s) => s.feed_id === row.feedId) : undefined;
  };
  const needRow = (): TreeKey | undefined => {
    const row = currentRow();
    if (!row) toast({ title: t("command.select_feed_first") });
    return row;
  };
  const goRow = (row: TreeKey | undefined) => {
    const prefix = state.tab() === "hidden" ? "/hidden" : "";
    if (row) navigate(prefix + (row.kind === "feed" ? `/feed/${row.feedId}` : `/folder/${row.id}`));
  };
  /** The sidebar's library for the tab: the hidden feeds in the Hidden tab, else the rest. */
  const tabLibrary = (): Library | undefined => {
    const lib = library();
    if (!lib) return undefined;
    return state.tab() === "hidden" ? hiddenLibrary(lib) : visibleLibrary(lib);
  };
  /** The tab's category groups, in the sidebar's order. */
  const tabCategories = () => {
    const tab = state.tab();
    return typeof tab === "number" ? [tab] : visibleCategories();
  };
  const stepFeed = (delta: number) => {
    const lib = tabLibrary();
    if (!lib) return;
    const rows = tabCategories().flatMap((c) => visibleRows(buildTree(categoryLibrary(lib, c)), collapsed()));
    goRow(stepRow(rows, scopeRow(state.scope()), delta));
  };

  /** `r`: ask the server to fetch the open feed, folder, or everything now. */
  const refresh = () => refreshScope(qc, state.scope(), library());

  const unsubscribe = async () => {
    const row = needRow();
    if (!row) return;
    // Only an open list that goes away moves the reader: back to its tab.
    const open = scopeRow(state.scope());
    const wasOpen =
      row.kind === "feed"
        ? open?.kind === "feed" && open.feedId === row.feedId
        : open?.kind === "folder" && open.id === row.id;
    try {
      if (row.kind === "feed") {
        const sub = currentSub();
        if (!sub) return;
        if (!(await confirmAction(t("feed.unsubscribe_confirm", { name: sub.title }), t("feed.unsubscribe"))))
          return;
        await unwrap(api.DELETE("/api/v1/subscriptions/{id}", { params: { path: { id: sub.id } } }));
        dropFeedsFromLists(qc, new Set([sub.feed_id]));
        await refreshReading(qc);
      } else {
        const folder = library()?.folders.find((f) => f.id === row.id);
        if (!folder) return;
        if (!(await confirmAction(t("folder.delete_confirm", { name: folder.name }), t("folder.delete"))))
          return;
        await unwrap(api.DELETE("/api/v1/folders/{id}", { params: { path: { id: folder.id } } }));
        await qc.invalidateQueries({ queryKey: keys.library });
      }
      if (wasOpen) navigate(state.tab() === "hidden" ? "/hidden" : tabPath(currentTab()));
    } catch (err) {
      toastError(err);
    }
  };

  const view = (n: number) => () => navigate(`/view/${n}`);
  /** The strip's tabs: All, the shown categories, Hidden while unlocked. */
  const tabs = () => stripTabs(visibleCategories(), hiddenUnlocked());
  /** Where a tab leads, and how, as its cell does (memory.ts, state.ts). */
  const toTab = (v: Tab) =>
    state.goTab(
      v,
      tabTarget(v, {
        current: state.tab(),
        collection: collectionOf(state.scope()),
        library: library(),
        unlocked: hiddenUnlocked(),
      }),
    );
  /** The n-th tab in the strip's order. */
  const tab = (n: number) => () => {
    const v = tabs()[n];
    if (v !== undefined) toTab(v);
  };
  const nextTab = (delta: number) => {
    const v = stepTab(tabs(), state.tab(), delta);
    if (v !== undefined) toTab(v);
  };

  /** Runs `work` with the episode loaded in the player, or says nothing is. */
  const withEpisode = (work: () => void) => () => {
    if (episode()) work();
    else toast({ title: t("player.nothing_playing") });
  };

  const runs: Record<CommandId, () => void> = {
    "entry.next": () => step(1),
    "entry.prev": () => step(-1),
    "entry.first": () => openIndex(0),
    "entry.last": () => openIndex(loaded().length - 1),
    "entry.open": () => {
      if (state.selectedId() === undefined) step(1);
      if (state.selectedId() !== undefined || loaded().length > 0) setPane("reader");
    },
    "entry.close": () => {
      if (pane() === "reader") setPane("list");
      else state.close();
    },
    "reader.down": () => {
      const el = document.querySelector<HTMLElement>(".reader-layout .reader-scroll");
      // At the end of the article, go on to the next entry.
      if (!el || el.scrollTop + el.clientHeight >= el.scrollHeight - 4) step(1);
      else scrollReader(0.8);
    },
    "reader.up": () => scrollReader(-0.8),
    "reader.next": () => step(1),
    "reader.prev": () => step(-1),
    "tree.down": () => moveCursor(1),
    "tree.up": () => moveCursor(-1),
    "tree.collapse": () => expandCursor(false),
    "tree.expand": () => expandCursor(true),
    "tree.open": () => {
      treeCursor()?.click();
      focusPane("list");
    },
    "sub.next": () => stepFeed(1),
    "sub.prev": () => stepFeed(-1),
    "view.next": () => nextTab(1),
    "view.prev": () => nextTab(-1),
    "go.all": () => navigate("/"),
    // Within the tab's category, as the sidebar's links (ADR 0021).
    "go.starred": () => navigate(collectionPath(state.tab(), "starred")),
    "go.later": () => navigate(collectionPath(state.tab(), "later")),
    "go.history": () => navigate(collectionPath(state.tab(), "history")),
    "go.highlights": () => navigate(collectionPath(state.tab(), "highlights")),
    "view.articles": view(0),
    "view.social": view(1),
    "view.pictures": view(2),
    "view.videos": view(3),
    "view.audio": view(4),
    "view.notifications": view(5),
    "view.tab1": tab(0),
    "view.tab2": tab(1),
    "view.tab3": tab(2),
    "view.tab4": tab(3),
    "view.tab5": tab(4),
    "view.tab6": tab(5),
    "view.tab7": tab(6),
    "view.tab8": tab(7),
    "entry.star": () => toggle("starred"),
    "entry.read": () => toggle("read"),
    "entry.later": () => toggle("read_later"),
    "entry.browser": () => openExternal(needEntry()?.url),
    "entry.website": () => openExternal(needEntry()?.url),
    "entry.copy_link": () => withEntry((e) => copyEntry(e, "link")),
    "entry.copy_title": () => withEntry((e) => copyEntry(e, "title")),
    "entry.copy_title_link": () => withEntry((e) => copyEntry(e, "title_link")),
    "entry.copy_markdown": () => withEntry((e) => copyEntry(e, "markdown")),
    "entry.share": () => withEntry(shareEntry),
    "entry.print": () => {
      if (needEntry()) runProvided("entry.print");
    },
    "reader.find": () => {
      if (needEntry()) runProvided("reader.find");
    },
    "entry.toc": () => {
      if (needEntry()) runProvided("entry.toc");
    },
    "entry.gallery": () => {
      const e = needEntry();
      // The open article's pictures; an entry still loading has only its media.
      if (e && !(qc.getQueryData(keys.entry(e.id)) && runProvided("entry.gallery")))
        openGallery(undefined, e);
    },
    "entry.quick_look": () => {
      if (quickLook() !== undefined) return setQuickLook(undefined);
      const id = pointedEntry() ?? needEntry()?.id;
      if (id !== undefined) setQuickLook(id);
    },
    "entry.highlight": () => {
      if (needEntry() && !runProvided("entry.highlight")) toast({ title: t("highlights.select_first") });
    },
    "entry.note": () => {
      if (needEntry() && !runProvided("entry.note")) toast({ title: t("highlights.select_first") });
    },
    "entry.highlights_markdown": () => {
      if (needEntry() && !runProvided("entry.highlights_markdown"))
        toast({ title: t("highlights.none_here") });
    },
    "highlights.export": () =>
      void import("../highlights/markdown").then((m) => m.exportAll({})).catch(toastError),
    "entry.read_above": () => markSide(true),
    "entry.read_below": () => markSide(false),
    "entry.full_text": () => {
      if (needEntry()) runProvided("entry.full_text");
    },
    "player.toggle": () => {
      // The player if it has an episode, else the open entry's audio.
      if (episode()) return togglePlayer();
      const e = current();
      if (e) void playFromList(qc, e);
      else toast({ title: t("player.nothing_playing") });
    },
    "player.back": () => skipBackward(),
    "player.forward": () => skipAhead(),
    "player.mute": withEpisode(toggleMute),
    "player.speed": () => {
      setRate(nextRate(rate()));
      toast({ title: t("player.speed_now", { rate: rateLabel(rate()) }) });
    },
    "player.expand": withEpisode(() => setExpanded(!expanded())),
    "player.open_entry": withEpisode(() => {
      const id = episode()?.entryId;
      if (id === undefined) return;
      setExpanded(false);
      state.open(id);
      setPane("reader");
    }),
    "player.close": () => stop(),
    "timeline.mark_all": () => void timeline()?.markAllRead(),
    "timeline.refresh": () => void refresh(),
    "timeline.unread": () => setUnreadOnly(!unreadOnly()),
    "timeline.search": () => setSearchOpen(true),
    "timeline.shorts": () => setShowShorts(!showShorts()),
    "timeline.sort": () => toggleOrder(state.scope(), library()),
    "timeline.group_date": () => setGroupByDate(!groupByDate()),
    // Grid or list, for the category on screen (ADR 0022).
    "timeline.layout": () => {
      const v = scopeView(state.scope(), library());
      if (hasOwnLayout(v)) setShowsAsList(v, !showsAsList(v));
      else toast({ title: t("timeline.layout_none") });
    },
    "app.undo": () => undoLast(),
    "sub.edit": () => {
      const row = needRow();
      if (row?.kind === "folder") setEditing({ kind: "folder", id: row.id });
      const sub = row?.kind === "feed" ? currentSub() : undefined;
      if (sub) setEditing({ kind: "subscription", id: sub.id });
    },
    "sub.unsubscribe": () => void unsubscribe(),
    "sub.open_feed": () => {
      if (needRow()) openUrl(currentSub()?.url);
    },
    "sub.open_site": () => {
      if (needRow()) openUrl(currentSub()?.site_url);
    },
    "sub.toggle_folder": () => {
      const row = needRow();
      if (row?.kind === "folder") toggleFolder(row.id);
    },
    "sub.collapse_all": () =>
      collapseAll(
        (tabLibrary()?.folders ?? []).filter((f) => tabCategories().includes(f.category)).map((f) => f.id),
      ),
    "sub.expand_all": () => expandAll(),
    "sub.manager": () => setFeedManagerOpen(true),
    "sub.refetch": () => {
      const row = needRow();
      const sub = row?.kind === "feed" ? currentSub() : undefined;
      if (sub) void refetchSubscription(sub);
    },
    "sub.move": () => {
      // The sidebar's selection, else the feed or folder at the cursor / on screen.
      const subs = selectedIds("s");
      const folders = selectedIds("f");
      if (subs.length + folders.length > 0) return setMoveTarget({ subscriptions: subs, folders });
      const row = needRow();
      if (row?.kind === "folder") setMoveTarget({ subscriptions: [], folders: [row.id] });
      const sub = row?.kind === "feed" ? currentSub() : undefined;
      if (sub) setMoveTarget({ subscriptions: [sub.id], folders: [] });
    },
    "app.refresh_all": () => void refreshFeeds(),
    "app.new_folder": () => setNewFolderOpen(true),
    "focus.sidebar": () => focusPane("sidebar"),
    "focus.timeline": () => focusPane("list"),
    "focus.reader": () => {
      if (state.selectedId() !== undefined) focusPane("reader");
    },
    "focus.left": () => {
      if (pane() === "reader") focusPane("list");
      else if (pane() === "list") focusPane("sidebar");
    },
    "layout.sidebar": () => {
      if (phone()) setDrawerOpen(!drawerOpen());
      else setSidebarHidden(!sidebarHidden());
    },
    "layout.side": () => setSidebarSide(sidebarSide() === "right" ? "left" : "right"),
    "layout.wide": () => setLayout(layout() === "wide" ? "auto" : "wide"),
    "theme.toggle": () => toggleTheme(),
    "theme.light": () => setTheme("light"),
    "theme.dark": () => setTheme("dark"),
    "theme.system": () => setTheme("system"),
    "app.palette": () => setPaletteOpen(!paletteOpen()),
    "app.add": () => setAddFeedOpen(true),
    "app.discover": () => setDiscover({ tab: "rsshub" }),
    "app.settings": () => navigate("/settings"),
    "app.account": () => navigate("/settings/account"),
    "app.rules": () => navigate("/settings/rules"),
    "app.toolbar": () => {
      navigate("/settings/appearance");
      // The editor is further down the page.
      setTimeout(() => document.getElementById("toolbar-h")?.scrollIntoView({ block: "start" }), 50);
    },
    "app.data": () => navigate("/settings/library"),
    "app.sign_out": () => void signOut(qc, navigate),
    "app.help": () => setHelpOpen(!helpOpen()),
  };

  const list: Command[] = COMMANDS.map((def) => ({ ...def, run: runs[def.id] }));
  return () => list;
}
