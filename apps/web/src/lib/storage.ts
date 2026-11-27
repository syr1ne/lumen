// Per-device preferences in localStorage. Storage can be missing or throw
// (private windows, blocked site data), so every access is guarded and the
// app works without it.

const PREFIX = "lumen.";

export function readPref(name: string): unknown {
  try {
    const raw = globalThis.localStorage?.getItem(PREFIX + name);
    return raw == null ? undefined : (JSON.parse(raw) as unknown);
  } catch {
    return undefined;
  }
}

export function writePref(name: string, value: unknown): void {
  try {
    globalThis.localStorage?.setItem(PREFIX + name, JSON.stringify(value));
  } catch {
    // Not saved; the in-memory value still applies for this session.
  }
}
