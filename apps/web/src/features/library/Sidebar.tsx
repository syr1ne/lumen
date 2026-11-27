import { A } from "@solidjs/router";
import { createMemo, createSignal, For, type JSX, Show } from "solid-js";
import type { Subscription } from "../../api/client";
import { useLibrary, useSmartCounts, useSmartFolders } from "../../api/queries";
import { Icon, type IconName } from "../../components/Icon";
import { t } from "../../i18n";
import { setSidebarSide, sidebarSide } from "../../lib/prefs";
import { displayKeys } from "../../lib/shortcuts";
import { readPref, writePref } from "../../lib/storage";
import {
  setAddFeedOpen,
  setDrawerOpen,
  setEditing,
  setListDialog,
  setNewFolderOpen,
  setPaletteOpen,
  setSmartDialog,
} from "../layout/ui";
import { buildTree, type FolderNode } from "./tree";

const saved = readPref("collapsedFolders");
const [collapsed, setCollapsed] = createSignal<Set<number>>(
  new Set(Array.isArray(saved) ? saved.filter((n): n is number => typeof n === "number") : []),
);

/** Folders shown closed in the sidebar (per device). */
export { collapsed };
export function toggleFolder(id: number) {
  const next = new Set(collapsed());
  if (next.has(id)) next.delete(id);
  else next.add(id);
  setCollapsed(next);
  writePref("collapsedFolders", [...next]);
}
/** Collapses (or expands) every folder at once. */
export function setAllCollapsed(ids: readonly number[], closed: boolean) {
  const next = closed ? new Set(ids) : new Set<number>();
  setCollapsed(next);
  writePref("collapsedFolders", [...next]);
}

function Count(props: { n: number; atLeast?: boolean }) {
  return (
    <Show when={props.n > 0}>
      <span class="count">
        {props.n > 999 ? "999+" : props.n}
        {props.atLeast ? "+" : ""}
      </span>
    </Show>
  );
}

/** A sidebar row with an edit button (smart folders, lists). */
function EditableLink(props: {
  href: string;
  icon: IconName;
  label: string;
  count: number;
  atLeast?: boolean;
  editLabel: string;
  onEdit: () => void;
}) {
  return (
    <div class="tree-row">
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

function FeedItem(props: { sub: Subscription }) {
  return (
    <div class="tree-row">
      <A
        href={`/feed/${props.sub.feed_id}`}
        class="nav-item feed"
        activeClass="active"
        title={props.sub.last_error ? t("feed.error", { error: props.sub.last_error }) : props.sub.title}
        onClick={() => setDrawerOpen(false)}
      >
        <Show when={props.sub.image} fallback={<Icon name="rss" size={16} />}>
          <img
            class="favicon"
            src={props.sub.image ?? ""}
            alt=""
            loading="lazy"
            referrerpolicy="no-referrer"
          />
        </Show>
        <span class="nav-label">{props.sub.title}</span>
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

function FolderItem(props: { node: FolderNode }): JSX.Element {
  const open = () => !collapsed().has(props.node.folder.id);
  return (
    <li>
      <div class="tree-row">
        <button
          type="button"
          class="twisty"
          aria-expanded={open()}
          aria-label={open() ? t("folder.collapse") : t("folder.expand")}
          onClick={() => toggleFolder(props.node.folder.id)}
        >
          <Icon name="chevron" size={14} />
        </button>
        <A
          href={`/folder/${props.node.folder.id}`}
          class="nav-item folder"
          activeClass="active"
          onClick={() => setDrawerOpen(false)}
        >
          <Icon name="folder" size={16} />
          <span class="nav-label">{props.node.folder.name}</span>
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
          <For each={props.node.children}>{(child) => <FolderItem node={child} />}</For>
          <For each={props.node.subscriptions}>
            {(sub) => (
              <li>
                <FeedItem sub={sub} />
              </li>
            )}
          </For>
        </ul>
      </Show>
    </li>
  );
}

export function Sidebar() {
  const library = useLibrary();
  const smartFolders = useSmartFolders();
  const smartCounts = useSmartCounts();
  const tree = createMemo(() => (library.data ? buildTree(library.data) : undefined));
  return (
    <nav class="sidebar" aria-label={t("nav.label")}>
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
        <div class="sidebar-section">
          <span>{t("nav.smart_folders")}</span>
          <button
            type="button"
            class="icon-button small"
            aria-label={t("smart.new")}
            onClick={() => setSmartDialog("new")}
          >
            <Icon name="plus" size={14} />
          </button>
        </div>
        <For each={smartFolders.data ?? []}>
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
              />
            );
          }}
        </For>
        <div class="sidebar-section">
          <span>{t("nav.lists")}</span>
          <button
            type="button"
            class="icon-button small"
            aria-label={t("list.new")}
            onClick={() => setListDialog("new")}
          >
            <Icon name="plus" size={14} />
          </button>
        </div>
        <For each={library.data?.lists ?? []}>
          {(l) => (
            <EditableLink
              href={`/list/${l.id}`}
              icon={l.is_public ? "share" : "all"}
              label={l.title}
              count={l.unread_count}
              editLabel={t("list.edit_named", { name: l.title })}
              onEdit={() => setListDialog(l.id)}
            />
          )}
        </For>
        <div class="sidebar-section">
          <span>{t("nav.subscriptions")}</span>
          <button
            type="button"
            class="icon-button small"
            aria-label={t("folder.new")}
            onClick={() => setNewFolderOpen(true)}
          >
            <Icon name="folder" size={14} />
          </button>
        </div>
        <Show when={tree()}>
          {(tr) => (
            <>
              <ul class="tree">
                <For each={tr().folders}>{(node) => <FolderItem node={node} />}</For>
                <For each={tr().subscriptions}>
                  {(sub) => (
                    <li>
                      <FeedItem sub={sub} />
                    </li>
                  )}
                </For>
              </ul>
              <Show when={tr().folders.length === 0 && tr().subscriptions.length === 0}>
                <div class="empty-hint">
                  <p>{t("library.empty")}</p>
                  <button type="button" class="button primary" onClick={() => setAddFeedOpen(true)}>
                    {t("feed.add")}
                  </button>
                </div>
              </Show>
            </>
          )}
        </Show>
      </div>
    </nav>
  );
}
