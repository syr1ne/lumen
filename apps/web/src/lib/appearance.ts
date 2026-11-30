// Applies the appearance preferences to the page: accent colour, interface
// size and font, reading typography, list options, motion, cursor, dialog
// dimming and custom CSS. Everything is CSS custom properties and data
// attributes on <html> (styles/appearance.css follows them), so changes
// apply live.

import { createEffect, createRoot, createSignal } from "solid-js";
import {
  accent,
  CUSTOM_CSS_MAX,
  customCss,
  dimDialogs,
  dimRead,
  pointerCursor,
  readerColor,
  readerFont,
  readerLineHeight,
  readerSize,
  readerWidth,
  reduceMotion,
  showThumbnails,
  thumbShape,
  tileHover,
  uiFont,
  uiScale,
} from "./prefs";

/** Accent presets, each with its light- and dark-theme shade. */
export const ACCENTS = [
  { id: "orange", light: "#c2410c", dark: "#fb923c" },
  { id: "blue", light: "#1d4ed8", dark: "#60a5fa" },
  { id: "green", light: "#15803d", dark: "#4ade80" },
  { id: "purple", light: "#7e22ce", dark: "#c084fc" },
  { id: "pink", light: "#be185d", dark: "#f472b6" },
  { id: "red", light: "#b91c1c", dark: "#f87171" },
  { id: "yellow", light: "#a16207", dark: "#facc15" },
  { id: "gray", light: "#52525b", dark: "#a1a1aa" },
] as const;
/** Lumen's own accent (base.css). */
export const DEFAULT_ACCENT = { light: "#0b7560", dark: "#45cfac" } as const;

const HEX = /^#[0-9a-f]{6}$/i;

/** The light and dark shades for an accent preference; undefined for the default. */
export function accentShades(value: string): { light: string; dark: string } | undefined {
  if (HEX.test(value)) return { light: value, dark: value };
  return ACCENTS.find((a) => a.id === value);
}

/** Black or white text, whichever reads better on `hex`. */
export function inkOn(hex: string): string {
  const n = Number.parseInt(hex.slice(1), 16);
  const channel = (c: number) => {
    const s = c / 255;
    return s <= 0.04045 ? s / 12.92 : ((s + 0.055) / 1.055) ** 2.4;
  };
  const lum =
    0.2126 * channel((n >> 16) & 255) + 0.7152 * channel((n >> 8) & 255) + 0.0722 * channel(n & 255);
  // Contrast against white vs against near-black.
  return 1.05 / (lum + 0.05) >= (lum + 0.05) / 0.0566 ? "#ffffff" : "#111111";
}

export const FONT_STACKS = {
  sans: '"Inter Variable", "Inter", system-ui, -apple-system, "Segoe UI", sans-serif',
  serif: '"Iowan Old Style", Charter, ui-serif, Georgia, serif',
  mono: '"Geist Mono", ui-monospace, "SF Mono", Menlo, Consolas, monospace',
} as const;

/**
 * The CSS font stack for a font preference: undefined for the default, a
 * named stack, or a font by name (letters, digits, spaces and `-_.` only,
 * so a name can't inject CSS) in front of `fallback`.
 */
export function fontStack(value: string, fallback: string): string | undefined {
  if (!value) return undefined;
  if (value in FONT_STACKS) return FONT_STACKS[value as keyof typeof FONT_STACKS];
  const name = cleanFontName(value);
  return name ? `"${name}", ${fallback}` : undefined;
}

export function cleanFontName(value: string): string {
  return value
    .replace(/[^\p{L}\p{N} ._-]/gu, "")
    .trim()
    .slice(0, 64);
}

/** Reading widths: the article column and the title size that goes with it. */
const WIDTHS = {
  standard: undefined,
  wide: { measure: "84ch", title: "38px" },
  wider: { measure: "100ch", title: "40px" },
  full: { measure: "100%", title: "42px" },
} as const;

// ── Safe mode ────────────────────────────────────────────────────────────
// Opening the app with `?safe` turns custom CSS off until you leave safe
// mode, so CSS that hides or breaks the page can't lock you out.

const SAFE_FLAG = "lumen.safe-mode";

function startsSafe(): boolean {
  if (typeof location === "undefined") return false;
  try {
    if (new URLSearchParams(location.search).has("safe")) {
      sessionStorage.setItem(SAFE_FLAG, "1");
      return true;
    }
    return sessionStorage.getItem(SAFE_FLAG) === "1";
  } catch {
    return new URLSearchParams(location.search).has("safe");
  }
}

const [safeMode, setSafeModeSignal] = createSignal(startsSafe());

export { safeMode };

export function setSafeMode(on: boolean): void {
  setSafeModeSignal(on);
  try {
    if (on) sessionStorage.setItem(SAFE_FLAG, "1");
    else sessionStorage.removeItem(SAFE_FLAG);
  } catch {
    // The signal still applies for this page.
  }
}

// ── Applying ─────────────────────────────────────────────────────────────

/** Keeps <html> in step with the appearance preferences. */
export function applyAppearance(): void {
  if (typeof document === "undefined") return;
  const root = document.documentElement;
  const prop = (name: string, value: string | undefined) => {
    if (value === undefined) root.style.removeProperty(name);
    else root.style.setProperty(name, value);
  };
  const flag = (name: string, on: boolean, value = "") => {
    if (on) root.setAttribute(name, value);
    else root.removeAttribute(name);
  };
  createRoot(() => {
    createEffect(() => {
      const shades = accentShades(accent());
      prop("--accent-light", shades?.light);
      prop("--accent-dark", shades?.dark);
      prop("--accent-ink-light", shades ? inkOn(shades.light) : undefined);
      prop("--accent-ink-dark", shades ? inkOn(shades.dark) : undefined);
      flag("data-accent", shades !== undefined);
    });
    createEffect(() => {
      const scale = uiScale();
      prop("--ui-scale", Math.abs(scale - 1) > 0.01 ? String(scale) : undefined);
      flag("data-ui-scale", Math.abs(scale - 1) > 0.01);
    });
    createEffect(() => prop("--font", fontStack(uiFont(), "system-ui, sans-serif")));
    createEffect(() => prop("--reading", fontStack(readerFont(), "Georgia, serif")));
    createEffect(() => {
      const size = readerSize();
      prop("--read-size", size === 18 ? undefined : `${size}px`);
    });
    createEffect(() => {
      const lh = readerLineHeight();
      prop("--read-lh", lh === 1.68 ? undefined : String(lh));
    });
    createEffect(() => {
      const w = WIDTHS[readerWidth()];
      prop("--measure", w?.measure);
      prop("--title-size", w?.title);
    });
    createEffect(() => flag("data-reader-color", readerColor() !== "default", readerColor()));
    createEffect(() => flag("data-reduce-motion", reduceMotion()));
    createEffect(() => flag("data-no-pointer", !pointerCursor()));
    createEffect(() => flag("data-no-scrim", !dimDialogs()));
    createEffect(() => flag("data-no-dim-read", !dimRead()));
    createEffect(() => flag("data-no-thumbs", !showThumbnails()));
    createEffect(() => flag("data-thumbs", thumbShape() === "original", "original"));
    createEffect(() => flag("data-tile-hover", tileHover() === "card", "card"));
    // Custom CSS in its own <style>, last in <head> so it wins.
    createEffect(() => {
      const css = safeMode() ? "" : customCss().slice(0, CUSTOM_CSS_MAX);
      let el = document.getElementById("lumen-custom-css");
      if (!css) {
        el?.remove();
        return;
      }
      if (!el) {
        el = document.createElement("style");
        el.id = "lumen-custom-css";
        document.head.append(el);
      }
      if (el.textContent !== css) el.textContent = css;
    });
  });
}
