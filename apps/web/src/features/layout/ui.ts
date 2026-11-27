// UI-only state shared across the reader (which dialog is open, the phone
// drawer). Server data never lives here.

import { createSignal } from "solid-js";
import type { Pane } from "../commands/registry";
import type { Arrival } from "../timeline/grouping";

export type Editing = { kind: "subscription"; id: number } | { kind: "folder"; id: number } | undefined;

export const [paletteOpen, setPaletteOpen] = createSignal(false);
export const [helpOpen, setHelpOpen] = createSignal(false);
export const [addFeedOpen, setAddFeedOpen] = createSignal(false);
/** Prefills the add-feed dialog (a `feed:` link opened the app). */
export const [addFeedInput, setAddFeedInput] = createSignal("");
/** The Discover dialog (RSSHub routes, follow a list, page to feed), while open. */
export type DiscoverTab = "rsshub" | "list" | "scrape";
export const [discover, setDiscover] = createSignal<{ tab: DiscoverTab; query?: string }>();
export const [newFolderOpen, setNewFolderOpen] = createSignal(false);
/** The folder a new folder goes into when "New sub-folder" opened the dialog. */
export const [newFolderParent, setNewFolderParent] = createSignal<number>();
/** What the "Move to…" picker moves (subscription and folder ids), while open. */
export const [moveTarget, setMoveTarget] = createSignal<{ subscriptions: number[]; folders: number[] }>();
/** The feed manager (every subscription in one table). */
export const [feedManagerOpen, setFeedManagerOpen] = createSignal(false);
export const [editing, setEditing] = createSignal<Editing>();
/** The sidebar drawer on narrow screens. */
export const [drawerOpen, setDrawerOpen] = createSignal(false);
/** Entries that arrived live (the timeline counts those for the list on screen). */
export const [arrivals, setArrivals] = createSignal<Arrival[]>([]);
/** Notes an `entries_added` event (the last 200 are kept). */
export function noteArrival(feedId: number, count: number): void {
  setArrivals((all) => [...all.slice(-199), { feedId, count, at: Date.now() }]);
}
/** The timeline's search box is open. */
export const [searchOpen, setSearchOpen] = createSignal(false);
/** The smart folder or list being created ("new") or edited (its id). */
export const [smartDialog, setSmartDialog] = createSignal<number | "new">();
export const [listDialog, setListDialog] = createSignal<number | "new">();
/** Which pane has the keyboard (some keys depend on it; see commands/registry.ts). */
export const [pane, setPane] = createSignal<Pane>("list");
/** The welcome hints, opened again from Settings › About (they also show by themselves in an empty library). */
export const [welcomeOpen, setWelcomeOpen] = createSignal(false);
