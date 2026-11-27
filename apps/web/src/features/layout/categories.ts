// The six categories (the server's `view_type`) and the tab strip across
// the top: All, then the categories people chose to show, in their order
// (Settings › Appearance), then Hidden while hidden feeds are unlocked. A
// category hidden there is hidden everywhere: the strip and the sidebar.

import type { IconName } from "../../components/Icon";
import { visibleCells } from "../../lib/cells";
import { categoryTabs } from "../../lib/prefs";

/** Category numbers (the server's `view_type`). */
export const CATEGORY = {
  articles: 0,
  social: 1,
  pictures: 2,
  videos: 3,
  audio: 4,
  notifications: 5,
} as const;

export const ALL_CATEGORIES: readonly number[] = Object.values(CATEGORY);

export const CATEGORY_KEYS = [
  "category.articles",
  "category.social",
  "category.pictures",
  "category.videos",
  "category.audio",
  "category.notifications",
] as const;

export const CATEGORY_ICONS: IconName[] = ["article", "social", "image", "video", "audio", "bell"];

/** The categories shown, in order (reactive). */
export function visibleCategories(): number[] {
  return visibleCells(ALL_CATEGORIES, categoryTabs());
}

/**
 * Social, Pictures and Videos fill the whole area beside the sidebar (as in
 * Folo): no reader column; an entry opens over the list.
 */
export function isWideCategory(category: number): boolean {
  return category === CATEGORY.social || category === CATEGORY.pictures || category === CATEGORY.videos;
}

/** A tab of the strip: All, a category, or Hidden. */
export type Tab = "all" | "hidden" | number;

/** The strip's tabs in order: All, the shown categories, then Hidden when unlocked. */
export function stripTabs(categories: readonly number[], unlocked: boolean): Tab[] {
  return ["all", ...categories, ...(unlocked ? (["hidden"] as const) : [])];
}

/** Where a tab leads. */
export function tabPath(tab: Tab): string {
  if (tab === "all") return "/";
  if (tab === "hidden") return "/hidden";
  return `/view/${tab}`;
}

/** Tab / Shift+Tab: the next tab, wrapping; from none, the first or last. */
export function stepTab(tabs: readonly Tab[], current: Tab | undefined, delta: number): Tab | undefined {
  const n = tabs.length;
  if (n === 0) return undefined;
  const at = current === undefined ? -1 : tabs.indexOf(current);
  if (at < 0) return delta > 0 ? tabs[0] : tabs[n - 1];
  return tabs[(((at + delta) % n) + n) % n];
}
