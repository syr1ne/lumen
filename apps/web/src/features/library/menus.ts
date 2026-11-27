// What the sidebar's context menus offer (legacy overlays.rs): one feed, one
// folder, a smart folder, a list, several selected rows, and the
// subscriptions section's own options.

import type { QueryClient } from "@tanstack/solid-query";
import {
  api,
  type Folder,
  type Library,
  type List,
  type SmartFolder,
  type Subscription,
  unwrap,
} from "../../api/client";
import { keys, type markRead } from "../../api/queries";
import { confirmAction } from "../../components/Confirm";
import type { MenuEntry, MenuSpec } from "../../components/Menu";
import { toast, toastError } from "../../components/Toasts";
import { t } from "../../i18n";
import { safeUrl } from "../../lib/html";
import { setShowUnreadCounts, showUnreadCounts } from "../../lib/prefs";
import { downloadOpml } from "../discover/download";
import {
  setEditing,
  setFeedManagerOpen,
  setListDialog,
  setMoveTarget,
  setNewFolderOpen,
  setNewFolderParent,
  setSmartDialog,
} from "../layout/ui";
import { markScopeRead } from "../timeline/actions";
import {
  bulk,
  copyText,
  deleteFolderWithUndo,
  refetchSubscription,
  refreshFeeds,
  refreshSubscription,
  unsubscribeWithUndo,
} from "./actions";
import { shareUrl } from "./share";
import {
  clearSelection,
  collapseAll,
  expandAll,
  groupSites,
  hideReadFeeds,
  selectedIds,
  setGroupSites,
  setHideReadFeeds,
  setRenaming,
  setSubscriptionSort,
  subscriptionSort,
} from "./sidebarState";
import { folderSubtree, SUBSCRIPTION_SORTS, type SubscriptionSort } from "./tree";

export interface MenuContext {
  qc: QueryClient;
  library: () => Library | undefined;
  /** Leaves the timeline of something that was just removed. */
  leave: (path: string) => void;
}

const SORT_KEYS: Record<SubscriptionSort, Parameters<typeof t>[0]> = {
  manual: "sort.manual",
  name: "sort.name",
  "name-desc": "sort.name_desc",
  unread: "sort.unread",
  "unread-asc": "sort.unread_asc",
  added: "sort.added",
};

const SEP: MenuEntry = { kind: "separator" };

async function markAllRead(qc: QueryClient, target: Parameters<typeof markRead>[1]) {
  try {
    // With Undo, which marks exactly those entries unread again.
    await markScopeRead(qc, target);
  } catch (err) {
    toastError(err);
  }
}

async function bulkWithToast(
  qc: QueryClient,
  ids: number[],
  action: Parameters<typeof bulk>[2],
  done: string,
) {
  if (ids.length === 0) return;
  try {
    const n = await bulk(qc, ids, action);
    toast({ title: action.op === "mark_read" ? t("library.marked_read", { n }) : done });
  } catch (err) {
    toastError(err);
  }
}

function openExternal(url: string) {
  window.open(url, "_blank", "noopener,noreferrer");
}

async function newListWith(qc: QueryClient, sub: Subscription) {
  try {
    const list = await unwrap(
      api.POST("/api/v1/lists", { body: { title: sub.title.slice(0, 200), view_type: sub.view_type } }),
    );
    await unwrap(
      api.POST("/api/v1/lists/{id}/feeds", {
        params: { path: { id: list.id } },
        body: { feed_ids: [sub.feed_id] },
      }),
    );
    await qc.invalidateQueries({ queryKey: keys.library });
    setListDialog(list.id);
  } catch (err) {
    toastError(err);
  }
}

/** Puts a feed into a list or takes it out, and says so. */
export async function toggleInList(qc: QueryClient, list: List, sub: Subscription, add: boolean) {
  try {
    if (add)
      await unwrap(
        api.POST("/api/v1/lists/{id}/feeds", {
          params: { path: { id: list.id } },
          body: { feed_ids: [sub.feed_id] },
        }),
      );
    else
      await unwrap(
        api.DELETE("/api/v1/lists/{id}/feeds/{feed_id}", {
          params: { path: { id: list.id, feed_id: sub.feed_id } },
        }),
      );
    await qc.invalidateQueries({ queryKey: keys.library });
    toast({
      title: add ? t("list.added_to", { list: list.title }) : t("list.removed_from", { list: list.title }),
    });
  } catch (err) {
    toastError(err);
  }
}

export function feedMenu(ctx: MenuContext, sub: Subscription): MenuSpec {
  const site = safeUrl(sub.site_url ?? "");
  const feedUrl = safeUrl(sub.url);
  const items: MenuEntry[] = [
    {
      label: t("action.mark_all_read"),
      icon: "checks",
      run: () => void markAllRead(ctx.qc, { scope: "feed", id: sub.feed_id }),
    },
    { label: t("feed.refresh"), icon: "refresh", run: () => void refreshSubscription(sub.id) },
    { label: t("refetch.menu"), run: () => void refetchSubscription(sub) },
    {
      label: t("feed.edit_menu"),
      icon: "edit",
      run: () => setEditing({ kind: "subscription", id: sub.id }),
    },
    { label: t("library.rename"), run: () => setRenaming(`s${sub.id}`) },
    {
      label: t("library.move_to"),
      icon: "folder",
      run: () => setMoveTarget({ subscriptions: [sub.id], folders: [] }),
    },
    sub.paused
      ? {
          label: t("feed.resume"),
          icon: "play",
          run: () =>
            void bulkWithToast(ctx.qc, [sub.id], { op: "set_paused", paused: false }, t("feed.resumed")),
        }
      : {
          label: t("feed.pause"),
          icon: "pause",
          run: () =>
            void bulkWithToast(ctx.qc, [sub.id], { op: "set_paused", paused: true }, t("feed.paused")),
        },
    SEP,
  ];
  if (site) items.push({ label: t("feed.open_website"), icon: "external", run: () => openExternal(site) });
  if (feedUrl) items.push({ label: t("feed.open_feed"), icon: "rss", run: () => openExternal(feedUrl) });
  items.push(
    { label: t("feed.copy_url"), icon: "copy", run: () => void copyText(sub.url, t("feed.copied_url")) },
    { label: t("feed.copy_id"), run: () => void copyText(String(sub.feed_id), t("feed.copied_id")) },
    { label: t("feed.new_list"), icon: "all", run: () => void newListWith(ctx.qc, sub) },
  );
  // Add to or take out of each list (legacy collections.rs:282-311).
  const lists = ctx.library()?.lists ?? [];
  if (lists.length > 0) {
    items.push(SEP, { kind: "heading", label: t("nav.lists") });
    for (const list of lists) {
      const inList = list.feed_ids.includes(sub.feed_id);
      items.push({
        label: list.title,
        role: "checkbox",
        checked: inList,
        run: () => void toggleInList(ctx.qc, list, sub, !inList),
      });
    }
  }
  items.push(SEP, {
    label: t("feed.unsubscribe"),
    icon: "trash",
    danger: true,
    run: () => void unsubscribeWithUndo(ctx.qc, [sub]).then((ok) => ok && ctx.leave(`/feed/${sub.feed_id}`)),
  });
  return { label: sub.title, items };
}

export function folderMenu(ctx: MenuContext, folder: Folder): MenuSpec {
  const remove = (withFeeds: boolean) => {
    const library = ctx.library();
    if (!library) return;
    void deleteFolderWithUndo(ctx.qc, library, folder, withFeeds).then(
      (ok) => ok && ctx.leave(`/folder/${folder.id}`),
    );
  };
  return {
    label: folder.name,
    items: [
      {
        label: t("action.mark_all_read"),
        icon: "checks",
        run: () => void markAllRead(ctx.qc, { scope: "folder", id: folder.id }),
      },
      { label: t("feed.refresh"), icon: "refresh", run: () => void refreshFeeds(folder.id) },
      {
        label: t("folder.edit_menu"),
        icon: "edit",
        run: () => setEditing({ kind: "folder", id: folder.id }),
      },
      { label: t("library.rename"), run: () => setRenaming(`f${folder.id}`) },
      {
        label: t("folder.new_sub"),
        icon: "plus",
        run: () => {
          setNewFolderParent(folder.id);
          setNewFolderOpen(true);
        },
      },
      {
        label: t("library.move_to"),
        icon: "folder",
        run: () => setMoveTarget({ subscriptions: [], folders: [folder.id] }),
      },
      {
        label: t("opml.export_folder_menu"),
        icon: "share",
        run: () => void downloadOpml({ folder: folder.id, layout: "folders", rsshub: "url" }),
      },
      SEP,
      { label: t("folder.delete"), icon: "trash", danger: true, run: () => remove(false) },
      {
        label: t("folder.delete_with_feeds"),
        danger: true,
        run: () =>
          void confirmAction(
            t("folder.delete_with_feeds_confirm", { name: folder.name }),
            t("folder.delete"),
          ).then((yes) => yes && remove(true)),
      },
    ],
  };
}

export function smartFolderMenu(ctx: MenuContext, folder: SmartFolder): MenuSpec {
  return {
    label: folder.name,
    items: [
      { label: t("smart.edit_menu"), icon: "edit", run: () => setSmartDialog(folder.id) },
      SEP,
      {
        label: t("action.delete"),
        icon: "trash",
        danger: true,
        run: async () => {
          if (!(await confirmAction(t("smart.delete_confirm", { name: folder.name }), t("action.delete"))))
            return;
          try {
            await unwrap(api.DELETE("/api/v1/smart-folders/{id}", { params: { path: { id: folder.id } } }));
            await ctx.qc.invalidateQueries({ queryKey: keys.smartFolders });
            ctx.leave(`/smart/${folder.id}`);
          } catch (err) {
            toastError(err);
          }
        },
      },
    ],
  };
}

export function listMenu(ctx: MenuContext, list: List): MenuSpec {
  const subs = () =>
    (ctx.library()?.subscriptions ?? []).filter((s) => list.feed_ids.includes(s.feed_id)).map((s) => s.id);
  const items: MenuEntry[] = [
    {
      label: t("action.mark_all_read"),
      icon: "checks",
      run: () => void bulkWithToast(ctx.qc, subs(), { op: "mark_read" }, ""),
    },
    { label: t("list.edit_menu"), icon: "edit", run: () => setListDialog(list.id) },
    { label: t("list.copy_id"), run: () => void copyText(String(list.id), t("list.copied_id")) },
  ];
  if (list.is_public) {
    items.push({
      label: t("list.copy_link"),
      icon: "copy",
      run: () => void copyText(shareUrl(list), t("list.copied")),
    });
    items.push({
      label: t("list.open_page"),
      icon: "external",
      run: () => openExternal(shareUrl(list)),
    });
  }
  items.push(SEP, {
    label: t("action.delete"),
    icon: "trash",
    danger: true,
    run: async () => {
      if (!(await confirmAction(t("list.delete_confirm", { name: list.title }), t("action.delete")))) return;
      try {
        await unwrap(api.DELETE("/api/v1/lists/{id}", { params: { path: { id: list.id } } }));
        await ctx.qc.invalidateQueries({ queryKey: keys.library });
        ctx.leave(`/list/${list.id}`);
      } catch (err) {
        toastError(err);
      }
    },
  });
  return { label: list.title, items };
}

/** Subscription ids the selection covers: selected feeds plus every feed in selected folders. */
export function selectedSubscriptions(library: Library | undefined): Subscription[] {
  if (!library) return [];
  const subs = new Set(selectedIds("s"));
  const folders = new Set<number>();
  for (const f of selectedIds("f")) for (const id of folderSubtree(library, f)) folders.add(id);
  return library.subscriptions.filter(
    (s) => subs.has(s.id) || (s.folder_id != null && folders.has(s.folder_id)),
  );
}

export function selectionMenu(ctx: MenuContext): MenuSpec {
  const subs = selectedIds("s");
  const folders = selectedIds("f");
  const all = () => selectedSubscriptions(ctx.library()).map((s) => s.id);
  const n = subs.length + folders.length;
  const items: MenuEntry[] = [
    { kind: "heading", label: t("library.selected", { n }) },
    {
      label: t("library.move_to"),
      icon: "folder",
      run: () => setMoveTarget({ subscriptions: subs, folders }),
    },
    {
      label: t("action.mark_all_read"),
      icon: "checks",
      run: () => void bulkWithToast(ctx.qc, all(), { op: "mark_read" }, ""),
    },
    {
      label: t("feed.refresh"),
      icon: "refresh",
      run: () =>
        void bulk(ctx.qc, all(), { op: "refresh" })
          .then((q) => toast({ title: q > 0 ? t("refresh.queued", { n: q }) : t("refresh.up_to_date") }))
          .catch(toastError),
    },
    {
      label: t("feed.pause"),
      icon: "pause",
      run: () => void bulkWithToast(ctx.qc, all(), { op: "set_paused", paused: true }, t("feed.paused")),
    },
    {
      label: t("feed.resume"),
      icon: "play",
      run: () => void bulkWithToast(ctx.qc, all(), { op: "set_paused", paused: false }, t("feed.resumed")),
    },
  ];
  if (subs.length > 0) {
    items.push(SEP, {
      label: t("library.unsubscribe_n", { n: subs.length }),
      icon: "trash",
      danger: true,
      run: async () => {
        const chosen = (ctx.library()?.subscriptions ?? []).filter((s) => subs.includes(s.id));
        if (
          !(await confirmAction(
            t("library.unsubscribe_n_confirm", { n: chosen.length }),
            t("feed.unsubscribe"),
          ))
        )
          return;
        if (await unsubscribeWithUndo(ctx.qc, chosen)) clearSelection();
      },
    });
  }
  items.push(SEP, { label: t("library.clear_selection"), icon: "x", run: clearSelection });
  return { label: t("library.selected", { n }), items };
}

/** The subscriptions section's options: sorting, grouping, folders, refresh, feed manager. */
export function sidebarOptionsMenu(ctx: MenuContext): MenuSpec {
  return {
    label: t("library.options"),
    items: [
      { kind: "heading", label: t("sort.label") },
      ...SUBSCRIPTION_SORTS.map(
        (sort): MenuEntry => ({
          label: t(SORT_KEYS[sort]),
          role: "radio",
          checked: subscriptionSort() === sort,
          run: () => setSubscriptionSort(sort),
        }),
      ),
      SEP,
      {
        label: t("library.group_sites"),
        role: "checkbox",
        checked: groupSites(),
        run: () => setGroupSites(!groupSites()),
      },
      {
        label: t("library.hide_read"),
        role: "checkbox",
        checked: hideReadFeeds(),
        run: () => setHideReadFeeds(!hideReadFeeds()),
      },
      {
        label: t("library.show_counts"),
        role: "checkbox",
        checked: showUnreadCounts(),
        run: () => setShowUnreadCounts(!showUnreadCounts()),
      },
      SEP,
      { label: t("library.expand_all"), icon: "chevron-down", run: expandAll },
      {
        label: t("library.collapse_all"),
        icon: "chevron-up",
        run: () => collapseAll((ctx.library()?.folders ?? []).map((f) => f.id)),
      },
      SEP,
      { label: t("library.refresh_all"), icon: "refresh", run: () => void refreshFeeds() },
      { label: t("manager.open"), icon: "sliders", run: () => setFeedManagerOpen(true) },
    ],
  };
}
