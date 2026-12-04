// Focus that would be lost: a button that removes its own row (a device, an
// invite, a shortcut's key) goes with the row, and the browser drops the
// focus on <body>, the top of the page for keyboards and screen readers.

const FOCUSABLE =
  "button:not(:disabled), a[href], input:not(:disabled), select:not(:disabled), textarea:not(:disabled), [tabindex]:not([tabindex='-1'])";

/** How long a removal may take (a confirmation, the server) before it's let go. */
const WAIT_MS = 60_000;

/**
 * Call as `control` is pressed to remove the item of a list it is in (the
 * closest `item`). Once that item has left the page with the focus, focus
 * moves to the same control of the item now in its place (or the one
 * before), else to the first control left in the list's parent. While the
 * item stays (the removal was cancelled, or failed) nothing changes.
 */
export function focusAfterRemoval(control: HTMLElement, item: string): void {
  const el = control.closest<HTMLElement>(item);
  const list = el?.parentElement;
  const around = list?.parentElement;
  if (!el || !list) return;
  const at = [...list.children].indexOf(el);
  const which = [...el.querySelectorAll(FOCUSABLE)].indexOf(control);
  const settle = () => {
    observer.disconnect();
    clearTimeout(timer);
    const active = document.activeElement;
    if (active && active !== document.body && active.isConnected) return;
    const rows = list.isConnected ? [...list.children] : [];
    const near = rows[at] ?? rows[at - 1];
    const controls = !near
      ? []
      : near.matches(FOCUSABLE)
        ? [near as HTMLElement]
        : [...near.querySelectorAll<HTMLElement>(FOCUSABLE)];
    const target =
      controls[which] ??
      controls[0] ??
      (around?.isConnected ? around.querySelector<HTMLElement>(FOCUSABLE) : null);
    target?.focus();
  };
  const observer = new MutationObserver(() => {
    if (!el.isConnected) settle();
  });
  observer.observe(document.body, { childList: true, subtree: true });
  const timer = setTimeout(() => observer.disconnect(), WAIT_MS);
}

/**
 * Call after an action whose own control may have gone or been disabled
 * (a bulk action's button once nothing is chosen; Chrome then drops the
 * focus on <body>): focus moves to the first of `targets` that is on the
 * page and enabled. Focus that is somewhere usable stays where it is.
 */
export function refocus(...targets: (Element | null | undefined)[]): void {
  const usable = (el: Element | null | undefined): el is HTMLElement =>
    el instanceof HTMLElement && el.isConnected && !(el as HTMLButtonElement).disabled;
  const active = document.activeElement;
  if (active && active !== document.body && usable(active)) return;
  targets.find(usable)?.focus();
}
