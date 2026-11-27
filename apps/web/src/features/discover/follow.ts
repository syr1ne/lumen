// Where a feed being followed goes (the add-feed window, page to feed):
// its category, chosen above the folder. "All" lists every folder (by
// category); picking one then decides the category. Pure functions, so
// the rules are tested on their own.

import type { Library } from "../../api/client";
import type { Tab } from "../layout/categories";

/** A category, or every folder of every category. */
export type CategoryChoice = number | "all";

/** What the category select starts on: the tab's category, else the feed's suggestion. */
export function defaultChoice(tab: Tab, suggested: number | undefined): CategoryChoice {
  return typeof tab === "number" ? tab : (suggested ?? 0);
}

/** The folders offered: the chosen category's, or all of them with "All". */
export function folderOptions(library: Library | undefined, choice: CategoryChoice): Library["folders"] {
  if (!library) return [];
  return choice === "all" ? library.folders : library.folders.filter((f) => f.category === choice);
}

/**
 * The category the feed gets: the one chosen; with "All", the chosen
 * folder's, else what the feed suggests (Articles without a suggestion).
 */
export function followCategory(
  library: Library | undefined,
  choice: CategoryChoice,
  folderId: number | null,
  suggested: number | undefined,
): number {
  if (choice !== "all") return choice;
  const folder = folderId == null ? undefined : library?.folders.find((f) => f.id === folderId);
  return folder?.category ?? suggested ?? 0;
}

/** The folder, unless the category changed to one it doesn't hold. */
export function keepFolder(
  library: Library | undefined,
  choice: CategoryChoice,
  folderId: number | null,
): number | null {
  if (folderId == null || choice === "all") return folderId;
  return library?.folders.find((f) => f.id === folderId)?.category === choice ? folderId : null;
}
