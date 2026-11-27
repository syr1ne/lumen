// Appearance and reading preferences (per device), as Solid signals.

import { createEffect, createRoot, createSignal } from "solid-js";
import { readPref, writePref } from "./storage";

export type Theme = "system" | "light" | "dark";
export type Side = "left" | "right";
/** `auto` picks three panes on wide screens, two on medium, one on phones. */
export type Layout = "auto" | "three" | "wide";

function pref<T>(name: string, fallback: T, valid: (v: unknown) => v is T) {
  const saved = readPref(name);
  const [get, set] = createSignal<T>(valid(saved) ? saved : fallback);
  const update = (v: T) => {
    set(() => v);
    writePref(name, v);
  };
  return [get, update] as const;
}

const oneOf =
  <T extends string>(...values: T[]) =>
  (v: unknown): v is T =>
    typeof v === "string" && (values as string[]).includes(v);
const isBool = (v: unknown): v is boolean => typeof v === "boolean";

export const [theme, setTheme] = pref<Theme>("theme", "system", oneOf("system", "light", "dark"));
/** The sidebar sits on the right by default; the layout mirrors with it. */
export const [sidebarSide, setSidebarSide] = pref<Side>("sidebarSide", "right", oneOf("left", "right"));
export const [layout, setLayout] = pref<Layout>("layout", "auto", oneOf("auto", "three", "wide"));
/** The sidebar is hidden on wide screens (⌘B). */
export const [sidebarHidden, setSidebarHidden] = pref("sidebarHidden", false, isBool);
export const [markReadOnOpen, setMarkReadOnOpen] = pref("markReadOnOpen", true, isBool);
export const [unreadOnly, setUnreadOnly] = pref("unreadOnly", false, isBool);
/** Load images through the server (hides your address from image hosts). */
export const [proxyImages, setProxyImages] = pref("proxyImages", false, isBool);
/** Show YouTube Shorts in the Videos view. */
export const [showShorts, setShowShorts] = pref("showShorts", false, isBool);

/** Applies the theme (and the sidebar side) to <html>, which the CSS follows. */
export function applyTheme(): void {
  if (typeof document === "undefined") return;
  createRoot(() => {
    createEffect(() => {
      const t = theme();
      if (t === "system") delete document.documentElement.dataset.theme;
      else document.documentElement.dataset.theme = t;
    });
    // The side, for things outside the reader layout (toasts).
    createEffect(() => {
      document.documentElement.dataset.side = sidebarSide();
    });
  });
}
