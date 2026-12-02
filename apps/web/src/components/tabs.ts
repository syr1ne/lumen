// Keys for a row of tabs (WAI-ARIA tabs): ← / → (mirrored right to left),
// Home and End move to a tab and choose it. Only the chosen tab is in the
// Tab order (`tabIndex={selected ? 0 : -1}` on each), so Tab goes on to
// the panel instead of through every tab.

/** The tablist's `onKeyDown`. */
export function tabKeys(e: KeyboardEvent & { currentTarget: HTMLElement }): void {
  if (e.altKey || e.ctrlKey || e.metaKey) return;
  const tabs = [...e.currentTarget.querySelectorAll<HTMLElement>('[role="tab"]')];
  const at = tabs.indexOf(document.activeElement as HTMLElement);
  if (at < 0) return;
  const step = getComputedStyle(e.currentTarget).direction === "rtl" ? -1 : 1;
  const to =
    e.key === "ArrowRight"
      ? at + step
      : e.key === "ArrowLeft"
        ? at - step
        : e.key === "Home"
          ? 0
          : e.key === "End"
            ? tabs.length - 1
            : undefined;
  if (to === undefined) return;
  e.preventDefault();
  const tab = tabs[(to + tabs.length) % tabs.length];
  tab?.focus();
  tab?.click();
}
