// Every action people can take from the keyboard: the shortcuts, the command
// palette and the help sheet all read this one list.

import { useNavigate } from "@solidjs/router";
import { useQueryClient } from "@tanstack/solid-query";
import type { Entry, EntrySummary } from "../../api/client";
import { keys, markRead, refreshReading, setEntryState } from "../../api/queries";
import { type Key, t } from "../../i18n";
import { errorText } from "../../lib/errors";
import { setTheme, setUnreadOnly, theme, unreadOnly } from "../../lib/prefs";
import { type ReaderState, scopeMarkRead } from "../layout/state";
import { setAddFeedOpen, setHelpOpen, setNewFolderOpen, setPaletteOpen, setSearchOpen } from "../layout/ui";

export interface Command {
  id: string;
  label: Key;
  keys?: string;
  /** Hidden from the palette (e.g. next / previous make sense only as keys). */
  keyOnly?: boolean;
  run: () => void;
}

export function useCommands(state: ReaderState, loaded: () => EntrySummary[]): () => Command[] {
  const qc = useQueryClient();
  const navigate = useNavigate();

  const current = (): EntrySummary | undefined => {
    const id = state.selectedId();
    if (id === undefined) return undefined;
    return qc.getQueryData<Entry>(keys.entry(id)) ?? loaded().find((e) => e.id === id);
  };
  const step = (delta: number) => {
    const list = loaded();
    if (list.length === 0) return;
    const index = list.findIndex((e) => e.id === state.selectedId());
    const next = list[index < 0 ? 0 : Math.min(list.length - 1, Math.max(0, index + delta))];
    if (next) state.open(next.id);
  };
  const toggle = (flag: "read" | "starred" | "read_later") => {
    const e = current();
    if (!e) return;
    const on = flag === "read" ? e.read_at : flag === "starred" ? e.starred_at : e.read_later_at;
    void setEntryState(qc, [e.id], { [flag]: !on }).catch((err) => alert(errorText(err)));
  };

  const list: Command[] = [
    { id: "next", label: "command.next", keys: "j", keyOnly: true, run: () => step(1) },
    { id: "prev", label: "command.prev", keys: "k", keyOnly: true, run: () => step(-1) },
    { id: "close", label: "command.close", keys: "escape", keyOnly: true, run: () => state.close() },
    { id: "read", label: "command.toggle_read", keys: "m", run: () => toggle("read") },
    { id: "star", label: "command.toggle_star", keys: "s", run: () => toggle("starred") },
    { id: "later", label: "command.toggle_later", keys: "l", run: () => toggle("read_later") },
    {
      id: "original",
      label: "command.open_original",
      keys: "v",
      run: () => {
        const url = current()?.url;
        if (url) window.open(url, "_blank", "noopener,noreferrer");
      },
    },
    {
      id: "mark-all",
      label: "command.mark_all_read",
      keys: "shift+a",
      run: () => {
        const target = scopeMarkRead(state.scope());
        if (target) void markRead(qc, target, new Date().toISOString()).catch((err) => alert(errorText(err)));
      },
    },
    { id: "unread", label: "command.toggle_unread_only", keys: "u", run: () => setUnreadOnly(!unreadOnly()) },
    { id: "search", label: "command.search", keys: "/", run: () => setSearchOpen(true) },
    { id: "refresh", label: "command.reload", keys: "r", run: () => void refreshReading(qc) },
    { id: "go-all", label: "command.go_all", keys: "g a", run: () => navigate("/") },
    { id: "go-starred", label: "command.go_starred", keys: "g s", run: () => navigate("/starred") },
    { id: "go-later", label: "command.go_later", keys: "g l", run: () => navigate("/later") },
    { id: "add-feed", label: "command.add_feed", keys: "n", run: () => setAddFeedOpen(true) },
    { id: "new-folder", label: "command.new_folder", run: () => setNewFolderOpen(true) },
    { id: "settings", label: "command.settings", keys: "g p", run: () => navigate("/settings") },
    {
      id: "theme",
      label: "command.toggle_theme",
      run: () => setTheme(theme() === "dark" ? "light" : "dark"),
    },
    {
      id: "palette",
      label: "command.palette",
      keys: "mod+k",
      keyOnly: true,
      run: () => setPaletteOpen(true),
    },
    { id: "help", label: "command.help", keys: "?", run: () => setHelpOpen(true) },
  ];
  return () => list;
}

export const commandLabel = (c: Command) => t(c.label);
