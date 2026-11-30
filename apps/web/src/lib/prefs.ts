// Appearance and reading preferences, as Solid signals. They are saved
// through lib/storage.ts, so they sync to the account except the per-device
// ones (theme, phone sidebar side, pane layout, custom CSS), and they update
// live when another device changes them.

import { createEffect, createRoot, createSignal } from "solid-js";
import { type CellChoice, isCellChoice } from "./cells";
import { readPref, removePref, watchPref, writePref } from "./storage";

export type Theme = "system" | "light" | "dark";
export type Side = "left" | "right";
/** `auto` picks three panes on wide screens, two on medium, one on phones. */
export type Layout = "auto" | "three" | "wide";

function pref<T>(name: string, fallback: T, valid: (v: unknown) => v is T) {
  const read = () => {
    const saved = readPref(name);
    return valid(saved) ? saved : fallback;
  };
  const [get, set] = createSignal<T>(read());
  let writing = false;
  // Changes from elsewhere (the account, another tab). Not our own write:
  // read back from storage that can't keep it, it would undo the change.
  watchPref(name, () => {
    if (!writing) set(() => read());
  });
  const update = (v: T) => {
    set(() => v);
    writing = true;
    try {
      writePref(name, v);
    } finally {
      writing = false;
    }
  };
  return [get, update] as const;
}

const oneOf =
  <T extends string>(...values: T[]) =>
  (v: unknown): v is T =>
    typeof v === "string" && (values as string[]).includes(v);
const isBool = (v: unknown): v is boolean => typeof v === "boolean";
const isString = (v: unknown): v is string => typeof v === "string";
const inRange =
  (min: number, max: number) =>
  (v: unknown): v is number =>
    typeof v === "number" && Number.isFinite(v) && v >= min && v <= max;
const isSide = oneOf<Side>("left", "right");

// ── Per device ───────────────────────────────────────────────────────────

export const [theme, setTheme] = pref<Theme>("theme", "system", oneOf("system", "light", "dark"));
export const [layout, setLayout] = pref<Layout>("layout", "auto", oneOf("auto", "three", "wide"));
/** Custom CSS for the whole app (per device: broken CSS can't spread). */
export const [customCss, setCustomCss] = pref("customCss", "", isString);
/** The longest custom CSS kept. */
export const CUSTOM_CSS_MAX = 50_000;

/** Whether the device prefers dark right now. */
const darkQuery = typeof matchMedia === "function" ? matchMedia("(prefers-color-scheme: dark)") : undefined;
const [systemDark, setSystemDark] = createSignal(darkQuery?.matches ?? false);
darkQuery?.addEventListener("change", (e) => setSystemDark(e.matches));

/**
 * The theme button's next choice: always the opposite of what is on screen,
 * and "system" whenever that is what the device shows anyway.
 */
export function toggledTheme(current: Theme, deviceDark: boolean): Theme {
  const dark = current === "system" ? deviceDark : current === "dark";
  const want = !dark;
  if (want === deviceDark) return "system";
  return want ? "dark" : "light";
}

/** Whether the page shows the dark theme right now. */
export const isDark = (): boolean => (theme() === "system" ? systemDark() : theme() === "dark");

/** Flips what is on screen between light and dark (the theme command). */
export function toggleTheme(): void {
  setTheme(toggledTheme(theme(), systemDark()));
}

// ── Synced to the account ────────────────────────────────────────────────

/** Phones (the layout breakpoint), where the sidebar side is per device. */
const phoneQuery = typeof matchMedia === "function" ? matchMedia("(max-width: 700px)") : undefined;
const [isPhone, setIsPhone] = createSignal(phoneQuery?.matches ?? false);

export { isPhone };

phoneQuery?.addEventListener("change", (e) => setIsPhone(e.matches));

const [accountSide, setAccountSide] = pref<Side>("sidebarSide", "right", isSide);
const [phoneSide, setPhoneSide] = pref<Side | null>(
  "phoneSidebarSide",
  null,
  (v): v is Side | null => v === null || isSide(v),
);
/**
 * The sidebar sits on the right by default; the layout mirrors with it. The
 * account's choice applies everywhere except on a phone that picked its own.
 */
export const sidebarSide = (): Side => (isPhone() ? (phoneSide() ?? accountSide()) : accountSide());
export function setSidebarSide(side: Side): void {
  if (isPhone()) setPhoneSide(side);
  else setAccountSide(side);
}

/** The sidebar is hidden on wide screens (⌘B). */
export const [sidebarHidden, setSidebarHidden] = pref("sidebarHidden", false, isBool);
export const [markReadOnOpen, setMarkReadOnOpen] = pref("markReadOnOpen", true, isBool);
export const [unreadOnly, setUnreadOnly] = pref("unreadOnly", false, isBool);
/** Load images through the server (hides your address from image hosts). */
export const [proxyImages, setProxyImages] = pref("proxyImages", false, isBool);
/**
 * Tiles, cards and list pictures load as thumbnails the server makes:
 * smaller and cached, and image hosts don't see your address.
 */
export const [thumbsViaServer, setThumbsViaServer] = pref("thumbsViaServer", true, isBool);
/** The first-run hints were finished or dismissed (features/about). */
export const [welcomeDone, setWelcomeDone] = pref("welcomeDone", false, isBool);
/** The server version whose "Lumen was updated" note was shown ("" before the first). */
export const [seenVersion, setSeenVersion] = pref("seenServerVersion", "", isString);
/** Unread counts in the sidebar and the view strip (legacy `show_unread_counts`). */
export const [showUnreadCounts, setShowUnreadCounts] = pref("showUnreadCounts", true, isBool);
/** The RSSHub route browser's language filter ("all", "en", "zh"…). */
export const [discoverLang, setDiscoverLang] = pref("discoverLang", "all", isString);
/** Show YouTube Shorts in the Videos view. */
export const [showShorts, setShowShorts] = pref("showShorts", false, isBool);

// Look
/** Accent: "" for Lumen's own, a preset name (ACCENTS) or `#rrggbb`. */
export const [accent, setAccent] = pref("accent", "", isString);
/** Interface size (page zoom). */
export const UI_SCALES = [0.9, 1, 1.1, 1.2] as const;
/** Default (100%) by default. */
export const [uiScale, setUiScale] = pref("uiScale", 1, inRange(0.8, 1.3));
/** Fonts: "" for the default, `sans`, `serif`, `mono` or a font's name. */
export const [uiFont, setUiFont] = pref("uiFont", "", isString);
export const [dateFormat, setDateFormat] = pref<DateFormat>("dateFormat", "", oneOf("", "ymd", "dmy", "mdy"));
export type DateFormat = "" | "ymd" | "dmy" | "mdy";
/** Turns animations off even when the system doesn't ask for less motion. */
export const [reduceMotion, setReduceMotion] = pref("reduceMotion", false, isBool);
/** Lists, menus, bars, dialogs, the viewer, toasts and opened articles come and go as a wave of pixels (lib/boxyWave, ADR 0020). */
export const [pixelDissolve, setPixelDissolve] = pref("pixelDissolve", true, isBool);
/** A hand cursor on buttons and other clickable things. */
export const [pointerCursor, setPointerCursor] = pref("pointerCursor", true, isBool);
/** Dims the page behind dialogs. */
export const [dimDialogs, setDimDialogs] = pref("dimDialogs", true, isBool);

// Lists
export const [dimRead, setDimRead] = pref("dimRead", true, isBool);
export const [showThumbnails, setShowThumbnails] = pref("showThumbnails", true, isBool);
export type ThumbShape = "square" | "original";
export const [thumbShape, setThumbShape] = pref<ThumbShape>(
  "thumbShape",
  "square",
  oneOf("square", "original"),
);

// Timeline (features/timeline)
export type SortOrder = "newest" | "oldest";
export const [sortOrder, setSortOrder] = pref<SortOrder>("sortOrder", "newest", oneOf("newest", "oldest"));
/** Today / Yesterday / date headers in row and Social lists. */
export const [groupByDate, setGroupByDate] = pref("groupByDate", false, isBool);
export const [markReadOnScroll, setMarkReadOnScroll] = pref("markReadOnScroll", false, isBool);
export const [markReadOnHover, setMarkReadOnHover] = pref("markReadOnHover", false, isBool);
export const [hoverDelayMs, setHoverDelayMs] = pref("hoverDelayMs", 600, inRange(0, 10_000));
/** Social and Pictures: mark read once fully on screen. */
export const [markReadOnRender, setMarkReadOnRender] = pref("markReadOnRender", false, isBool);
/** Social: show long posts whole instead of clamped with "Show more". */
export const [expandSocial, setExpandSocial] = pref("expandSocial", false, isBool);
/**
 * Social, Pictures, Videos and Audio shown as a list (like Articles, beside
 * the reader) instead of their own layout: the category numbers (ADR 0022).
 */
/**
 * How Videos and Audio grid tiles answer the pointer: a subtle highlight
 * (the picture leans in, a line runs under it), or the whole tile as a card
 * that lifts (ADR 0022).
 */
export type TileHover = "subtle" | "card";
export const [tileHover, setTileHover] = pref<TileHover>("tileHover", "subtle", oneOf("subtle", "card"));
export const [listCategories, setListCategories] = pref(
  "listCategories",
  [] as number[],
  (v): v is number[] => Array.isArray(v) && v.every((x) => Number.isInteger(x)),
);

// Reading
export const [readerFont, setReaderFont] = pref("readerFont", "", isString);
export const READER_SIZE = { min: 14, max: 26, fallback: 18 } as const;
export const [readerSize, setReaderSize] = pref("readerSize", READER_SIZE.fallback, inRange(10, 40));
export const LINE_HEIGHTS = [1.25, 1.4, 1.55, 1.68, 2] as const;
export const [readerLineHeight, setReaderLineHeight] = pref("readerLineHeight", 1.68, inRange(1, 3));
export type ReaderWidth = "standard" | "wide" | "wider" | "full";
export const [readerWidth, setReaderWidth] = pref<ReaderWidth>(
  "readerWidth",
  "standard",
  oneOf("standard", "wide", "wider", "full"),
);
export type ReaderColor = "default" | "high_contrast" | "soft" | "warm";
export const [readerColor, setReaderColor] = pref<ReaderColor>(
  "readerColor",
  "default",
  oneOf("default", "high_contrast", "soft", "warm"),
);

// Reader (features/reader)
/** Ask before opening links to other sites from articles (legacy default: off). */
export const [linkWarning, setLinkWarning] = pref("externalLinkWarning", false, isBool);
/** Sites the link warning never asks about (host names; subdomains included). */
export const [trustedDomains, setTrustedDomains] = pref<string[]>(
  "trustedDomains",
  [],
  (v): v is string[] => Array.isArray(v) && v.every(isString),
);
/** Colour code blocks in articles. */
export const [codeHighlight, setCodeHighlight] = pref("codeHighlight", true, isBool);
/** Keep the feed's own (sanitised) inline styles in articles. */
export const [inlineStyles, setInlineStyles] = pref("renderInlineStyles", true, isBool);
/** Hide the reader's toolbar while scrolling down an article. */
export const [autoHideToolbar, setAutoHideToolbar] = pref("autoHideReaderToolbar", false, isBool);
/** The colour new highlights get (features/highlights). */
export const [highlightColor, setHighlightColor] = pref(
  "highlightColor",
  "yellow",
  oneOf("yellow", "green", "blue", "pink", "purple"),
);

// Rows of cells
const noChoice = { order: [], hidden: [] };
/** Reader toolbar cells: order and hidden ones (features/reader/tools.ts). */
export const [readerTools, setReaderTools] = pref<CellChoice<string>>(
  "readerToolbar",
  noChoice,
  isCellChoice((v): v is string => typeof v === "string"),
);
/** The tab strip's categories: order and hidden ones (All stays first; saved as `viewTabs`). */
export const [categoryTabs, setCategoryTabs] = pref<CellChoice<number>>(
  "viewTabs",
  noChoice,
  isCellChoice((v): v is number => Number.isInteger(v)),
);

/** Spotlight: words or patterns highlighted in lists and articles (lib/spotlight.ts). */
export interface SpotRule {
  enabled: boolean;
  pattern: string;
  /** `pattern` is a JavaScript regular expression. */
  regex: boolean;
  caseSensitive: boolean;
  /** `#rrggbb`. */
  color: string;
}
const isSpotRule = (v: unknown): v is SpotRule => {
  const r = v as Partial<SpotRule> | null;
  return (
    !!r &&
    typeof r === "object" &&
    typeof r.pattern === "string" &&
    typeof r.enabled === "boolean" &&
    typeof r.regex === "boolean" &&
    typeof r.caseSensitive === "boolean" &&
    typeof r.color === "string"
  );
};
export const [spotRules, setSpotRules] = pref<SpotRule[]>(
  "spotlight",
  [],
  (v): v is SpotRule[] => Array.isArray(v) && v.every(isSpotRule),
);

// Media (features/media)
/** Videos start playing by themselves when opened. */
export const [autoplayVideo, setAutoplayVideo] = pref("autoplayVideo", false, isBool);
/** The podcast player's speed (1 = normal). */
export const [playerRate, setPlayerRate] = pref("playerRate", 1, inRange(0.5, 3));
/** The podcast player's volume, 0 to 1. */
export const [playerVolume, setPlayerVolume] = pref("playerVolume", 1, inRange(0, 1));
/** How far the skip buttons jump back and forward, in seconds. */
export const SKIP_BACK = [5, 10, 15, 30] as const;
export const SKIP_FORWARD = [10, 15, 30, 45, 60] as const;
export const [skipBack, setSkipBack] = pref("playerSkipBack", 10, inRange(1, 120));
export const [skipForward, setSkipForward] = pref("playerSkipForward", 30, inRange(1, 300));
/** Transcripts show the current line only, or the whole text. */
export type TranscriptMode = "line" | "full";
export const [transcriptMode, setTranscriptMode] = pref<TranscriptMode>(
  "transcriptMode",
  "full",
  oneOf("line", "full"),
);

/** The reading preferences "Reset reading" puts back to their defaults. */
export const READING_PREFS = ["readerFont", "readerSize", "readerLineHeight", "readerWidth", "readerColor"];
export function resetPrefs(names: readonly string[]): void {
  for (const name of names) removePref(name);
}

// ── Applying them ────────────────────────────────────────────────────────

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
