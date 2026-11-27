// Quick look (`p`, legacy "peek"): an entry from the list in a window over
// it, without opening it in the reader. The window itself loads on first use.

import { createSignal } from "solid-js";

const [quickLook, setQuickLook] = createSignal<number>();

/** The entry in quick look, while it's open. */
export { quickLook, setQuickLook };

/**
 * The list entry `p` means: the row under the pointer or with the keyboard
 * focus, else none (the command falls back to the open entry).
 */
export function pointedEntry(): number | undefined {
  const row =
    document.querySelector<HTMLElement>(".timeline [data-entry-id]:focus-within") ??
    document.querySelector<HTMLElement>(".timeline [data-entry-id]:hover");
  const id = Number(row?.dataset.entryId);
  return Number.isFinite(id) && id > 0 ? id : undefined;
}
