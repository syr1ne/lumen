// Where each tab was left. A category tab (and the Hidden tab) remembers the
// feed or folder last chosen in it, and choosing that tab again opens it;
// Everything always opens on All, and the collections (Starred, History…)
// keep working as before. The open tab is kept too, so a reload stays where
// it was. Both live in sessionStorage: this browser tab only, kept across a
// reload, gone when it closes, never synced. The Hidden tab's spot is
// forgotten when hidden feeds lock.

import { createSignal } from "solid-js";
import type { Library } from "../../api/client";
import { onHiddenLocked } from "../hidden/lock";
import { hiddenLibrary, visibleLibrary } from "../library/tree";
import { type Collection, type Tab, tabPath } from "./categories";

/** A feed (by its feed id, as in `/feed/:id`) or a folder chosen in a tab. */
export interface Spot {
  kind: "feed" | "folder";
  id: number;
}

const SPOTS_KEY = "lumen.tabSpots";
const TAB_KEY = "lumen.tab";

function load(key: string): unknown {
  try {
    const raw = globalThis.sessionStorage?.getItem(key);
    return raw ? (JSON.parse(raw) as unknown) : undefined;
  } catch {
    return undefined;
  }
}

function save(key: string, value: unknown): void {
  try {
    if (value === undefined) globalThis.sessionStorage?.removeItem(key);
    else globalThis.sessionStorage?.setItem(key, JSON.stringify(value));
  } catch {
    // Storage refused (private mode, quota): it lasts for this page only.
  }
}

/** A tab as stored: Everything, Hidden or a category number. */
export function isTab(v: unknown): v is Tab {
  return v === "all" || v === "hidden" || (typeof v === "number" && Number.isInteger(v) && v >= 0 && v <= 5);
}

function isSpot(v: unknown): v is Spot {
  const s = v as Spot | null;
  return (
    typeof s === "object" &&
    s !== null &&
    (s.kind === "feed" || s.kind === "folder") &&
    Number.isInteger(s.id) &&
    s.id > 0
  );
}

/** The spots stored, keeping only well-formed ones of real tabs. */
function loadSpots(): Record<string, Spot> {
  const raw = load(SPOTS_KEY);
  const out: Record<string, Spot> = {};
  if (typeof raw !== "object" || raw === null) return out;
  for (const [tab, spot] of Object.entries(raw)) {
    const key = tab === "hidden" ? tab : Number(tab);
    if (tab !== "all" && isTab(key) && isSpot(spot)) out[tab] = { kind: spot.kind, id: spot.id };
  }
  return out;
}

const [spots, setSpots] = createSignal<Record<string, Spot>>(loadSpots());

function store(next: Record<string, Spot>): void {
  setSpots(next);
  save(SPOTS_KEY, Object.keys(next).length > 0 ? next : undefined);
}

/**
 * What `tab` was left on: a feed or folder, or nothing (its All). Everything
 * remembers nothing.
 */
export function rememberSpot(tab: Tab, spot: Spot | undefined): void {
  if (tab === "all") return;
  const key = String(tab);
  const now = spots()[key];
  if (now?.kind === spot?.kind && now?.id === spot?.id) return;
  const next = { ...spots() };
  if (spot) next[key] = spot;
  else delete next[key];
  store(next);
}

/** The spot a tab remembers (whether or not it still exists). */
export function rememberedSpot(tab: Tab): Spot | undefined {
  return spots()[String(tab)];
}

// Locked: nothing about the hidden feeds stays behind.
onHiddenLocked(() => rememberSpot("hidden", undefined));

/** The tab this browser tab was on, so a reload stays there. */
export function savedTab(): Tab | undefined {
  const tab = load(TAB_KEY);
  return isTab(tab) ? tab : undefined;
}

export function saveTab(tab: Tab): void {
  save(TAB_KEY, tab);
}

/**
 * Where choosing `tab` leads. A collection open now stays open (Starred on
 * Articles, then Videos: starred videos). Else a tab other than the one open
 * goes back to the feed or folder it was left on, while it still exists in
 * that tab (`library` is the whole library, hidden feeds included while
 * `unlocked`); a feed since removed, hidden, shown again or moved to another
 * category falls back to the tab's All. Everything, and the tab already
 * open, go to All.
 */
export function tabTarget(
  tab: Tab,
  opts: {
    current: Tab;
    collection?: Collection | undefined;
    library: Library | undefined;
    unlocked: boolean;
  },
): string {
  if (opts.collection) return tabPath(tab, opts.collection);
  if (tab === "all" || tab === opts.current) return tabPath(tab);
  const spot = rememberedSpot(tab);
  if (!spot || !opts.library) return tabPath(tab);
  const lib =
    tab === "hidden"
      ? opts.unlocked
        ? hiddenLibrary(opts.library)
        : undefined
      : visibleLibrary(opts.library);
  if (!lib) return tabPath(tab);
  const there =
    spot.kind === "feed"
      ? lib.subscriptions.some((s) => s.feed_id === spot.id && (tab === "hidden" || s.view_type === tab))
      : lib.folders.some((f) => f.id === spot.id && (tab === "hidden" || f.category === tab));
  if (!there) return tabPath(tab);
  return `${tab === "hidden" ? "/hidden" : ""}/${spot.kind}/${spot.id}`;
}
