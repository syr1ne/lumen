// A lazy chunk of the build this page started with can be gone: the server
// was upgraded while the page was open (build files are named by their
// hash; the server answers 404 for one that is gone, and the service worker
// keeps only the build it was installed with). Vite then fires
// `vite:preloadError`, and the page reloads to get the new build instead of
// a broken screen.
//
// Vite fires it for any failed lazy load, though: offline, a 502, a dropped
// connection. Reloading then would lose what is open (and offline, maybe
// the page), so the page reloads only when the build is really gone: online,
// and the server answers 404 for the file that failed (or, when the browser
// doesn't name it, its page no longer loads this build's entry script).
// Otherwise the load fails as usual: the part shows nothing and says why
// (lib/lazyPart.ts), or the caller shows its error. At most once a minute
// per tab (sessionStorage), so a chunk missing for another reason can't
// make it reload forever.

const KEY = "lumen:stale-build-reload";
const AGAIN_AFTER = 60_000;

type Fetch = (input: string, init?: RequestInit) => Promise<Pick<Response, "ok" | "status" | "text">>;

interface Options {
  target?: Pick<EventTarget, "addEventListener">;
  storage?: () => Pick<Storage, "getItem" | "setItem">;
  reload?: () => void;
  now?: () => number;
  /** Whether the browser thinks it is online. */
  online?: () => boolean;
  fetch?: Fetch;
  /** This page's address (the origin build files are checked on). */
  origin?: () => string;
  /** The path of the script this page started from: names the build it runs. */
  entry?: () => string | undefined;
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

/**
 * The file a failed lazy load names, when the browser says (Chrome and
 * Firefox name the module, Vite the stylesheet it couldn't preload; Safari
 * names none).
 */
export function failedFileOf(error: unknown): string | undefined {
  const text = error instanceof Error ? error.message : typeof error === "string" ? error : "";
  return /(https?:\/\/[^\s"'<>]+|\/assets\/[^\s"'<>]+)/.exec(text)?.[1];
}

/**
 * Whether the build this page runs is gone from the server: online, and the
 * file that failed is a 404 there (or, unnamed, the server's page no longer
 * loads this page's entry script). An error, another status, or offline:
 * not gone (a network problem, not an upgrade).
 */
export async function buildIsGone(
  error: unknown,
  opts: { online: () => boolean; fetch: Fetch; origin: string; entry: () => string | undefined },
): Promise<boolean> {
  if (!opts.online()) return false;
  try {
    const named = failedFileOf(error);
    if (named) {
      const file = new URL(named, opts.origin);
      if (file.origin !== new URL(opts.origin).origin) return false;
      const answer = await opts.fetch(file.href, { method: "HEAD", cache: "no-store" });
      return answer.status === 404;
    }
    const entry = opts.entry();
    if (!entry) return false;
    const page = await opts.fetch(new URL("/", opts.origin).href, {
      cache: "no-store",
      headers: { accept: "text/html" },
    });
    return page.ok && !(await page.text()).includes(entry);
  } catch {
    return false;
  }
}

/** The path of the module script this page started from. */
function entryScript(): string | undefined {
  const src = document.querySelector<HTMLScriptElement>('script[type="module"][src]')?.src;
  return src ? new URL(src).pathname : undefined;
}

/** Reloads the page once when a lazy chunk fails to load because the build is gone. */
export function reloadOnStaleBuild(opts: Options = {}): void {
  const target = opts.target ?? window;
  const storage = opts.storage ?? (() => sessionStorage);
  const reload = opts.reload ?? (() => location.reload());
  const now = opts.now ?? Date.now;
  const check = {
    online: opts.online ?? (() => navigator.onLine),
    fetch: opts.fetch ?? ((input: string, init?: RequestInit) => fetch(input, init)),
    origin: (opts.origin ?? (() => location.href))(),
    entry: opts.entry ?? entryScript,
  };
  target.addEventListener("vite:preloadError", (event) => {
    // Not prevented: Vite would then answer the import with nothing, and
    // the caller would fail on that instead of on the real error.
    const error = (event as Event & { payload?: unknown }).payload;
    void buildIsGone(error, check).then((gone) => {
      if (gone && mayReload(storage, now())) reload();
    });
  });
}
