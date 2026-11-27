// The reader toolbar's cells. People choose which show and in what order
// (Settings → Appearance); hidden ones stay in the palette and shortcuts.
// Labelled cells sit in the leading group, icon cells in the trailing one;
// the order applies within each group.

import type { IconName } from "../../components/Icon";
import type { Key } from "../../i18n";
import { isHiddenCell, visibleCells } from "../../lib/cells";
import { readerTools } from "../../lib/prefs";

export interface ReaderTool {
  id: string;
  label: Key;
  icon: IconName;
  /** A labelled cell (leading group) rather than an icon. */
  wide?: boolean;
  /** Hidden until people choose to show it (keeps the default toolbar short). */
  hidden?: boolean;
}

export const READER_TOOLS: readonly ReaderTool[] = [
  { id: "ai", label: "ai.ask", icon: "spark", wide: true },
  { id: "full_text", label: "reader.show_full_text", icon: "text", wide: true },
  { id: "prev", label: "reader.prev_entry", icon: "back", hidden: true },
  { id: "next", label: "reader.next_entry", icon: "chevron", hidden: true },
  { id: "read", label: "entry.mark_read", icon: "check" },
  { id: "star", label: "entry.star", icon: "star" },
  { id: "later", label: "entry.read_later", icon: "bookmark" },
  { id: "find", label: "reader.find", icon: "search", hidden: true },
  { id: "toc", label: "reader.contents", icon: "toc", hidden: true },
  { id: "gallery", label: "reader.gallery", icon: "image", hidden: true },
  { id: "copy", label: "reader.copy", icon: "link" },
  { id: "share", label: "media.share", icon: "share" },
  { id: "print", label: "reader.print", icon: "print", hidden: true },
  { id: "open", label: "entry.open_original", icon: "external" },
];

const IDS = READER_TOOLS.map((t) => t.id);
/** Cells hidden by default. */
export const HIDDEN_TOOLS = READER_TOOLS.filter((t) => t.hidden).map((t) => t.id);

/** The shown toolbar cells, in order (reactive). */
export function shownTools(): string[] {
  return visibleCells(IDS, readerTools(), undefined, HIDDEN_TOOLS);
}

/** Whether a cell is hidden now. */
export function toolHidden(id: string): boolean {
  return isHiddenCell(readerTools(), id, HIDDEN_TOOLS);
}
