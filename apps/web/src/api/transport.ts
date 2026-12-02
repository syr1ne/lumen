// How requests reach the server. In a browser: `fetch` on the same origin,
// authenticated by the HttpOnly session cookie. In the desktop shell: one
// Tauri command, `api_request`, and Rust performs the request with the
// device token from the OS keychain (the token never reaches JavaScript).

/** A `fetch`-compatible function. */
export type Transport = (request: Request) => Promise<Response>;

/** The subset of the request the desktop shell forwards. */
interface ShellRequest {
  method: string;
  /** Path and query, e.g. `/api/v1/entries?unread=true`. */
  path: string;
  headers: Record<string, string>;
  body: string | null;
}

interface ShellResponse {
  status: number;
  headers: Record<string, string>;
  body: string;
}

type Invoke = (
  command: string,
  args: Record<string, unknown> | Uint8Array,
  options?: { headers: Record<string, string> },
) => Promise<unknown>;

interface TauriWindow {
  __TAURI_INTERNALS__?: {
    invoke: Invoke;
    /** Builds a custom URI scheme's address the way the platform needs it. */
    convertFileSrc?: (path: string, protocol: string) => string;
  };
}

/** The Tauri `invoke`, when running inside the desktop shell. */
export function shellInvoke(): Invoke | undefined {
  if (typeof window === "undefined") return undefined;
  return (window as unknown as TauriWindow).__TAURI_INTERNALS__?.invoke;
}

export function isDesktop(): boolean {
  return shellInvoke() !== undefined;
}

/**
 * The root address of a URI scheme the desktop shell serves (e.g. its
 * `lumen-image:` pictures): `<scheme>://localhost/` on macOS and Linux,
 * `http://<scheme>.localhost/` on Windows, as Tauri builds it. Undefined in
 * browsers.
 */
export function shellSchemeBase(scheme: string): string | undefined {
  if (!isDesktop()) return undefined;
  const convert = (window as unknown as TauriWindow).__TAURI_INTERNALS__?.convertFileSrc;
  if (convert) return convert("", scheme);
  const windows = typeof navigator !== "undefined" && /Windows/i.test(navigator.userAgent);
  return windows ? `http://${scheme}.localhost/` : `${scheme}://localhost/`;
}

let serverOrigin: string | undefined;

/**
 * Remembers the desktop shell's server (from `desktop_state`), so code that
 * builds addresses synchronously can reach it. Switching servers reloads
 * the page.
 */
export function setShellServer(url: string | null | undefined): void {
  try {
    const u = url ? new URL(url) : undefined;
    serverOrigin = u && /^https?:$/.test(u.protocol) ? u.origin : undefined;
  } catch {
    serverOrigin = undefined;
  }
}

/** The desktop shell's server origin (`https://reader.example.com`); undefined in browsers. */
export function shellServerOrigin(): string | undefined {
  return isDesktop() ? serverOrigin : undefined;
}

let imageKey: string | undefined;

/**
 * Remembers the key the shell's `lumen-image:` addresses carry (from
 * `desktop_state`; a new one each launch). Only this page has it, not the
 * frames inside it, so they can't use the shell's image proxy.
 */
export function setShellImageKey(key: string | null | undefined): void {
  imageKey = key || undefined;
}

/** The key for the shell's `lumen-image:` addresses; undefined in browsers. */
export function shellImageKey(): string | undefined {
  return isDesktop() ? imageKey : undefined;
}

const browserTransport: Transport = (request) => fetch(new Request(request, { credentials: "same-origin" }));

/** A transport that sends every request through the desktop shell. */
export function shellTransport(invoke: Invoke): Transport {
  return async (request) => {
    const url = new URL(request.url);
    const headers: Record<string, string> = {};
    request.headers.forEach((value, key) => {
      headers[key] = value;
    });
    const body = request.method === "GET" || request.method === "HEAD" ? null : await request.text();
    const reply = (await invoke("api_request", {
      request: {
        method: request.method,
        path: url.pathname + url.search,
        headers,
        body,
      } satisfies ShellRequest,
    })) as ShellResponse;
    // 204 and 304 responses can't carry a body.
    const empty = reply.status === 204 || reply.status === 304;
    return new Response(empty ? null : reply.body, { status: reply.status, headers: reply.headers });
  };
}

export function defaultTransport(): Transport {
  const invoke = shellInvoke();
  return invoke ? shellTransport(invoke) : browserTransport;
}
