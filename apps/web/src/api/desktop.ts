// The desktop shell's commands and events (apps/desktop/src/main.rs). Only
// meaningful when `isDesktop()`; the Tauri JS API is imported lazily so
// browsers never load it.

import { createQuery } from "@tanstack/solid-query";
import { t } from "../i18n";
import { keys } from "./queries";
import { isDesktop, setShellImageKey, setShellServer, shellInvoke } from "./transport";

interface DesktopState {
  version: string;
  os: string;
  server_url: string | null;
  /**
   * A saved server the shell won't use (plain `http://` to another
   * computer, saved by an older version) and why (`needs_https`).
   */
  refused_server?: { url: string; reason: string } | null;
  signed_in: boolean;
  close_to_tray: boolean;
  start_at_login: boolean;
  /** The unread count on the Dock or taskbar icon. */
  dock_badge: boolean;
  /** System notifications for rules' "notify me" while in the background. */
  notifications: boolean;
  can_update: boolean;
  /** The key the shell's `lumen-image:` addresses carry. */
  image_key: string;
}

export type DeepLink = { kind: "subscribe"; url: string } | { kind: "entry"; id: number };

/** `lumen://update`: what an update check found. */
export type UpdateNotice =
  | { status: "available"; version: string; notes: string | null }
  | { status: "none" }
  | { status: "error"; message: string };

/**
 * The app menu's texts (apps/desktop/src/menu.rs `DEFAULT_LABELS`; the
 * locales' `shell.*` keys, which a test holds to this list).
 */
export const SHELL_LABELS = [
  "about",
  "account",
  "add_feed",
  "always_on_top",
  "bring_all_to_front",
  "check_updates",
  "close_window",
  "copy",
  "cut",
  "discover",
  "edit",
  "file",
  "fullscreen",
  "help",
  "hide",
  "hide_others",
  "import_export",
  "maximize",
  "minimize",
  "palette",
  "paste",
  "quit",
  "redo",
  "refresh_all",
  "reload",
  "select_all",
  "services",
  "settings",
  "show_all",
  "shortcuts",
  "switch_server",
  "undo",
  "untitled",
  "view",
  "website",
  "window",
  "zoom",
] as const;

/** The menu's texts in the app's language. */
export function shellLabels(): Record<string, string> {
  return Object.fromEntries(SHELL_LABELS.map((k) => [k, t(`shell.${k}`)]));
}

/** A file name the shell accepts: ASCII letters, digits, `-`, `_`, `.`. */
export function exportName(name: string): string {
  return name.replace(/[^A-Za-z0-9._-]/g, "-");
}

function invoke<T>(
  command: string,
  args: Record<string, unknown> | Uint8Array = {},
  options?: { headers: Record<string, string> },
): Promise<T> {
  const call = shellInvoke();
  if (!call) return Promise.reject(new Error("not in the desktop app"));
  return (options ? call(command, args, options) : call(command, args)) as Promise<T>;
}

export const desktop = {
  state: () =>
    invoke<DesktopState>("desktop_state").then((s) => {
      setShellServer(s.server_url);
      setShellImageKey(s.image_key);
      return s;
    }),
  /** Checks the server and remembers it; returns its meta document. */
  connect: (url: string) => invoke<unknown>("connect_server", { url }),
  disconnect: () => invoke<void>("disconnect_server"),
  setCloseToTray: (value: boolean) => invoke<void>("set_close_to_tray", { value }),
  setStartAtLogin: (value: boolean) => invoke<void>("set_start_at_login", { value }),
  setDockBadge: (value: boolean) => invoke<void>("set_dock_badge", { value }),
  setNotifications: (value: boolean) => invoke<void>("set_notifications", { value }),
  setTrayLabels: (labels: { open: string; quit: string; unread: string; refresh: string }) =>
    invoke<void>("set_tray_labels", { labels }),
  setMenuLabels: (labels: Record<string, string>) => invoke<void>("set_menu_labels", { labels }),
  takeDeepLinks: () => invoke<DeepLink[]>("take_deep_links"),
  /**
   * Saves the OPML export to Downloads; returns the file's path. `query`
   * takes `GET /api/v1/opml`'s options (folder, layout, rsshub).
   */
  exportOpml: (query: Record<string, string> = {}) => invoke<string>("export_opml", { query }),
  /**
   * Saves a file the page made to Downloads (allowed types only: json, opml,
   * xml, png, txt, csv, md); returns its path.
   */
  saveExport: async (blob: Blob, name: string) =>
    invoke<string>("save_export", new Uint8Array(await blob.arrayBuffer()), {
      headers: { "x-lumen-file-name": exportName(name) },
    }),
  /**
   * "Download your data": the shell fetches the account's export and
   * streams it to Downloads (it can be larger than what `api_request`
   * passes on). Returns the file's path; rejects with the server's
   * `{ status, error, message }` when it refuses.
   */
  exportData: (includeHidden: boolean) => invoke<string>("export_data", { includeHidden }),
  /**
   * Saves a picture's original (the lightbox's Download button) to
   * Downloads: the shell fetches it through the server's image proxy and
   * checks it is a picture. Returns the file's path.
   */
  saveImage: (url: string) => invoke<string>("save_image", { url }),
  checkUpdate: () => invoke<{ version: string; notes: string | null } | null>("check_update"),
  installUpdate: () => invoke<void>("install_update"),
};

/** Listens to an event the shell emits; returns a function that stops listening. */
export async function onShellEvent<T>(name: string, handler: (payload: T) => void): Promise<() => void> {
  const { listen } = await import("@tauri-apps/api/event");
  return listen<T>(name, (e) => handler(e.payload));
}

/**
 * Follows the `feed:` and `lumen://` links the shell hands the page: once
 * the listener is in place, it takes the ones that arrived earlier. Asking
 * first would lose a link that arrives in between: from that call on the
 * shell sends links as events, and nothing would be listening yet. Returns
 * a function that stops (a page that stops before it asked leaves the
 * links with the shell).
 */
export function listenDeepLinks(follow: (link: DeepLink) => void): () => void {
  let stopped = false;
  const listening = onShellEvent<DeepLink>("lumen://deeplink", follow);
  void listening
    .then(() => (stopped ? [] : desktop.takeDeepLinks()))
    .then((links) => {
      for (const link of links) follow(link);
    })
    .catch(() => {});
  return () => {
    stopped = true;
    void listening.then((stop) => stop()).catch(() => {});
  };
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

/**
 * Why the shell refused a server address, in the app's language: its own
 * text for an `http://` address on another computer, else the shell's
 * (English) reason inside a translated sentence.
 */
export function connectError(e: unknown): string {
  const reason = shellMessage(e);
  return reason === "needs_https" ? t("connect.needs_https") : t("connect.failed", { detail: reason });
}

/** The shell rejects with a plain (English) message; shown inside a translated sentence. */
export function shellMessage(e: unknown): string {
  return e instanceof Error ? e.message : String(e);
}
