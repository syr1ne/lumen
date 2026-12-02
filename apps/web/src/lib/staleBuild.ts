// A lazy chunk of the build this page started with can be gone: the server
// was upgraded while the page was open (build files are named by their
// hash; the server answers 404 for one that is gone, and the service worker
// keeps only the build it was installed with). Vite then fires
// `vite:preloadError`, and the page reloads to get the new build instead of
// a broken screen. At most once a minute per tab (sessionStorage), so a
// chunk that is missing for another reason can't make it reload forever.

const KEY = "lumen:stale-build-reload";
const AGAIN_AFTER = 60_000;

interface Options {
  target?: Pick<EventTarget, "addEventListener">;
  storage?: () => Pick<Storage, "getItem" | "setItem">;
  reload?: () => void;
  now?: () => number;
}

/** Whether to reload now (and notes it): not when it did less than a minute ago, or can't tell. */
export function mayReload(storage: () => Pick<Storage, "getItem" | "setItem">, now: number): boolean {
  try {
    const store = storage();
    const last = Number(store.getItem(KEY));
    if (last && now - last < AGAIN_AFTER) return false;
    store.setItem(KEY, String(now));
    return true;
  } catch {
    // Blocked site data: without the note, a reload could loop.
    return false;
  }
}

/** Reloads the page once when a lazy chunk fails to load. */
export function reloadOnStaleBuild(opts: Options = {}): void {
  const target = opts.target ?? window;
  const storage = opts.storage ?? (() => sessionStorage);
  const reload = opts.reload ?? (() => location.reload());
  const now = opts.now ?? Date.now;
  target.addEventListener("vite:preloadError", () => {
    if (mayReload(storage, now())) reload();
  });
}
