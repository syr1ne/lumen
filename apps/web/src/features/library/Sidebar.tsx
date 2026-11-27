import { A, useLocation } from "@solidjs/router";
import { createMemo, createSignal, For, type JSX, Show } from "solid-js";
import type { Subscription } from "../../api/client";
import { Icon, type IconName } from "../../components/Icon";
import { t } from "../../i18n";
import { readPref, writePref } from "../../lib/storage";
import { useLibrary, VIEW_KEYS } from "../layout/state";
import { setAddFeedOpen, setDrawerOpen, setEditing, setNewFolderOpen } from "../layout/ui";
import { buildTree, type FolderNode } from "./tree";

const saved = readPref("collapsedFolders");
const [collapsed, setCollapsed] = createSignal<Set<number>>(
  new Set(Array.isArray(saved) ? saved.filter((n): n is number => typeof n === "number") : []),
);
function toggleFolder(id: number) {
  const next = new Set(collapsed());
  if (next.has(id)) next.delete(id);
  else next.add(id);
  setCollapsed(next);
  writePref("collapsedFolders", [...next]);
}

function Count(props: { n: number }) {
  return (
    <Show when={props.n > 0}>
      <span class="count">{props.n > 999 ? "999+" : props.n}</span>
    </Show>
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

const VIEW_ICONS: IconName[] = ["article", "social", "image", "video", "audio", "bell"];

export function Sidebar() {
  const library = useLibrary();
  const viewUnread = createMemo(() => {
    const counts = [0, 0, 0, 0, 0, 0];
    for (const s of library.data?.subscriptions ?? [])
      counts[s.view_type] = (counts[s.view_type] ?? 0) + s.unread_count;
    return counts;
  });
  const tree = createMemo(() => (library.data ? buildTree(library.data) : undefined));
  const location = useLocation();
  return (
    <nav class="sidebar" aria-label={t("nav.label")}>
      <div class="sidebar-head">
        <span class="brand">Lumen</span>
        <button
          type="button"
          class="icon-button"
          aria-label={t("feed.add")}
          onClick={() => setAddFeedOpen(true)}
        >
          <Icon name="plus" />
        </button>
      </div>
      <div class="sidebar-scroll">
        <NavLink href="/" end icon="all" label={t("nav.all")} count={tree()?.unread ?? 0} />
        <NavLink href="/starred" icon="star" label={t("nav.starred")} />
        <NavLink href="/later" icon="bookmark" label={t("nav.read_later")} />
        <div class="sidebar-section">
          <span>{t("nav.views")}</span>
        </div>
        <For each={VIEW_ICONS}>
          {(icon, view) => (
            <NavLink
              href={`/view/${view()}`}
              icon={icon}
              label={t(VIEW_KEYS[view()] ?? "view.articles")}
              count={viewUnread()[view()] ?? 0}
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
      <div class="sidebar-foot">
        <A
          href="/settings"
          class="nav-item"
          classList={{ active: location.pathname.startsWith("/settings") }}
          onClick={() => setDrawerOpen(false)}
        >
          <Icon name="settings" />
          <span class="nav-label">{t("nav.settings")}</span>
        </A>
      </div>
    </nav>
  );
}
