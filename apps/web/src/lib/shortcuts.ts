// Keyboard shortcuts: single keys ("j"), modified keys ("mod+k", "shift+a";
// mod is ⌘ on Apple platforms and Ctrl elsewhere) and two-key sequences
// ("g s"). Keys typed into a text field are left alone unless they use mod,
// and nothing runs while a dialog is open (its own keys, like Escape, win).

export interface Shortcut {
  keys: string;
  run: () => void;
}

const isApple = typeof navigator !== "undefined" && /Mac|iPhone|iPad/.test(navigator.platform);

/** The canonical name of a key press, e.g. "j", "shift+a", "mod+k", "?", "escape". */
export function keyName(
  e: Pick<KeyboardEvent, "key" | "metaKey" | "ctrlKey" | "altKey" | "shiftKey">,
): string {
  const key = e.key.toLowerCase();
  const mod = isApple ? e.metaKey : e.ctrlKey;
  const parts: string[] = [];
  if (mod) parts.push("mod");
  if (e.altKey) parts.push("alt");
  // Shift is part of punctuation like "?" already; only name it for letters
  // and named keys.
  if (e.shiftKey && (/^[a-z]$/.test(key) || e.key.length > 1)) parts.push("shift");
  parts.push(key);
  return parts.join("+");
}

/** How to show a binding to people ("mod+k" → "⌘K" or "Ctrl+K"). */
export function displayKeys(keys: string): string {
  return keys
    .split(" ")
    .map((chord) =>
      chord
        .split("+")
        .map((p) => {
          if (p === "mod") return isApple ? "⌘" : "Ctrl";
          if (p === "shift") return isApple ? "⇧" : "Shift";
          if (p === "alt") return isApple ? "⌥" : "Alt";
          if (p === "escape") return "Esc";
          if (p === "enter") return "↵";
          return p.length === 1 ? p.toUpperCase() : p;
        })
        .join(isApple ? "" : "+"),
    )
    .join(" ");
}

function typing(target: EventTarget | null): boolean {
  if (!(target instanceof HTMLElement)) return false;
  return target.isContentEditable || ["INPUT", "TEXTAREA", "SELECT"].includes(target.tagName);
}

/**
 * Matches key presses against bindings. A first key that starts a sequence
 * waits up to a second for the next.
 */
export class ShortcutMatcher {
  private pending: string | undefined;
  private pendingAt = 0;

  constructor(private readonly bindings: () => readonly Shortcut[]) {}

  /** Returns the binding to run for this press, if any. */
  press(name: string, now: number = Date.now()): Shortcut | undefined {
    const list = this.bindings();
    if (this.pending && now - this.pendingAt < 1000) {
      const seq = `${this.pending} ${name}`;
      this.pending = undefined;
      const hit = list.find((b) => b.keys === seq);
      if (hit) return hit;
    }
    this.pending = undefined;
    if (list.some((b) => b.keys.startsWith(`${name} `))) {
      this.pending = name;
      this.pendingAt = now;
      return undefined;
    }
    return list.find((b) => b.keys === name);
  }
}

/** Listens on the document; returns a function that stops listening. */
export function installShortcuts(bindings: () => readonly Shortcut[]): () => void {
  const matcher = new ShortcutMatcher(bindings);
  const onKey = (e: KeyboardEvent) => {
    if (e.isComposing || e.defaultPrevented || document.querySelector("dialog[open]")) return;
    const name = keyName(e);
    if (typing(e.target) && !name.startsWith("mod+")) return;
    const hit = matcher.press(name);
    if (hit) {
      e.preventDefault();
      hit.run();
    }
  };
  document.addEventListener("keydown", onKey);
  return () => document.removeEventListener("keydown", onKey);
}
