// Can we reach the server? False after a request failed for lack of a
// connection or was answered from this device's cache (the service worker
// marks those `x-lumen-offline: 1`); true again after any real answer. The
// brand cell's live mark shows it.

import { createSignal } from "solid-js";

const startsOffline = typeof navigator !== "undefined" && navigator.onLine === false;
const [offline, setOffline] = createSignal(startsOffline);

export { offline };

/** Notes an answer: from the server, or from the device's cache. */
export function noteResponse(response: Response): void {
  setOffline(response.headers.get("x-lumen-offline") === "1");
}

/** Notes a request that couldn't reach the server. */
export function noteNetworkError(): void {
  setOffline(true);
}

if (typeof window !== "undefined") {
  window.addEventListener("offline", () => setOffline(true));
  // "online" only means a network is back; the next answer confirms the server.
}
