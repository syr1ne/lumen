// System notifications for rules' "notify me" (legacy notifications.rs).
//
// - A focused Lumen shows a toast.
// - In a browser, with the tab in the background and notifications allowed,
//   a system notification instead; a click focuses the tab and opens the
//   entry. When this browser has push on, the service worker shows the push
//   (sent by the server) and the page doesn't, so it never shows twice.
// - The desktop app shows native notifications itself (apps/desktop), so
//   the page only shows toasts there.

import { createSignal } from "solid-js";
import { api, unwrap } from "../api/client";
import { isDesktop } from "../api/transport";
import { clearCachedAccountData, workerSupported } from "./offline/worker";

export type Permission = "granted" | "denied" | "default" | "unsupported";

function readPermission(): Permission {
  if (isDesktop() || typeof Notification === "undefined") return "unsupported";
  return Notification.permission;
}

const [permission, setPermission] = createSignal<Permission>(readPermission());

/** The browser's notification permission, kept current. */
export { permission };

/** Reads the permission again (the user may have changed it in the browser's settings). */
export function refreshPermission(): Permission {
  const p = readPermission();
  setPermission(p);
  return p;
}

/** Asks the browser (only from a click: browsers ignore other requests). */
export async function requestPermission(): Promise<Permission> {
  if (readPermission() === "unsupported") return "unsupported";
  try {
    setPermission(await Notification.requestPermission());
  } catch {
    refreshPermission();
  }
  return permission();
}

/** Whether this browser can receive pushes with Lumen closed. */
export function pushSupported(): boolean {
  return workerSupported() && typeof window !== "undefined" && "PushManager" in window;
}

/** This browser's push subscription, if push is on. */
export async function pushSubscription(): Promise<PushSubscription | null> {
  if (!pushSupported()) return null;
  try {
    const reg = await navigator.serviceWorker.getRegistration();
    return (await reg?.pushManager.getSubscription()) ?? null;
  } catch {
    return null;
  }
}

export interface NotifyEvent {
  title: string;
  body: string;
  /** A path inside Lumen. */
  url: string;
  tag: string;
}

/**
 * Shows a system notification when Lumen is in the background; returns
 * false when the page should show a toast instead.
 */
export async function showSystemNotification(n: NotifyEvent, open: (url: string) => void): Promise<boolean> {
  if (isDesktop() || typeof document === "undefined" || document.visibilityState !== "hidden") return false;
  if (refreshPermission() !== "granted") return false;
  // The server pushes it to this browser; the service worker shows it.
  if (await pushSubscription()) return true;
  try {
    const reg = workerSupported() ? await navigator.serviceWorker.getRegistration() : undefined;
    if (reg?.active) {
      await reg.showNotification(n.title, { body: n.body, tag: n.tag, data: { url: n.url } });
      return true;
    }
    const note = new Notification(n.title, { body: n.body, tag: n.tag });
    note.onclick = () => {
      window.focus();
      open(n.url);
      note.close();
    };
    return true;
  } catch {
    return false;
  }
}

/** Turns push off for this browser: on the server and in the browser. */
export async function turnOffPushHere(): Promise<void> {
  const sub = await pushSubscription();
  if (!sub) return;
  await unwrap(api.POST("/api/v1/push/unsubscribe", { body: { endpoint: sub.endpoint } })).catch(() => {});
  await sub.unsubscribe().catch(() => false);
}

/** Before signing out: no more pushes here, and no cached account data. */
export async function leaveThisDevice(): Promise<void> {
  await turnOffPushHere().catch(() => {});
  clearCachedAccountData();
}
