// A folder's own entry order (Edit folder) wins over the account's for the
// folder, its subfolders and the feeds inside (legacy state.rs:604-620,
// 861-883). The list's button and command change the account's preference,
// so where a folder overrides it they say so and offer to edit the folder
// instead. Also: how wide the list's columns are, for thumbnails.

import { createSignal } from "solid-js";
import type { Folder, Library } from "../../api/client";
import { toast } from "../../components/Toasts";
import { t } from "../../i18n";
import { setSortOrder } from "../../lib/prefs";
import { effectiveOrder, type Scope } from "../layout/state";
import { setEditing } from "../layout/ui";

type Key = "entry_order";

/** The nearest folder that sets `key` for a list (a folder, or a feed's folder). */
export function overridingFolder(
  library: Pick<Library, "folders" | "subscriptions"> | undefined,
  scope: Scope,
  key: Key,
): Folder | undefined {
  if (!library) return undefined;
  let id: number | null | undefined;
  if (scope.kind === "folder") id = scope.folderId;
  else if (scope.kind === "feed")
    id = library.subscriptions.find((s) => s.feed_id === scope.feedId)?.folder_id;
  const byId = new Map(library.folders.map((f) => [f.id, f]));
  for (let depth = 0; id != null && depth < 70; depth++) {
    const f = byId.get(id);
    if (!f) return undefined;
    if (f[key] != null) return f;
    id = f.parent_id;
  }
  return undefined;
}

/**
 * How wide one column of the list on screen is, in CSS pixels (a grid
 * tile, or the whole list): what tiles and cards size their thumbnails by.
 */
export const [columnWidth, setColumnWidth] = createSignal(240);

function sayFolderDecides(folder: Folder) {
  toast({
    title: t("timeline.folder_overrides", { name: folder.name }),
    action: () => setEditing({ kind: "folder", id: folder.id }),
    actionLabel: t("folder.edit_menu"),
  });
}

/** Newest / oldest first: the account's choice, unless a folder decides. */
export function toggleOrder(scope: Scope, library: Library | undefined): void {
  const folder = overridingFolder(library, scope, "entry_order");
  if (folder) sayFolderDecides(folder);
  else setSortOrder(effectiveOrder(scope, library) === "oldest" ? "newest" : "oldest");
}
