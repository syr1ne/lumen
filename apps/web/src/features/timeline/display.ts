// A folder's own display settings (Edit folder: entry order, Pictures
// layout) win over the account's for the folder, its subfolders and the
// feeds inside (legacy state.rs:604-620, 861-883). The list's buttons and
// commands change the account's preference, so where a folder overrides it
// they say so and offer to edit the folder instead.

import { createSignal } from "solid-js";
import type { Folder, Library } from "../../api/client";
import { toast } from "../../components/Toasts";
import { t } from "../../i18n";
import { picturesMasonry, setPicturesMasonry, setSortOrder } from "../../lib/prefs";
import { effectiveOrder, type Scope } from "../layout/state";
import { setEditing } from "../layout/ui";

type Key = "entry_order" | "pictures_layout";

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

/** Masonry (true) or the square grid for a list's Pictures. */
export function effectiveMasonry(scope: Scope, library: Library | undefined): boolean {
  const layout = overridingFolder(library, scope, "pictures_layout")?.pictures_layout;
  return layout === "masonry" ? true : layout === "grid" ? false : picturesMasonry();
}

/** The Pictures layout of the list on screen (the timeline keeps it current; tiles read it). */
export const [masonryOn, setMasonryOn] = createSignal(picturesMasonry());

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

/** Masonry / grid: the account's choice, unless a folder decides. */
export function toggleMasonry(scope: Scope, library: Library | undefined): void {
  const folder = overridingFolder(library, scope, "pictures_layout");
  if (folder) sayFolderDecides(folder);
  else setPicturesMasonry(!picturesMasonry());
}
