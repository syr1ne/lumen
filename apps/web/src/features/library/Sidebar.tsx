import { A, useLocation, useNavigate } from "@solidjs/router";
import { useQueryClient } from "@tanstack/solid-query";
import { createEffect, createMemo, createSignal, type JSX, Show } from "solid-js";
import { api, type Folder, type Library, type Subscription, unwrap } from "../../api/client";
import { keys, useFullLibrary, useLibrary } from "../../api/queries";
import { ByKey } from "../../components/ByKey";
import { Icon, type IconName } from "../../components/Icon";
import { type MenuSpec, menuTrigger, openMenu } from "../../components/Menu";
import { toastError } from "../../components/Toasts";
import { t } from "../../i18n";
import { WAVES } from "../../lib/boxyWave";
import { createPresence } from "../../lib/boxyWave/solid";
import { isDark, isPhone, setSidebarSide, showUnreadCounts, sidebarSide, toggleTheme } from "../../lib/prefs";
import { composing, displayKeys } from "../../lib/shortcuts";
import { offerUndo } from "../../lib/undo";
import { hiddenUnlocked } from "../hidden/lock";
import { lockHidden, setUnlockDialog } from "../hidden/state";
import {
  CATEGORY_ICONS,
  CATEGORY_KEYS,
  collectionPath,
  tabPath,
  visibleCategories,
} from "../layout/categories";
import { currentTab, type ReaderState } from "../layout/state";
import {
  drawerOpen,
  setAddFeedOpen,
  setDrawerOpen,
  setEditing,
  setHelpOpen,
  setNewFolderOpen,
  setPaletteOpen,
} from "../layout/ui";
import { retryWithoutThumb, thumbSrc } from "../media/media";
import { saveMoves } from "./actions";
import {
  type Drop,
  type DropZone,
  dragItems,
  dragText,
  dropAt,
  invertMoves,
  movedToCategory,
  planDrop,
  sameDrop,
} from "./dnd";
import { feedMenu, folderMenu, type MenuContext, selectionMenu, sidebarOptionsMenu } from "./menus";
import {
  clearSelection,
  closedGroups,
  collapseAll,
  collapsed,
  dragging,
  dropHint,
  expandAll,
  expandCategoryGroup,
  expandFolder,
  groupKey,
  groupSites,
  hideReadFeeds,
  openGroups,
  pruneSelection,
  type RowKey,
  renaming,
  selection,
  selectRange,
  setDragging,
  setDropHint,
  setRenaming,
  subscriptionSort,
  toggleCategoryGroup,
  toggleFolder,
  toggleGroup,
  toggleSelected,
} from "./sidebarState";
import {
  buildTree,
  categoryLibrary,
  type FolderNode,
  groupBySite,
  hiddenLibrary,
  isHiddenFolder,
  isHiddenSub,
  isSiteGroup,
  type SiteGroup,
  type Tree,
} from "./tree";

function Count(props: { n: number }) {
  return (
    <Show when={props.n > 0 && showUnreadCounts()}>
      <span class="count">{props.n > 999 ? "999+" : props.n}</span>
    </Show>
  );
}

/** A feed's icon (a thumbnail through the server, by default); the RSS glyph when it has none or it fails. */
export function Favicon(props: { src: string | null | undefined }) {
  const [failed, setFailed] = createSignal<string>();
  const src = () => (props.src && props.src !== failed() ? props.src : undefined);
  return (
    <Show when={src()} fallback={<Icon name="rss" size={16} />}>
      {(url) => (
        <img
          class="favicon"
          src={thumbSrc(url(), 16)}
          alt=""
          loading="lazy"
          decoding="async"
          referrerpolicy="no-referrer"
          onError={(e) => retryWithoutThumb(e.currentTarget, url()) || setFailed(url())}
        />
      )}
    </Show>
  );
}

/**
 * Renaming a feed or folder in place (legacy sidebar.rs:430-495): Enter or
 * leaving the field saves, Escape cancels. An empty feed name goes back to
 * the feed's own title; an empty folder name changes nothing.
 */
function RenameField(props: { value: string; label: string; onSave: (name: string) => Promise<void> }) {
  let done = false;
  const finish = async (input: HTMLInputElement, save: boolean, keyboard = false) => {
    if (done) return;
    done = true;
    const name = input.value.trim();
    const row = input.closest(".tree-row");
    if (save && name !== props.value) await props.onSave(name).catch(toastError);
    setRenaming(undefined);
    // Enter or Escape: the keyboard goes back to the row (not to <body>).
    if (keyboard) row?.querySelector<HTMLElement>("a.nav-item")?.focus();
  };
  return (
    <input
      class="rename-field"
      type="text"
      value={props.value}
      maxLength={200}
      aria-label={props.label}
      ref={(el) =>
        queueMicrotask(() => {
          el.focus();
          el.select();
        })
      }
      onKeyDown={(e) => {
        e.stopPropagation();
        if (composing(e)) return;
        if (e.key === "Enter") void finish(e.currentTarget, true, true);
        else if (e.key === "Escape") void finish(e.currentTarget, false, true);
      }}
      onBlur={(e) => void finish(e.currentTarget, true)}
    />
  );
}

function NavLink(props: { href: string; icon: IconName; label: string; count?: number }) {
  return (
    <A
      href={props.href}
      // Exact: All (`/view/0`) isn't current on Starred (`/view/0/starred`).
      end
      class="nav-item"
      activeClass="active"
      onClick={() => setDrawerOpen(false)}
    >
      <Icon name={props.icon} />
      <span class="nav-label">{props.label}</span>
      <Count n={props.count ?? 0} />
    </A>
  );
}

interface RowProps {
  ctx: MenuContext;
  /** Every visible row in order, for shift-click ranges. */
  order: () => RowKey[];
}

/** Where a feed or folder row leads: under /hidden in the Hidden tab. */
const rowPath = (ctx: MenuContext, path: string) => (ctx.hidden ? `/hidden${path}` : path);

/**
 * Plain click navigates; ⌘/Ctrl-click and Shift-click select instead. A
 * plain click closes the phone's drawer unless `keepDrawer` (a folder
 * decides that itself).
 */
function selectOnClick(e: MouseEvent, key: RowKey, order: () => RowKey[], keepDrawer = false): boolean {
  if (e.metaKey || e.ctrlKey) {
    e.preventDefault();
    toggleSelected(key);
    return true;
  }
  if (e.shiftKey) {
    e.preventDefault();
    selectRange(key, order());
    return true;
  }
  // A plain click starts the next Shift-click range here.
  clearSelection(key);
  if (!keepDrawer) setDrawerOpen(false);
  return false;
}

/**
 * Rows drag with a mouse or trackpad only: on touch screens a long press
 * opens the row's menu, and Move to… does the same job everywhere. In the
 * Hidden tab only hidden rows drag (`key`): a folder shown there only for
 * the hidden feeds inside would take its other feeds along (dnd.ts).
 */
const canDrag = (ctx: MenuContext, key?: RowKey) => {
  if (typeof matchMedia !== "function" || !matchMedia("(pointer: fine)").matches) return false;
  if (!ctx.hidden || key === undefined) return true;
  const lib = ctx.library();
  if (!lib) return false;
  const id = Number(key.slice(1));
  if (key.startsWith("f")) return isHiddenFolder(lib, id);
  const sub = lib.subscriptions.find((x) => x.id === id);
  return sub !== undefined && isHiddenSub(lib, sub);
};

/** How a row shows the drop it would take: a highlight inside, or a line before or after. */
function dropMark(key: RowKey): DropZone | undefined {
  const hint = dropHint();
  if (!hint) return undefined;
  if (hint.kind === "into") return hint.folder != null && key === `f${hint.folder}` ? "into" : undefined;
  return hint.row === key ? hint.kind : undefined;
}

/** The menu for a row: the selection's when the row is part of it, else the row's own. */
function rowMenu(ctx: MenuContext, key: RowKey, own: () => MenuSpec): MenuSpec {
  if (selection().size > 1 && selection().has(key)) return selectionMenu(ctx);
  if (selection().size > 0 && !selection().has(key)) clearSelection();
  return own();
}

function FeedItem(props: RowProps & { sub: Subscription }) {
  const key = (): RowKey => `s${props.sub.id}`;
  return (
    <div
      class="tree-row"
      data-row={key()}
      data-selected={selection().has(key()) ? "" : undefined}
      data-dragging={dragging().includes(key()) ? "" : undefined}
      data-drop={dropMark(key())}
      draggable={canDrag(props.ctx, key()) && renaming() !== key()}
      ref={(el) => menuTrigger(el, () => rowMenu(props.ctx, key(), () => feedMenu(props.ctx, props.sub)))}
    >
      <Show when={renaming() === key()}>
        <RenameField
          value={props.sub.custom_title ?? props.sub.title}
          label={t("library.rename")}
          onSave={async (name) => {
            await unwrap(
              api.PATCH("/api/v1/subscriptions/{id}", {
                params: { path: { id: props.sub.id } },
                body: { title: name || null },
              }),
            );
            await props.ctx.qc.invalidateQueries({ queryKey: keys.library });
          }}
        />
      </Show>
      <A
        href={rowPath(props.ctx, `/feed/${props.sub.feed_id}`)}
        class="nav-item feed"
        activeClass="active"
        hidden={renaming() === key()}
        // The row drags, not the link (which would carry its address).
        draggable={canDrag(props.ctx) ? false : undefined}
        title={props.sub.last_error ? t("feed.error", { error: props.sub.last_error }) : props.sub.title}
        onClick={(e) => selectOnClick(e, key(), props.order)}
        onDblClick={(e) => {
          e.preventDefault();
          setRenaming(key());
        }}
      >
        <Favicon src={props.sub.image} />
        <span class="nav-label">{props.sub.title}</span>
        <Show when={selection().has(key())}>
          <span class="visually-hidden">{t("library.is_selected")}</span>
        </Show>
        <Show when={props.sub.paused}>
          <span class="feed-paused" title={t("feed.is_paused")}>
            <Icon name="pause" size={12} />
            <span class="visually-hidden">{t("feed.is_paused")}</span>
          </span>
        </Show>
        <Show when={props.sub.error_count > 0}>
          <span class="feed-error" title={t("feed.has_error")}>
            !<span class="visually-hidden">{t("feed.has_error")}</span>
          </span>
        </Show>
        <Count n={props.sub.unread_count} />
      </A>
      <button
        type="button"
        class="row-action"
        aria-label={t("feed.edit", { name: props.sub.title })}
        onClick={() => setEditing({ kind: "subscription", id: props.sub.id })}
      >
        <Icon name="edit" size={14} />
      </button>
    </div>
  );
}

/**
 * A folder's, group's or category's rows as they open and close: the pixel
 * dissolve, with the rows staying in place (inert) until their ash is gone,
 * so the rows below don't move up under it. One area for the whole tree:
 * several toggled quickly (or Collapse all) show at once.
 */
const treePresence = (open: () => boolean) => createPresence(open, "tree", WAVES.quick);

/** "3 feeds from example.com": a closed group of feeds from one website. */
function SiteGroupItem(props: RowProps & { group: SiteGroup }) {
  const open = () => openGroups().has(props.group.key);
  const rows = treePresence(open);
  return (
    <li>
      <div class="tree-row site-group">
        <button
          type="button"
          class="twisty"
          aria-expanded={open()}
          aria-label={open() ? t("folder.collapse") : t("folder.expand")}
          onClick={() => toggleGroup(props.group.key)}
        >
          <Icon name="chevron" size={12} />
        </button>
        <button
          type="button"
          class="nav-item group-label"
          aria-expanded={open()}
          onClick={() => toggleGroup(props.group.key)}
        >
          <Favicon src={props.group.subscriptions.find((s) => s.image)?.image} />
          <span class="nav-label">
            {t("library.site_group", { n: props.group.subscriptions.length, host: props.group.host })}
          </span>
          <Count n={props.group.unread} />
        </button>
      </div>
      <Show when={rows.shown()}>
        <ul ref={rows.ref} class="tree">
          <ByKey each={props.group.subscriptions} by={(s) => s.id}>
            {(sub) => (
              <li>
                <FeedItem sub={sub()} ctx={props.ctx} order={props.order} />
              </li>
            )}
          </ByKey>
        </ul>
      </Show>
    </li>
  );
}

/** A folder's feeds, grouped by website when asked. */
function Subscriptions(props: RowProps & { subs: Subscription[]; scope: string }) {
  const rows = () => (groupSites() ? groupBySite(props.subs, props.scope) : props.subs);
  // A key is always the same kind of row: a site group's or a feed's.
  return (
    <ByKey each={rows()} by={(row) => (isSiteGroup(row) ? row.key : `s${row.id}`)}>
      {(row) =>
        isSiteGroup(row()) ? (
          <SiteGroupItem group={row() as SiteGroup} ctx={props.ctx} order={props.order} />
        ) : (
          <li>
            <FeedItem sub={row() as Subscription} ctx={props.ctx} order={props.order} />
          </li>
        )
      }
    </ByKey>
  );
}

/** The folder's emoji, else a folder drawn open or closed as the folder is. */
function FolderIcon(props: { folder: Folder; open: boolean }) {
  return (
    <span class="folder-icon" data-color={props.folder.color ?? undefined}>
      <Show
        when={props.folder.icon}
        fallback={<Icon name={props.open ? "folder-open" : "folder"} size={16} />}
      >
        {(icon) => <span class="folder-emoji">{icon()}</span>}
      </Show>
    </span>
  );
}

/**
 * A folder row. No chevron: its name opens it. The first click shows its
 * entries and opens it; clicking it again while its entries show closes it
 * (and opens it again). The icon shows which. On a phone the drawer stays
 * open when the click opened the folder, so a feed inside can be chosen.
 */
function FolderItem(props: RowProps & { node: FolderNode }): JSX.Element {
  const location = useLocation();
  const open = () => !collapsed().has(props.node.folder.id);
  const rows = treePresence(open);
  const key = (): RowKey => `f${props.node.folder.id}`;
  const path = () => rowPath(props.ctx, `/folder/${props.node.folder.id}`);
  const click = (e: MouseEvent) => {
    if (selectOnClick(e, key(), props.order, true)) return;
    const id = props.node.folder.id;
    // The second click of a double-click (which renames) changes nothing.
    if (e.detail > 1) {
      e.preventDefault();
      return;
    }
    if (location.pathname === path()) {
      e.preventDefault();
      toggleFolder(id);
    } else if (!open()) expandFolder(id);
    else setDrawerOpen(false);
  };
  return (
    <li>
      <div
        class="tree-row"
        data-row={key()}
        data-selected={selection().has(key()) ? "" : undefined}
        data-dragging={dragging().includes(key()) ? "" : undefined}
        data-drop={dropMark(key())}
        draggable={canDrag(props.ctx, key()) && renaming() !== key()}
        ref={(el) =>
          menuTrigger(el, () => rowMenu(props.ctx, key(), () => folderMenu(props.ctx, props.node.folder)))
        }
      >
        <Show when={renaming() === key()}>
          <RenameField
            value={props.node.folder.name}
            label={t("library.rename")}
            onSave={async (name) => {
              if (!name) return;
              await unwrap(
                api.PATCH("/api/v1/folders/{id}", {
                  params: { path: { id: props.node.folder.id } },
                  body: { name },
                }),
              );
              await props.ctx.qc.invalidateQueries({ queryKey: keys.library });
            }}
          />
        </Show>
        <A
          href={path()}
          class="nav-item folder"
          activeClass="active"
          aria-expanded={open()}
          hidden={renaming() === key()}
          draggable={canDrag(props.ctx) ? false : undefined}
          onClick={click}
          onDblClick={(e) => {
            e.preventDefault();
            setRenaming(key());
          }}
        >
          <FolderIcon folder={props.node.folder} open={open()} />
          <span class="nav-label">{props.node.folder.name}</span>
          <Show when={props.ctx.hidden && props.node.folder.hidden}>
            <span class="feed-paused" title={t("hidden.is_hidden")}>
              <Icon name="eye-off" size={12} />
              <span class="visually-hidden">{t("hidden.is_hidden")}</span>
            </span>
          </Show>
          <Show when={selection().has(key())}>
            <span class="visually-hidden">{t("library.is_selected")}</span>
          </Show>
          <Count n={props.node.unread} />
        </A>
        <button
          type="button"
          class="row-action"
          aria-label={t("folder.edit", { name: props.node.folder.name })}
          onClick={() => setEditing({ kind: "folder", id: props.node.folder.id })}
        >
          <Icon name="edit" size={14} />
        </button>
      </div>
      <Show when={rows.shown()}>
        <ul ref={rows.ref} class="tree">
          <ByKey each={props.node.children} by={(c) => c.folder.id}>
            {(child) => <FolderItem node={child()} ctx={props.ctx} order={props.order} />}
          </ByKey>
          <Subscriptions
            subs={props.node.subscriptions}
            scope={`f${props.node.folder.id}`}
            ctx={props.ctx}
            order={props.order}
          />
        </ul>
      </Show>
    </li>
  );
}

/** One category's folders and feeds, under its group header. */
interface Group {
  category: number;
  key: string;
  tree: Tree;
}

/** Every row the groups hold, open or not. */
function allRows(groups: readonly Group[]): RowKey[] {
  const out: RowKey[] = [];
  const walk = (nodes: FolderNode[]) => {
    for (const n of nodes) {
      out.push(`f${n.folder.id}`);
      walk(n.children);
      for (const s of n.subscriptions) out.push(`s${s.id}`);
    }
  };
  for (const g of groups) {
    walk(g.tree.folders);
    for (const s of g.tree.subscriptions) out.push(`s${s.id}`);
  }
  return out;
}

/**
 * Visible rows top to bottom (open groups, folders and site groups), for
 * range selection. A bare group (a category tab's) is always open.
 */
function visibleRows(groups: readonly Group[], bare: boolean): RowKey[] {
  const out: RowKey[] = [];
  const addSubs = (list: Subscription[], scope: string) => {
    const rows = groupSites() ? groupBySite(list, scope) : list;
    for (const row of rows) {
      if (!isSiteGroup(row)) out.push(`s${row.id}`);
      else if (openGroups().has(row.key)) for (const s of row.subscriptions) out.push(`s${s.id}`);
    }
  };
  const walk = (nodes: FolderNode[]) => {
    for (const n of nodes) {
      out.push(`f${n.folder.id}`);
      if (collapsed().has(n.folder.id)) continue;
      walk(n.children);
      addSubs(n.subscriptions, `f${n.folder.id}`);
    }
  };
  for (const g of groups) {
    if (!bare && closedGroups().has(g.key)) continue;
    walk(g.tree.folders);
    addSubs(g.tree.subscriptions, g.key);
  }
  return out;
}

/**
 * A category's group (styled like a sidebar section): it opens and closes
 * with its chevron or its name and shows the category's unread count; the
 * tab strip, not the name, switches to the category (ADR 0021); the same
 * in the Hidden tab, which lists only the categories holding hidden feeds.
 * Groups can't be
 * renamed or deleted, only hidden in Settings › Appearance. On a
 * category's own tab the group is bare: the tab already names it, so its
 * folders and feeds stand on their own, always open.
 */
function CategoryGroup(props: RowProps & { group: Group; bare: boolean; current?: boolean }) {
  const navigate = useNavigate();
  const open = () => props.bare || !closedGroups().has(props.group.key);
  const rows = treePresence(open);
  const label = () => t(CATEGORY_KEYS[props.group.category] ?? "category.articles");
  /** Dropping on the head puts things at the category's top level. */
  const dropInto = () => {
    const hint = dropHint();
    return hint?.kind === "into" && hint.folder === null && hint.category === props.group.category
      ? "into"
      : undefined;
  };
  return (
    <li class="category-group" data-category={props.group.category} data-bare={props.bare ? "" : undefined}>
      <Show when={!props.bare}>
        <div
          class="sidebar-section category-head"
          data-drop-category={props.group.category}
          data-drop={dropInto()}
        >
          <button
            type="button"
            class="twisty"
            aria-expanded={open()}
            aria-label={
              open() ? t("category.collapse", { name: label() }) : t("category.expand", { name: label() })
            }
            onClick={() => toggleCategoryGroup(props.group.key)}
          >
            <Icon name="chevron" size={12} />
          </button>
          {/* Phones (no tabs): the name opens the category; the arrow folds it. */}
          <button
            type="button"
            class="group-link"
            classList={{ active: !!props.current }}
            aria-current={props.current ? "page" : undefined}
            aria-expanded={isPhone() ? undefined : open()}
            onClick={() => {
              if (!isPhone()) return toggleCategoryGroup(props.group.key);
              setDrawerOpen(false);
              navigate(props.ctx.hidden ? "/hidden" : tabPath(props.group.category));
            }}
          >
            <Icon name={CATEGORY_ICONS[props.group.category] ?? "article"} size={14} />
            <span class="group-label">{label()}</span>
            <Count n={props.group.tree.unread} />
          </button>
        </div>
      </Show>
      <Show when={rows.shown()}>
        <ul ref={rows.ref} class="tree">
          <ByKey each={props.group.tree.folders} by={(n) => n.folder.id}>
            {(node) => <FolderItem node={node()} ctx={props.ctx} order={props.order} />}
          </ByKey>
          <Subscriptions
            subs={props.group.tree.subscriptions}
            scope={props.group.key}
            ctx={props.ctx}
            order={props.order}
          />
        </ul>
      </Show>
    </li>
  );
}

export function Sidebar(props: { state: ReaderState }) {
  const qc = useQueryClient();
  const navigate = useNavigate();
  const location = useLocation();
  const library = useLibrary();
  const full = useFullLibrary();
  /**
   * The tab the sidebar lists for. Phones have no tabs (the drawer is how
   * people move around): it always lists everything, with the hidden feeds
   * at the end while they are unlocked (hiddenGroups).
   */
  const listTab = () => (isPhone() ? "all" : props.state.tab());
  const inHidden = () => listTab() === "hidden";
  /** What this tab lists from: the hidden feeds in the Hidden tab, else the rest. */
  const source = createMemo<Library | undefined>(() => {
    if (!inHidden()) return library.data;
    return full.data && hiddenUnlocked() ? hiddenLibrary(full.data) : undefined;
  });
  // Only a different feed or folder counts: the tree isn't rebuilt for
  // every route change (entries open with `?entry=`, other lists).
  const active = createMemo(
    () => {
      const m = location.pathname.match(/^(?:\/hidden)?\/(feed|folder)\/(\d+)/);
      return {
        feed: m?.[1] === "feed" ? Number(m[2]) : undefined,
        folder: m?.[1] === "folder" ? Number(m[2]) : undefined,
      };
    },
    undefined,
    { equals: (a, b) => a.feed === b.feed && a.folder === b.folder },
  );
  /** The groups this tab shows: every shown category on All, its own on a category tab. */
  const groups = createMemo<Group[] | undefined>(() => {
    const lib = source();
    if (!lib) return undefined;
    const tab = listTab();
    const categories = typeof tab === "number" ? [tab] : visibleCategories();
    const hideRead = hideReadFeeds();
    // What is open stays even with hide-read on (and matters only then).
    const keep: { feed?: number | undefined; folder?: number | undefined } = hideRead ? active() : {};
    const out = categories.map((category) => ({
      category,
      key: groupKey(category, inHidden()),
      tree: buildTree(categoryLibrary(lib, category), {
        sort: subscriptionSort(),
        hideRead,
        keepFeedId: keep.feed,
        keepFolderId: keep.folder,
      }),
    }));
    // The Hidden tab lists only the categories that hold something.
    return inHidden() ? out.filter((g) => g.tree.folders.length + g.tree.subscriptions.length > 0) : out;
  });
  /** A category tab lists only its own category: no group header to repeat the tab's name. */
  const bare = () => typeof listTab() === "number";
  const order = createMemo(() => visibleRows(groups() ?? [], bare()));
  /** Phones: the hidden feeds' categories that hold something, while unlocked. */
  const hiddenSource = createMemo(() =>
    isPhone() && hiddenUnlocked() && full.data ? hiddenLibrary(full.data) : undefined,
  );
  const hiddenGroups = createMemo<Group[]>(() => {
    const lib = hiddenSource();
    if (!lib) return [];
    return visibleCategories()
      .map((category) => ({
        category,
        key: groupKey(category, true),
        tree: buildTree(categoryLibrary(lib, category), { sort: subscriptionSort(), hideRead: false }),
      }))
      .filter((g) => g.tree.folders.length + g.tree.subscriptions.length > 0);
  });
  const hiddenOrder = createMemo(() => visibleRows(hiddenGroups(), false));
  // The selection holds only rows this tab lists: switching tabs or
  // deleting a row doesn't leave invisible rows in a drag or a bulk action.
  createEffect(() => {
    const listed = new Set(allRows(groups() ?? []));
    pruneSelection((key) => listed.has(key));
  });
  const ctx: MenuContext = {
    qc,
    library: source,
    get hidden() {
      return inHidden();
    },
    // A removed feed or folder that was open: back to the tab it was in.
    leave: (path) => {
      if (location.pathname === path) navigate(inHidden() ? "/hidden" : tabPath(currentTab()));
    },
  };
  const hiddenCtx: MenuContext = {
    qc,
    library: hiddenSource,
    hidden: true,
    leave: (path) => {
      if (location.pathname === path) navigate("/hidden");
    },
  };
  const shownFolders = createMemo(() =>
    (groups() ?? []).flatMap((g) => categoryLibrary(source() ?? emptyLibrary, g.category).folders),
  );
  const anyOpen = createMemo(() => shownFolders().some((f) => !collapsed().has(f.id)));
  const empty = () =>
    !inHidden() &&
    (library.data?.subscriptions.length ?? 0) === 0 &&
    (library.data?.folders.length ?? 0) === 0;

  // Drag and drop (dnd.ts has the rules). The browser's own drag: Escape
  // cancels it and ends it with dragend.
  let checked: { drop: Drop; ok: boolean } | undefined;
  let leaveTimer: ReturnType<typeof setTimeout> | undefined;
  let openTimer: ReturnType<typeof setTimeout> | undefined;
  let openKey: string | undefined;
  /** Opens a closed folder or category group held over for a moment. */
  const openLater = (drop: Drop | undefined) => {
    const key =
      drop?.kind !== "into"
        ? undefined
        : drop.folder != null
          ? `f${drop.folder}`
          : drop.category !== undefined
            ? groupKey(drop.category, inHidden())
            : undefined;
    if (key === openKey) return;
    clearTimeout(openTimer);
    openKey = key;
    if (key) {
      openTimer = setTimeout(
        () => (key.startsWith("f") ? expandFolder(Number(key.slice(1))) : expandCategoryGroup(key)),
        600,
      );
    }
  };
  const endDrag = () => {
    clearTimeout(leaveTimer);
    openLater(undefined);
    checked = undefined;
    setDragging([]);
    setDropHint(undefined);
  };
  /** The drop the pointer at `y` over `el` means, if it is allowed. */
  const dropOver = (el: Element | null, y: number): Drop | undefined => {
    const lib = source();
    const items = dragging();
    if (!lib || !el) return undefined;
    let drop: Drop | undefined;
    const row = el.closest<HTMLElement>("[data-row]");
    const head = el.closest<HTMLElement>("[data-drop-category]");
    if (row?.dataset.row) {
      const r = row.getBoundingClientRect();
      const manual = subscriptionSort() === "manual";
      drop = dropAt(lib, items, row.dataset.row as RowKey, y - r.top, r.height, manual);
    } else if (head) drop = { kind: "into", folder: null, category: Number(head.dataset.dropCategory) };
    else if (el.closest("[data-drop-root]")) drop = { kind: "into", folder: null };
    if (!drop) return undefined;
    // dragover comes many times a second: check each place once.
    if (!checked || !sameDrop(checked.drop, drop)) {
      checked = { drop, ok: planDrop(lib, items, drop, { keepHidden: inHidden() }).ok };
    }
    return checked.ok ? drop : undefined;
  };
  const rootMark = () => {
    const hint = dropHint();
    return hint?.kind === "into" && hint.folder === null && hint.category === undefined ? "into" : undefined;
  };
  return (
    <nav
      class="sidebar"
      aria-label={t("nav.label")}
      onKeyDown={(e) => {
        if (e.key === "Escape" && selection().size > 0) {
          clearSelection();
          e.stopPropagation();
        } else if (e.key === "Escape" && isPhone() && drawerOpen() && !composing(e)) {
          // The phone's drawer closes (and the open entry stays open).
          e.preventDefault();
          setDrawerOpen(false);
        }
      }}
      onDragStart={(e) => {
        const row = e.target instanceof Element ? e.target.closest<HTMLElement>("[data-row]") : null;
        const lib = source();
        if (!row?.draggable || !row.dataset.row || !lib || !e.dataTransfer) return;
        const items = dragItems(row.dataset.row as RowKey, selection(), order());
        e.dataTransfer.effectAllowed = "move";
        // WebKit (the macOS app) only starts a drag that carries some data.
        e.dataTransfer.setData("text/plain", dragText(lib, items));
        checked = undefined;
        setDragging(items);
      }}
      onDragOver={(e) => {
        // Not one of ours (a file, a link from elsewhere): the browser's.
        if (dragging().length === 0) return;
        clearTimeout(leaveTimer);
        const drop = dropOver(e.target instanceof Element ? e.target : null, e.clientY);
        setDropHint(drop);
        openLater(drop);
        if (!drop) return;
        e.preventDefault();
        if (e.dataTransfer) e.dataTransfer.dropEffect = "move";
      }}
      onDragLeave={() => {
        // Also fired going from one row to the next; that one's dragover cancels this.
        if (dragging().length === 0) return;
        clearTimeout(leaveTimer);
        leaveTimer = setTimeout(() => {
          setDropHint(undefined);
          openLater(undefined);
        }, 80);
      }}
      onDrop={(e) => {
        const items = dragging();
        const drop = dropHint();
        const lib = source();
        if (items.length === 0) return;
        e.preventDefault();
        endDrag();
        // In the Hidden tab what moves stays hidden (dnd.ts).
        const plan = drop && lib ? planDrop(lib, items, drop, { keepHidden: inHidden() }) : undefined;
        if (!drop || !plan?.ok) return;
        clearSelection();
        if (drop.kind === "into" && drop.folder != null) expandFolder(drop.folder);
        else if (drop.kind === "into" && drop.category !== undefined) {
          expandCategoryGroup(groupKey(drop.category, inHidden()));
        }
        // Into another category: say so, with Undo (the moves back, from
        // the library as it was).
        const category = movedToCategory(plan.moves);
        const undo = category === undefined || !lib ? undefined : invertMoves(lib, plan.moves);
        void saveMoves(qc, plan.moves).then((ok) => {
          if (!ok || category === undefined || !undo) return;
          offerUndo(
            t("library.moved_to_category", { category: t(CATEGORY_KEYS[category] ?? "category.articles") }),
            () => saveMoves(qc, undo),
          );
        });
      }}
      onDragEnd={endDrag}
    >
      <div class="sidebar-tools cells">
        <button
          type="button"
          class="cell primary"
          aria-label={t("feed.add")}
          title={t("feed.add")}
          onClick={() => setAddFeedOpen(true)}
        >
          <Icon name="plus" />
        </button>
        <button
          type="button"
          class="cell"
          aria-label={t("command.palette")}
          title={`${t("command.palette")} (${displayKeys("mod+k")})`}
          onClick={() => {
            setDrawerOpen(false);
            setPaletteOpen(true);
          }}
        >
          <Icon name="search" />
        </button>
        <A
          href="/settings"
          class="cell"
          aria-label={t("nav.settings")}
          title={t("nav.settings")}
          onClick={() => setDrawerOpen(false)}
        >
          <Icon name="settings" />
        </A>
        <button
          type="button"
          class="cell"
          aria-label={sidebarSide() === "right" ? t("layout.sidebar_left") : t("layout.sidebar_right")}
          title={sidebarSide() === "right" ? t("layout.sidebar_left") : t("layout.sidebar_right")}
          onClick={() => setSidebarSide(sidebarSide() === "right" ? "left" : "right")}
        >
          <Icon name={sidebarSide() === "right" ? "panel-left" : "panel-right"} />
        </button>
        {/* Phones: the subscriptions' options here, in thumb reach, instead
            of the section's buttons up in the list (hidden there). */}
        <Show when={isPhone()}>
          <button
            type="button"
            class="cell"
            aria-label={t("library.options")}
            aria-haspopup="menu"
            onClick={(e) =>
              openMenu(sidebarOptionsMenu(ctx), e.currentTarget.getBoundingClientRect(), e.currentTarget)
            }
          >
            <Icon name="more" />
          </button>
        </Show>
      </div>
      <div class="sidebar-scroll">
        {/* The tab picks the category, these the collection (ADR 0021):
            All is every entry of the tab, Starred its starred ones. */}
        <NavLink href={tabPath(listTab())} icon="all" label={t("nav.all")} />
        <NavLink href={collectionPath(listTab(), "starred")} icon="star" label={t("nav.starred")} />
        <NavLink href={collectionPath(listTab(), "later")} icon="bookmark" label={t("nav.read_later")} />
        <NavLink href={collectionPath(listTab(), "history")} icon="history" label={t("nav.history")} />
        <NavLink
          href={collectionPath(listTab(), "highlights")}
          icon="highlight"
          label={t("nav.highlights")}
        />
        <div class="sidebar-section">
          <span>{inHidden() ? t("hidden.tab") : t("nav.subscriptions")}</span>
          <span class="section-tools">
            <button
              type="button"
              class="icon-button small"
              aria-label={anyOpen() ? t("library.collapse_all") : t("library.expand_all")}
              title={anyOpen() ? t("library.collapse_all") : t("library.expand_all")}
              disabled={shownFolders().length === 0}
              onClick={() =>
                anyOpen()
                  ? collapseAll(shownFolders().map((f) => f.id))
                  : expandAll((groups() ?? []).map((g) => g.key))
              }
            >
              <Icon name={anyOpen() ? "chevron-up" : "chevron-down"} size={14} />
            </button>
            <button
              type="button"
              class="icon-button small"
              aria-label={t("library.options")}
              aria-haspopup="menu"
              title={t("library.options")}
              onClick={(e) =>
                openMenu(sidebarOptionsMenu(ctx), e.currentTarget.getBoundingClientRect(), e.currentTarget)
              }
            >
              <Icon name="more" size={14} />
            </button>
            <button
              type="button"
              class="icon-button small"
              aria-label={t("folder.new")}
              title={t("folder.new")}
              onClick={() => setNewFolderOpen(true)}
            >
              <Icon name="folder" size={14} />
            </button>
          </span>
        </div>
        <Show when={groups()}>
          {(list) => (
            <>
              <ul class="tree category-groups">
                <ByKey each={list()} by={(g) => g.key}>
                  {(group) => (
                    <CategoryGroup
                      group={group()}
                      bare={bare()}
                      ctx={ctx}
                      order={order}
                      current={isPhone() && props.state.tab() === group().category}
                    />
                  )}
                </ByKey>
              </ul>
              <Show when={hiddenGroups().length > 0}>
                <div class="sidebar-section hidden-section">
                  <span>{t("hidden.tab")}</span>
                </div>
                <ul class="tree category-groups">
                  <ByKey each={hiddenGroups()} by={(g) => g.key}>
                    {(group) => (
                      <CategoryGroup
                        group={group()}
                        bare={false}
                        ctx={hiddenCtx}
                        order={hiddenOrder}
                        current={props.state.tab() === "hidden"}
                      />
                    )}
                  </ByKey>
                </ul>
              </Show>
              <Show when={dragging().length > 0}>
                <div class="root-drop" data-drop-root="" data-drop={rootMark()}>
                  {t("library.drop_top_level")}
                </div>
              </Show>
              <Show when={empty()}>
                <div class="empty-hint">
                  <p>{t("library.empty")}</p>
                  <button type="button" class="button primary" onClick={() => setAddFeedOpen(true)}>
                    {t("feed.add")}
                  </button>
                  <A href="/settings/library" class="button" onClick={() => setDrawerOpen(false)}>
                    {t("settings.opml_import")}
                  </A>
                </div>
              </Show>
              <Show when={inHidden() && list().length === 0}>
                <div class="empty-hint">
                  <p>{t("hidden.empty")}</p>
                </div>
              </Show>
            </>
          )}
        </Show>
        <Show when={library.isError}>
          <div class="empty-hint">
            <p class="form-error">{t("library.load_failed")}</p>
            <button type="button" class="button" onClick={() => void library.refetch()}>
              {t("action.retry")}
            </button>
          </div>
        </Show>
      </div>
      {/* Legacy's corner toolbar: rules, OPML, the keys and the theme a click away. */}
      <div class="sidebar-foot cells">
        <A
          href="/settings/rules"
          class="cell"
          aria-label={t("rules.title")}
          title={t("rules.title")}
          onClick={() => setDrawerOpen(false)}
        >
          <Icon name="sliders" size={18} />
        </A>
        {/* Hidden feeds: locked shows a closed lock (unlock asks the
            password, then opens the Hidden tab); unlocked an open one on
            the accent colour, which locks them again. Import and export
            stay in Settings › Library and the palette. */}
        <button
          type="button"
          class="cell hidden-lock"
          classList={{ unlocked: hiddenUnlocked() }}
          aria-pressed={hiddenUnlocked()}
          aria-label={hiddenUnlocked() ? t("hidden.lock") : t("hidden.unlock_title")}
          title={hiddenUnlocked() ? t("hidden.lock") : t("hidden.unlock_title")}
          onClick={() => {
            if (!hiddenUnlocked()) {
              setDrawerOpen(false);
              setUnlockDialog({ go: true });
              return;
            }
            if (inHidden()) navigate("/");
            void lockHidden();
          }}
        >
          <Icon name={hiddenUnlocked() ? "unlock" : "lock"} size={18} />
        </button>
        <button
          type="button"
          class="cell help-cell"
          aria-label={t("command.help")}
          title={`${t("command.help")} (?)`}
          onClick={() => {
            setDrawerOpen(false);
            setHelpOpen(true);
          }}
        >
          <Icon name="keyboard" size={18} />
        </button>
        <button
          type="button"
          class="cell"
          aria-label={t("command.toggle_theme")}
          title={t("command.toggle_theme")}
          onClick={toggleTheme}
        >
          <Icon name={isDark() ? "sun" : "moon"} size={18} />
        </button>
      </div>
      <Show when={selection().size > 0}>
        <div class="selection-bar cells">
          <span class="cell selection-count" role="status">
            {t("library.selected", { n: selection().size })}
          </span>
          <button
            type="button"
            class="cell"
            aria-haspopup="menu"
            onClick={(e) =>
              openMenu(selectionMenu(ctx), e.currentTarget.getBoundingClientRect(), e.currentTarget)
            }
          >
            {t("library.actions")}
          </button>
          <button
            type="button"
            class="cell"
            aria-label={t("library.clear_selection")}
            onClick={() => clearSelection()}
          >
            <Icon name="x" size={16} />
          </button>
        </div>
      </Show>
    </nav>
  );
}

const emptyLibrary: Library = { folders: [], subscriptions: [] };
