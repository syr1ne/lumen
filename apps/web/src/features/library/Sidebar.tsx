import { A, useLocation, useNavigate } from "@solidjs/router";
import { useQueryClient } from "@tanstack/solid-query";
import { createMemo, createSignal, For, type JSX, Show } from "solid-js";
import { api, type Folder, type Subscription, unwrap } from "../../api/client";
import { keys, useLibrary, useSmartCounts, useSmartFolders } from "../../api/queries";
import { Icon, type IconName } from "../../components/Icon";
import { type MenuSpec, menuTrigger, openMenu } from "../../components/Menu";
import { toastError } from "../../components/Toasts";
import { t } from "../../i18n";
import { isDark, setSidebarSide, showUnreadCounts, sidebarSide, toggleTheme } from "../../lib/prefs";
import { displayKeys } from "../../lib/shortcuts";
import {
  setAddFeedOpen,
  setDrawerOpen,
  setEditing,
  setHelpOpen,
  setListDialog,
  setNewFolderOpen,
  setPaletteOpen,
  setSmartDialog,
} from "../layout/ui";
import { imageSrc } from "../media/media";
import {
  feedMenu,
  folderMenu,
  listMenu,
  type MenuContext,
  selectionMenu,
  sidebarOptionsMenu,
  smartFolderMenu,
} from "./menus";
import {
  clearSelection,
  closedSections,
  collapseAll,
  collapsed,
  expandAll,
  groupSites,
  hideReadFeeds,
  openGroups,
  type RowKey,
  renaming,
  selection,
  selectRange,
  setRenaming,
  subscriptionSort,
  toggleFolder,
  toggleGroup,
  toggleSection,
  toggleSelected,
} from "./sidebarState";
import { buildTree, type FolderNode, groupBySite, isSiteGroup, type SiteGroup } from "./tree";

function Count(props: { n: number; atLeast?: boolean }) {
  return (
    <Show when={props.n > 0 && showUnreadCounts()}>
      <span class="count">
        {props.n > 999 ? "999+" : props.n}
        {props.atLeast ? "+" : ""}
      </span>
    </Show>
  );
}

/** A feed's icon through the image-proxy preference; the RSS glyph when it has none or it fails. */
export function Favicon(props: { src: string | null | undefined }) {
  const [failed, setFailed] = createSignal<string>();
  const src = () => (props.src && props.src !== failed() ? props.src : undefined);
  return (
    <Show when={src()} fallback={<Icon name="rss" size={16} />}>
      {(url) => (
        <img
          class="favicon"
          src={imageSrc(url())}
          alt=""
          loading="lazy"
          referrerpolicy="no-referrer"
          onError={() => setFailed(url())}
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
  const finish = async (input: HTMLInputElement, save: boolean) => {
    if (done) return;
    done = true;
    const name = input.value.trim();
    if (save && name !== props.value) await props.onSave(name).catch(toastError);
    setRenaming(undefined);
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
        if (e.key === "Enter") void finish(e.currentTarget, true);
        else if (e.key === "Escape") void finish(e.currentTarget, false);
      }}
      onBlur={(e) => void finish(e.currentTarget, true)}
    />
  );
}

/** A sidebar row with an edit button and a context menu (smart folders, lists). */
function EditableLink(props: {
  href: string;
  icon: IconName;
  label: string;
  count: number;
  atLeast?: boolean;
  editLabel: string;
  onEdit: () => void;
  menu: () => MenuSpec;
}) {
  return (
    <div class="tree-row" ref={(el) => menuTrigger(el, () => props.menu())}>
      <A href={props.href} class="nav-item" activeClass="active" onClick={() => setDrawerOpen(false)}>
        <Icon name={props.icon} size={16} />
        <span class="nav-label">{props.label}</span>
        <Count n={props.count} atLeast={props.atLeast ?? false} />
      </A>
      <button type="button" class="row-action" aria-label={props.editLabel} onClick={() => props.onEdit()}>
        <Icon name="edit" size={14} />
      </button>
    </div>
  );
}

/** A section's name, which opens and closes it (remembered on the account). */
function SectionToggle(props: { name: string; label: string }) {
  const open = () => !closedSections().has(props.name);
  return (
    <button
      type="button"
      class="section-toggle"
      aria-expanded={open()}
      onClick={() => toggleSection(props.name)}
    >
      <Icon name="chevron" size={12} />
      <span>{props.label}</span>
    </button>
  );
}

function NavLink(props: { href: string; icon: IconName; label: string; count?: number; end?: boolean }) {
  return (
    <A
      href={props.href}
      end={props.end ?? false}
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

/** Plain click navigates; ⌘/Ctrl-click and Shift-click select instead. */
function selectOnClick(e: MouseEvent, key: RowKey, order: () => RowKey[]): boolean {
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
  clearSelection();
  setDrawerOpen(false);
  return false;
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
      data-selected={selection().has(key()) ? "" : undefined}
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
        href={`/feed/${props.sub.feed_id}`}
        class="nav-item feed"
        activeClass="active"
        hidden={renaming() === key()}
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

/** "3 feeds from example.com": a closed group of feeds from one website. */
function SiteGroupItem(props: RowProps & { group: SiteGroup }) {
  const open = () => openGroups().has(props.group.key);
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
          <Icon name="chevron" size={14} />
        </button>
        <button type="button" class="nav-item group-label" onClick={() => toggleGroup(props.group.key)}>
          <Favicon src={props.group.subscriptions.find((s) => s.image)?.image} />
          <span class="nav-label">
            {t("library.site_group", { n: props.group.subscriptions.length, host: props.group.host })}
          </span>
          <Count n={props.group.unread} />
        </button>
      </div>
      <Show when={open()}>
        <ul class="tree">
          <For each={props.group.subscriptions}>
            {(sub) => (
              <li>
                <FeedItem sub={sub} ctx={props.ctx} order={props.order} />
              </li>
            )}
          </For>
        </ul>
      </Show>
    </li>
  );
}

/** A folder's feeds, grouped by website when asked. */
function Subscriptions(props: RowProps & { subs: Subscription[]; scope: string }) {
  const rows = () => (groupSites() ? groupBySite(props.subs, props.scope) : props.subs);
  return (
    <For each={rows()}>
      {(row) =>
        isSiteGroup(row) ? (
          <SiteGroupItem group={row} ctx={props.ctx} order={props.order} />
        ) : (
          <li>
            <FeedItem sub={row} ctx={props.ctx} order={props.order} />
          </li>
        )
      }
    </For>
  );
}

function FolderIcon(props: { folder: Folder }) {
  return (
    <span class="folder-icon" data-color={props.folder.color ?? undefined}>
      <Show when={props.folder.icon} fallback={<Icon name="folder" size={16} />}>
        {(icon) => <span class="folder-emoji">{icon()}</span>}
      </Show>
    </span>
  );
}

function FolderItem(props: RowProps & { node: FolderNode }): JSX.Element {
  const open = () => !collapsed().has(props.node.folder.id);
  const key = (): RowKey => `f${props.node.folder.id}`;
  return (
    <li>
      <div
        class="tree-row"
        data-selected={selection().has(key()) ? "" : undefined}
        ref={(el) =>
          menuTrigger(el, () => rowMenu(props.ctx, key(), () => folderMenu(props.ctx, props.node.folder)))
        }
      >
        <button
          type="button"
          class="twisty"
          aria-expanded={open()}
          aria-label={open() ? t("folder.collapse") : t("folder.expand")}
          onClick={() => toggleFolder(props.node.folder.id)}
        >
          <Icon name="chevron" size={14} />
        </button>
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
          href={`/folder/${props.node.folder.id}`}
          class="nav-item folder"
          activeClass="active"
          hidden={renaming() === key()}
          onClick={(e) => selectOnClick(e, key(), props.order)}
          onDblClick={(e) => {
            e.preventDefault();
            setRenaming(key());
          }}
        >
          <FolderIcon folder={props.node.folder} />
          <span class="nav-label">{props.node.folder.name}</span>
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
      <Show when={open()}>
        <ul class="tree">
          <For each={props.node.children}>
            {(child) => <FolderItem node={child} ctx={props.ctx} order={props.order} />}
          </For>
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

/** Visible rows top to bottom (open folders, open site groups), for range selection. */
function visibleRows(folders: FolderNode[], subs: Subscription[]): RowKey[] {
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
  walk(folders);
  addSubs(subs, "top");
  return out;
}

export function Sidebar() {
  const qc = useQueryClient();
  const navigate = useNavigate();
  const location = useLocation();
  const library = useLibrary();
  const smartFolders = useSmartFolders();
  const smartCounts = useSmartCounts();
  const active = createMemo(() => {
    const m = location.pathname.match(/^\/(feed|folder)\/(\d+)/);
    return {
      feed: m?.[1] === "feed" ? Number(m[2]) : undefined,
      folder: m?.[1] === "folder" ? Number(m[2]) : undefined,
    };
  });
  const tree = createMemo(() =>
    library.data
      ? buildTree(library.data, {
          sort: subscriptionSort(),
          hideRead: hideReadFeeds(),
          keepFeedId: active().feed,
          keepFolderId: active().folder,
        })
      : undefined,
  );
  const order = createMemo(() => {
    const tr = tree();
    return tr ? visibleRows(tr.folders, tr.subscriptions) : [];
  });
  const ctx: MenuContext = {
    qc,
    library: () => library.data,
    leave: (path) => {
      if (location.pathname === path) navigate("/");
    },
  };
  const anyOpen = () => (library.data?.folders ?? []).some((f) => !collapsed().has(f.id));
  return (
    <nav
      class="sidebar"
      aria-label={t("nav.label")}
      onKeyDown={(e) => {
        if (e.key === "Escape" && selection().size > 0) {
          clearSelection();
          e.stopPropagation();
        }
      }}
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
      </div>
      <div class="sidebar-scroll">
        <NavLink href="/" end icon="all" label={t("nav.all")} count={tree()?.unread ?? 0} />
        <NavLink href="/starred" icon="star" label={t("nav.starred")} />
        <NavLink href="/later" icon="bookmark" label={t("nav.read_later")} />
        <NavLink href="/history" icon="history" label={t("nav.history")} />
        <NavLink href="/highlights" icon="highlight" label={t("nav.highlights")} />
        <div class="sidebar-section">
          <SectionToggle name="smart" label={t("nav.smart_folders")} />
          <button
            type="button"
            class="icon-button small"
            aria-label={t("smart.new")}
            onClick={() => setSmartDialog("new")}
          >
            <Icon name="plus" size={14} />
          </button>
        </div>
        <For each={closedSections().has("smart") ? [] : (smartFolders.data ?? [])}>
          {(f) => {
            const count = () => smartCounts.data?.find((c) => c.id === f.id);
            return (
              <EditableLink
                href={`/smart/${f.id}`}
                icon="search"
                label={f.name}
                count={count()?.unread_count ?? 0}
                atLeast={count()?.exact === false}
                editLabel={t("smart.edit_named", { name: f.name })}
                onEdit={() => setSmartDialog(f.id)}
                menu={() => smartFolderMenu(ctx, f)}
              />
            );
          }}
        </For>
        <div class="sidebar-section">
          <SectionToggle name="lists" label={t("nav.lists")} />
          <button
            type="button"
            class="icon-button small"
            aria-label={t("list.new")}
            onClick={() => setListDialog("new")}
          >
            <Icon name="plus" size={14} />
          </button>
        </div>
        <For each={closedSections().has("lists") ? [] : (library.data?.lists ?? [])}>
          {(l) => (
            <EditableLink
              href={`/list/${l.id}`}
              icon={l.is_public ? "share" : "all"}
              label={l.title}
              count={l.unread_count}
              editLabel={t("list.edit_named", { name: l.title })}
              onEdit={() => setListDialog(l.id)}
              menu={() => listMenu(ctx, l)}
            />
          )}
        </For>
        <div class="sidebar-section">
          <span>{t("nav.subscriptions")}</span>
          <span class="section-tools">
            <Show when={(library.data?.folders.length ?? 0) > 0}>
              <button
                type="button"
                class="icon-button small"
                aria-label={anyOpen() ? t("library.collapse_all") : t("library.expand_all")}
                title={anyOpen() ? t("library.collapse_all") : t("library.expand_all")}
                onClick={() =>
                  anyOpen() ? collapseAll((library.data?.folders ?? []).map((f) => f.id)) : expandAll()
                }
              >
                <Icon name={anyOpen() ? "chevron-up" : "chevron-down"} size={14} />
              </button>
            </Show>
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
        <Show when={tree()}>
          {(tr) => (
            <>
              <ul class="tree">
                <For each={tr().folders}>{(node) => <FolderItem node={node} ctx={ctx} order={order} />}</For>
                <Subscriptions subs={tr().subscriptions} scope="top" ctx={ctx} order={order} />
              </ul>
              <Show
                when={
                  (library.data?.subscriptions.length ?? 0) === 0 && (library.data?.folders.length ?? 0) === 0
                }
              >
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
        <A
          href="/settings/library"
          class="cell"
          aria-label={t("settings.opml")}
          title={t("settings.opml")}
          onClick={() => setDrawerOpen(false)}
        >
          <Icon name="download" size={18} />
        </A>
        <button
          type="button"
          class="cell"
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
        <div class="selection-bar cells" role="status">
          <span class="cell selection-count">{t("library.selected", { n: selection().size })}</span>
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
            onClick={clearSelection}
          >
            <Icon name="x" size={16} />
          </button>
        </div>
      </Show>
    </nav>
  );
}
