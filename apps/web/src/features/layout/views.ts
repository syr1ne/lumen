// The view strip's cells: people reorder and hide views (Settings →
// Appearance); Articles always comes first.

import { visibleCells } from "../../lib/cells";
import { viewTabs } from "../../lib/prefs";
import { VIEW } from "./state";

export const ALL_VIEWS: readonly number[] = Object.values(VIEW);

/** The views shown in the strip, in order (reactive). Number keys can follow this. */
export function visibleViews(): number[] {
  return visibleCells(ALL_VIEWS, viewTabs(), VIEW.articles);
}
