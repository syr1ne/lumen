// The page's side of the service worker (src/sw/sw.ts): register it in
// browsers (never in the desktop app, which talks to the server through the
// shell), tell it whose data it caches, and ask it to forget that data on
// sign-out.

import { isDesktop } from "../../api/transport";
import { notificationPath } from "../../sw/rules";

/** Whether this page may use a service worker at all. */
export function workerSupported(): boolean {
  return (
    import.meta.env.PROD &&
    !isDesktop() &&
    typeof navigator !== "undefined" &&
    "serviceWorker" in navigator &&
    typeof window !== "undefined" &&
    window.isSecureContext
  );
}

let navigateTo: ((url: string) => void) | undefined;

/** Where a notification click goes when Lumen is already open (set by the router). */
export function onWorkerNavigate(fn: ((url: string) => void) | undefined): void {
  navigateTo = fn;
}

let registered = false;

/** Registers the worker (scope `/`). Safe to call more than once. */
export function registerWorker(): void {
  if (registered || !workerSupported()) return;
  registered = true;
  const sw = navigator.serviceWorker;
  sw.addEventListener("message", (event: MessageEvent<{ type?: string; url?: unknown }>) => {
    if (event.data?.type !== "navigate") return;
    // Same origin only (`/\host` starts with "/" yet leads to another site).
    const path = notificationPath(event.data.url, location.origin);
    if (navigateTo) navigateTo(path);
    else location.assign(path);
  });
  // After the page has loaded: the worker's install fetches this build's files.
  const register = () => void sw.register("/sw.js", { scope: "/" }).catch(() => {});
  if (document.readyState === "complete") register();
  else window.addEventListener("load", register, { once: true });
}

function post(message: unknown): void {
  if (!workerSupported()) return;
  const send = (w: ServiceWorker | null | undefined) => w?.postMessage(message);
  send(navigator.serviceWorker.controller);
  // A worker that installed but doesn't control this page yet.
  void navigator.serviceWorker.getRegistration().then((r) => {
    if (r?.active && r.active !== navigator.serviceWorker.controller) send(r.active);
  });
}

/** The signed-in account: the worker drops another account's cached answers. */
export function claimCache(userId: number): void {
  post({ type: "owner", id: userId });
}

/** Forgets cached account data (sign-in, sign-out). */
export function clearCachedAccountData(): void {
  post({ type: "clear-api" });
}

/** The worker's registration, once active (for push and notifications). */
export async function workerRegistration(): Promise<ServiceWorkerRegistration | undefined> {
  if (!workerSupported()) return undefined;
  registerWorker();
  return navigator.serviceWorker.ready;
}
