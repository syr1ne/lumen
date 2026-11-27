// The desktop shell's commands and events (apps/desktop/src/main.rs). Only
// meaningful when `isDesktop()`; the Tauri JS API is imported lazily so
// browsers never load it.

import { createQuery } from "@tanstack/solid-query";
import { keys } from "./queries";
import { isDesktop, shellInvoke } from "./transport";

export interface DesktopState {
  version: string;
  os: string;
  server_url: string | null;
  signed_in: boolean;
  close_to_tray: boolean;
  start_at_login: boolean;
  can_update: boolean;
}

export type DeepLink = { kind: "subscribe"; url: string } | { kind: "entry"; id: number };

function invoke<T>(command: string, args: Record<string, unknown> = {}): Promise<T> {
  const call = shellInvoke();
  if (!call) return Promise.reject(new Error("not in the desktop app"));
  return call(command, args) as Promise<T>;
}

export const desktop = {
  state: () => invoke<DesktopState>("desktop_state"),
  /** Checks the server and remembers it; returns its meta document. */
  connect: (url: string) => invoke<unknown>("connect_server", { url }),
  disconnect: () => invoke<void>("disconnect_server"),
  setCloseToTray: (value: boolean) => invoke<void>("set_close_to_tray", { value }),
  setStartAtLogin: (value: boolean) => invoke<void>("set_start_at_login", { value }),
  setTrayLabels: (labels: { open: string; quit: string; unread: string }) =>
    invoke<void>("set_tray_labels", { labels }),
  takeDeepLinks: () => invoke<DeepLink[]>("take_deep_links"),
  /**
   * Saves the OPML export to Downloads; returns the file's path. `query`
   * takes `GET /api/v1/opml`'s options (folder, layout, rsshub).
   */
  exportOpml: (query: Record<string, string> = {}) => invoke<string>("export_opml", { query }),
  checkUpdate: () => invoke<{ version: string; notes: string | null } | null>("check_update"),
  installUpdate: () => invoke<void>("install_update"),
};

/** Listens to an event the shell emits; returns a function that stops listening. */
export async function onShellEvent<T>(name: string, handler: (payload: T) => void): Promise<() => void> {
  const { listen } = await import("@tauri-apps/api/event");
  return listen<T>(name, (e) => handler(e.payload));
}

/** The shell's state (desktop only). */
export function useDesktopState() {
  return createQuery(() => ({
    queryKey: keys.desktop,
    queryFn: desktop.state,
    enabled: isDesktop(),
    staleTime: Number.POSITIVE_INFINITY,
  }));
}

/** The shell rejects with a plain (English) message; shown inside a translated sentence. */
export function shellMessage(e: unknown): string {
  return e instanceof Error ? e.message : String(e);
}
