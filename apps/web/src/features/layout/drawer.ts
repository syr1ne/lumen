// The phone's drawer (the sidebar over the list) works as a modal: while it
// is open the rest of the layout is inert, so Tab and a screen reader's
// swipes stay in it instead of wandering into the list under the scrim;
// focus moves in as it opens and goes back to what opened it as it closes.
// Escape closes it (Sidebar.tsx).

import { type Accessor, createEffect, on, onCleanup } from "solid-js";
import { isPhone } from "../../lib/prefs";
import { drawerOpen } from "./ui";

const FOCUSABLE =
  "a[href], button:not(:disabled), input:not(:disabled), select, [tabindex]:not([tabindex='-1'])";

/** The phone's drawer is open over the layout. */
export const drawerCovers = (): boolean => isPhone() && drawerOpen();

/**
 * Makes `root`'s `.sidebar` child modal while `open`. Its dialogs, and what
 * `root` gains while it is open (a menu opened from the drawer), stay usable.
 */
export function drawerModal(root: HTMLElement, open: Accessor<boolean>): void {
  let opener: HTMLElement | null = null;
  let made: HTMLElement[] = [];
  const sidebar = () => root.querySelector<HTMLElement>(":scope > .sidebar");
  const release = () => {
    for (const el of made) el.removeAttribute("inert");
    made = [];
    // Focus was in the drawer (or went with it): back where it came from.
    // Something else that took it meanwhile (the palette, a dialog) keeps it.
    const active = document.activeElement;
    const lost = !active || active === document.body || !!sidebar()?.contains(active);
    if (lost && opener?.isConnected) opener.focus({ preventScroll: true });
    opener = null;
  };
  createEffect(
    on(
      open,
      (now) => {
        if (!now) return release();
        const drawer = sidebar();
        if (!drawer) return;
        opener = document.activeElement instanceof HTMLElement ? document.activeElement : null;
        made = [...root.children].filter(
          (el): el is HTMLElement =>
            el instanceof HTMLElement &&
            el !== drawer &&
            !el.classList.contains("drawer-scrim") &&
            // Dialogs kept mounted (the palette, Edit feed): opened from
            // the drawer, they come up over it and must work.
            el.tagName !== "DIALOG" &&
            // Parts that set their own `inert` (the reading bar, also while
            // slid away) add `drawerCovers()` to it: the two never disagree.
            !el.hasAttribute("data-own-inert") &&
            !el.hasAttribute("inert"),
        );
        for (const el of made) el.setAttribute("inert", "");
        if (drawer.contains(document.activeElement)) return;
        // The list that is open, else the first thing to press.
        const target =
          drawer.querySelector<HTMLElement>(".sidebar-scroll [aria-current='page']") ??
          drawer.querySelector<HTMLElement>(FOCUSABLE);
        target?.focus({ preventScroll: true });
      },
      { defer: true },
    ),
  );
  onCleanup(() => {
    for (const el of made) el.removeAttribute("inert");
    made = [];
  });
}
