// The reader toolbar's cells. People choose which show and in what order
// (Settings → Appearance); hidden ones stay in the palette and shortcuts.
// Labelled cells sit in the leading group, icon cells in the trailing one;
// the order applies within each group.

import type { IconName } from "../../components/Icon";
import type { Key } from "../../i18n";
import { visibleCells } from "../../lib/cells";
import { readerTools } from "../../lib/prefs";

export interface ReaderTool {
  id: string;
  label: Key;
  icon: IconName;
  /** A labelled cell (leading group) rather than an icon. */
  wide?: boolean;
}

export const READER_TOOLS: readonly ReaderTool[] = [
  { id: "ai", label: "ai.ask", icon: "spark", wide: true },
  { id: "full_text", label: "reader.show_full_text", icon: "text", wide: true },
  { id: "read", label: "entry.mark_read", icon: "check" },
  { id: "star", label: "entry.star", icon: "star" },
  { id: "later", label: "entry.read_later", icon: "bookmark" },
  { id: "open", label: "entry.open_original", icon: "external" },
];

const IDS = READER_TOOLS.map((t) => t.id);

/** The shown toolbar cells, in order (reactive). */
export function shownTools(): string[] {
  return visibleCells(IDS, readerTools());
}
