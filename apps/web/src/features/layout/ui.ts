// UI-only state shared across the reader (which dialog is open, the phone
// drawer). Server data never lives here.

import { createSignal } from "solid-js";
import type { Pane } from "../commands/registry";

export type Editing = { kind: "subscription"; id: number } | { kind: "folder"; id: number } | undefined;

export const [paletteOpen, setPaletteOpen] = createSignal(false);
export const [helpOpen, setHelpOpen] = createSignal(false);
export const [addFeedOpen, setAddFeedOpen] = createSignal(false);
/** Prefills the add-feed dialog (a `feed:` link opened the app). */
export const [addFeedInput, setAddFeedInput] = createSignal("");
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
/** Entries arrived since the timeline was loaded (shown as a button). */
export const [newEntries, setNewEntries] = createSignal(false);
/** The timeline's search box is open. */
export const [searchOpen, setSearchOpen] = createSignal(false);
/** The smart folder or list being created ("new") or edited (its id). */
export const [smartDialog, setSmartDialog] = createSignal<number | "new">();
export const [listDialog, setListDialog] = createSignal<number | "new">();
/** Which pane has the keyboard (some keys depend on it; see commands/registry.ts). */
export const [pane, setPane] = createSignal<Pane>("list");
