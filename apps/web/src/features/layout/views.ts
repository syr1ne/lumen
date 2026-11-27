// The view strip's cells: people reorder and hide views (Settings →
// Appearance); Articles always comes first.

import { orderCells, visibleCells } from "../../lib/cells";
import { viewTabs } from "../../lib/prefs";
import { VIEW } from "./state";

export const ALL_VIEWS: readonly number[] = Object.values(VIEW);

/** Every view in the chosen order (reactive). */
export function orderedViews(): number[] {
  return orderCells(ALL_VIEWS, viewTabs(), VIEW.articles);
}

/** The views shown in the strip, in order (reactive). Number keys can follow this. */
export function visibleViews(): number[] {
  return visibleCells(ALL_VIEWS, viewTabs(), VIEW.articles);
}
