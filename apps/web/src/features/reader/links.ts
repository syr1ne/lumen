// Links that leave Lumen from an article (its text, title, author, the
// original post) can ask first: a setting, with trusted sites that never ask.
// The question is one dialog, loaded the first time it's needed.

import { createSignal } from "solid-js";
import { safeUrl } from "../../lib/html";
import { linkWarning, trustedDomains } from "../../lib/prefs";
import { needsLinkWarning } from "./extras";

const [pending, setPending] = createSignal<string>();
/** The link waiting for an answer. */
export const pendingLink = pending;
export const clearPendingLink = () => setPending(undefined);

/** Whether following `url` should ask first, with the current settings. */
export function shouldWarn(url: string): boolean {
  const here = typeof location === "undefined" ? "" : location.hostname;
  return needsLinkWarning(url, { enabled: linkWarning(), here, trusted: trustedDomains() });
}

/** Opens a link in a new tab (the desktop shell hands it to the browser). */
export function openNow(url: string): void {
  window.open(url, "_blank", "noopener,noreferrer");
}

/** Opens a feed's link, asking first when the setting says so. Unsafe links do nothing. */
export function openExternal(url: string | null | undefined): void {
  const safe = safeUrl(url);
  if (!safe) return;
  if (shouldWarn(safe)) setPending(safe);
  else openNow(safe);
}

/**
 * `onClick` for an `<a target="_blank">` from a feed: lets the browser
 * follow it unless the warning applies, then asks instead.
 */
export function guardLink(e: MouseEvent): void {
  const a = e.currentTarget as HTMLAnchorElement;
  if (a.href && shouldWarn(a.href)) {
    e.preventDefault();
    setPending(a.href);
  }
}
