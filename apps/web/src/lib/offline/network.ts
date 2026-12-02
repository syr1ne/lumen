// Can we reach the server? False after a request failed for lack of a
// connection or was answered from this device's cache (the service worker
// marks those `x-lumen-offline: 1`); true again after any real answer. The
// brand cell's live mark shows it.

import { createSignal } from "solid-js";

const startsOffline = typeof navigator !== "undefined" && navigator.onLine === false;
const [offline, setOffline] = createSignal(startsOffline);

export { offline };

/** Something was answered from the device, or not at all, since `takeMissed` last asked. */
let missed = startsOffline;

/** Notes an answer: from the server, or from the device's cache. */
export function noteResponse(response: Response): void {
  const fromDevice = response.headers.get("x-lumen-offline") === "1";
  if (fromDevice) missed = true;
  setOffline(fromDevice);
}

/** Notes a request that couldn't reach the server. */
export function noteNetworkError(): void {
  missed = true;
  setOffline(true);
}

/**
 * Whether anything was answered from the device's copy (or failed) since
 * the last call: what the page shows may be old, and is worth loading
 * again once the server answers. Resets it.
 */
export function takeMissed(): boolean {
  const was = missed;
  missed = false;
  return was;
}

if (typeof window !== "undefined") {
  window.addEventListener("offline", () => setOffline(true));
  // "online" only means a network is back; the next answer confirms the server.
}
