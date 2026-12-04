// What the sidebar's context menus offer (legacy overlays.rs): one feed, one
// folder, several selected rows, and the subscriptions section's own options.

import type { QueryClient } from "@tanstack/solid-query";
import type { Folder, Library, Subscription } from "../../api/client";
import type { markRead } from "../../api/queries";
import { confirmAction } from "../../components/Confirm";
import type { MenuEntry, MenuSpec } from "../../components/Menu";
import { toast, toastError } from "../../components/Toasts";
import { t } from "../../i18n";
import { safeUrl } from "../../lib/html";
import { isPhone, setShowUnreadCounts, showUnreadCounts } from "../../lib/prefs";
import { downloadOpml } from "../discover/download";
import {
  setEditing,
  setFeedManagerOpen,
  setMoveTarget,
  setNewFolderOpen,
  setNewFolderParent,
} from "../layout/ui";
import { copyLink } from "../media/share";
import { openNow } from "../reader/links";
import { markScopeRead } from "../timeline/actions";
import {
  bulk,
  deleteFolderWithUndo,
  refetchSubscription,
  refreshFeeds,
  refreshSubscription,
  setFolderHidden,
  setSubscriptionsHidden,
  unsubscribeWithUndo,
} from "./actions";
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
  /** What the sidebar lists from (the hidden feeds in the Hidden tab). */
  library: () => Library | undefined;
  /** The menus are for rows of the Hidden tab. */
  hidden: boolean;
  /** Leaves the timeline of something that was just removed. */
  leave: (path: string) => void;
}

/** A feed's or folder's address in the sidebar's tab. */
const pathIn = (ctx: MenuContext, path: string) => (ctx.hidden ? `/hidden${path}` : path);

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
  if (site) items.push({ label: t("feed.open_website"), icon: "external", run: () => openNow(site) });
  if (feedUrl) items.push({ label: t("feed.open_feed"), icon: "rss", run: () => openNow(feedUrl) });
  items.push(
    { label: t("feed.copy_url"), icon: "copy", run: () => void copyLink(sub.url, t("feed.copied_url")) },
    { label: t("feed.copy_id"), run: () => void copyLink(String(sub.feed_id), t("feed.copied_id")) },
  );
  items.push(
    SEP,
    // Hiding works any time; showing again only while unlocked (the Hidden tab).
    ctx.hidden
      ? {
          label: t("hidden.unhide"),
          icon: "eye",
          run: () =>
            void setSubscriptionsHidden(ctx.qc, ctx.library(), [sub], false).then(
              (ok) => ok && ctx.leave(pathIn(ctx, `/feed/${sub.feed_id}`)),
            ),
        }
      : {
          label: t("hidden.hide"),
          icon: "eye-off",
          run: () =>
            void setSubscriptionsHidden(ctx.qc, ctx.library(), [sub], true).then(
              (ok) => ok && ctx.leave(`/feed/${sub.feed_id}`),
            ),
        },
    {
      label: t("feed.unsubscribe"),
      icon: "trash",
      danger: true,
      run: () =>
        void unsubscribeWithUndo(ctx.qc, [sub]).then(
          (ok) => ok && ctx.leave(pathIn(ctx, `/feed/${sub.feed_id}`)),
        ),
    },
  );
  return { label: sub.title, items };
}

export function folderMenu(ctx: MenuContext, folder: Folder): MenuSpec {
  const remove = (withFeeds: boolean) => {
    const library = ctx.library();
    if (!library) return;
    void deleteFolderWithUndo(ctx.qc, library, folder, withFeeds).then(
      (ok) => ok && ctx.leave(pathIn(ctx, `/folder/${folder.id}`)),
    );
  };
  // In the Hidden tab, folders that only hold hidden feeds can be hidden too.
  const hideItem: MenuEntry =
    ctx.hidden && folder.hidden
      ? {
          label: t("hidden.unhide"),
          icon: "eye",
          run: () =>
            void setFolderHidden(ctx.qc, ctx.library(), folder, false).then(
              (ok) => ok && ctx.leave(pathIn(ctx, `/folder/${folder.id}`)),
            ),
        }
      : {
          label: t("hidden.hide"),
          icon: "eye-off",
          run: () =>
            void setFolderHidden(ctx.qc, ctx.library(), folder, true).then(
              (ok) => ok && !ctx.hidden && ctx.leave(`/folder/${folder.id}`),
            ),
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
      hideItem,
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

/** Subscription ids the selection covers: selected feeds plus every feed in selected folders. */
function selectedSubscriptions(library: Library | undefined): Subscription[] {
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
    {
      label: ctx.hidden ? t("hidden.unhide") : t("hidden.hide"),
      icon: ctx.hidden ? "eye" : "eye-off",
      run: () => {
        const chosen = selectedSubscriptions(ctx.library());
        void setSubscriptionsHidden(ctx.qc, ctx.library(), chosen, !ctx.hidden).then(
          (ok) => ok && clearSelection(),
        );
      },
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
      { label: t("library.expand_all"), icon: "chevron-down", run: () => expandAll() },
      {
        label: t("library.collapse_all"),
        icon: "chevron-up",
        run: () => collapseAll((ctx.library()?.folders ?? []).map((f) => f.id)),
      },
      SEP,
      { label: t("library.refresh_all"), icon: "refresh", run: () => void refreshFeeds() },
      // Phones: the section's own buttons (new folder) live here instead.
      ...(isPhone()
        ? [{ label: t("folder.new"), icon: "folder" as const, run: () => setNewFolderOpen(true) }]
        : []),
      { label: t("manager.open"), icon: "sliders", run: () => setFeedManagerOpen(true) },
    ],
  };
}
