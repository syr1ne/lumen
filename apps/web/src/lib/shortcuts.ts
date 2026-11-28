// Keyboard shortcuts: single keys ("j"), modified keys ("mod+k", "shift+a";
// mod is ⌘ on Apple platforms and Ctrl elsewhere) and two-key sequences
// ("g s"). Bindings are data: the command registry gives each command its
// default keys, people can rebind them (with conflict checks, below), and
// one matcher dispatches them.
//
// Keys typed into a text field are left alone unless the binding says it
// works there (⌘K). While a dialog is open only the dialog's own toggle key
// runs (⌘K closes the palette, ? the help sheet); everything else is the
// dialog's.

export interface Shortcut {
  keys: string;
  run: () => void;
  /** Also runs while the open dialog matches this selector (its own toggle key). */
  dialog?: string | undefined;
  /** Also runs while typing in a text field (⌘ chords only). */
  anywhere?: boolean | undefined;
}

const isApple = typeof navigator !== "undefined" && /Mac|iPhone|iPad/.test(navigator.platform);

const ALIASES: Record<string, string> = {
  " ": "space",
  spacebar: "space",
  esc: "escape",
  return: "enter",
  up: "arrowup",
  down: "arrowdown",
  left: "arrowleft",
  right: "arrowright",
  del: "delete",
  cmd: "mod",
  command: "mod",
  control: "ctrl",
  option: "alt",
};
/** Modifiers in the order they're written. */
const MODIFIERS = ["mod", "ctrl", "meta", "alt", "shift"];
const MODIFIER_KEYS = new Set([
  "shift",
  "ctrl",
  "control",
  "alt",
  "meta",
  "os",
  "capslock",
  "dead",
  "process",
]);

/** A chord's modifiers (in writing order) and key. */
function parseChord(chord: string): { mods: string[]; key: string } {
  const raw = chord.trim().toLowerCase();
  // The "+" key itself: "+" or "shift++".
  const plus = raw === "+" || raw.endsWith("++");
  const parts = raw.split("+").filter(Boolean);
  const key = plus ? "+" : (parts.pop() ?? "");
  const mods = new Set(parts.map((p) => ALIASES[p] ?? p));
  return { mods: MODIFIERS.filter((m) => mods.has(m)), key: ALIASES[key] ?? key };
}

/** One chord in canonical form ("Shift+Mod+C" → "mod+shift+c"). */
function normalizeChord(chord: string): string {
  const { mods, key } = parseChord(chord);
  return [...mods, key].join("+");
}

/** A binding in canonical form: chords separated by one space. */
export function normalizeKeys(keys: string): string {
  return keys.trim().split(/\s+/).filter(Boolean).map(normalizeChord).join(" ");
}

/** The canonical name of a key press, e.g. "j", "shift+a", "mod+k", "?", "escape", "space". */
export function keyName(
  e: Pick<KeyboardEvent, "key" | "metaKey" | "ctrlKey" | "altKey" | "shiftKey"> & { code?: string },
): string {
  let key = e.key.toLowerCase();
  // With Alt, macOS types another character (Alt+S = "ß"): use the physical key.
  if (e.altKey && e.code) {
    const m = /^(?:Key([A-Z])|Digit(\d))$/.exec(e.code);
    if (m) key = (m[1] ?? m[2] ?? key).toLowerCase();
  }
  key = ALIASES[key] ?? key;
  const parts: string[] = [];
  if (isApple ? e.metaKey : e.ctrlKey) parts.push("mod");
  if (isApple && e.ctrlKey) parts.push("ctrl");
  if (!isApple && e.metaKey) parts.push("meta");
  if (e.altKey) parts.push("alt");
  // Shift is part of punctuation like "?" already; only name it for letters
  // and named keys.
  if (e.shiftKey && (/^[a-z]$/.test(key) || key.length > 1)) parts.push("shift");
  parts.push(key);
  return parts.join("+");
}

/** Whether a key name is only a modifier being pressed (Shift, ⌘…). */
export function isModifierOnly(name: string): boolean {
  return MODIFIER_KEYS.has(name.split("+").pop() ?? "");
}

const NAMED: Record<string, [apple: string, other: string]> = {
  mod: ["⌘", "Ctrl"],
  ctrl: ["⌃", "Ctrl"],
  meta: ["⌘", "Win"],
  shift: ["⇧", "Shift"],
  alt: ["⌥", "Alt"],
  escape: ["Esc", "Esc"],
  enter: ["↵", "Enter"],
  space: ["Space", "Space"],
  tab: ["⇥", "Tab"],
  backspace: ["⌫", "Backspace"],
  delete: ["⌦", "Del"],
  arrowup: ["↑", "↑"],
  arrowdown: ["↓", "↓"],
  arrowleft: ["←", "←"],
  arrowright: ["→", "→"],
};

/** How to show one chord ("mod+k" → "⌘K" or "Ctrl+K"). */
export function displayChord(chord: string, apple: boolean = isApple): string {
  const { mods, key } = parseChord(chord);
  const shown = [...mods, key].map((p) => {
    const named = NAMED[p];
    if (named) return apple ? named[0] : named[1];
    return p.length === 1 ? p.toUpperCase() : `${p.charAt(0).toUpperCase()}${p.slice(1)}`;
  });
  return shown.join(apple ? "" : "+");
}

/** How to show a binding: chords joined by spaces ("g s" → "G S"). */
export function displayKeys(keys: string, apple: boolean = isApple): string {
  return chordsOf(keys)
    .map((c) => displayChord(c, apple))
    .join(" ");
}

/** The chords of a binding ("g s" → ["g", "s"]). */
export function chordsOf(keys: string): string[] {
  return normalizeKeys(keys).split(" ").filter(Boolean);
}

// ── Rebinding ─────────────────────────────────────────────────────────────

/** What the rebinding rules need to know about a command. */
interface BindingDef {
  id: string;
  keys: readonly string[];
  /** The pane the keys work in; none means everywhere. */
  pane?: string | undefined;
}

/** Command id → its keys, for commands people rebound (an empty list unbinds). */
export type Overrides = Readonly<Record<string, readonly string[]>>;

export interface Conflict {
  /** The other command. */
  id: string;
  /** Its keys that clash. */
  keys: string[];
}

export type BindResult =
  | { ok: true; overrides: Overrides }
  | {
      ok: false;
      conflicts: Conflict[];
      /** Whether "swap" can resolve it (the other command takes the replaced key). */
      canSwap: boolean;
    };

export function effectiveKeys(def: BindingDef, overrides: Overrides): readonly string[] {
  return overrides[def.id] ?? def.keys;
}

/** Equal bindings clash, and so do "g" and "g s" (the first would never wait for the second). */
export function keysClash(a: string, b: string): boolean {
  const x = chordsOf(a);
  const y = chordsOf(b);
  const n = Math.min(x.length, y.length);
  if (n === 0) return false;
  for (let i = 0; i < n; i++) if (x[i] !== y[i]) return false;
  return true;
}

/** Keys of commands in different panes never meet; pane-less ones meet all. */
function panesOverlap(a: string | undefined, b: string | undefined): boolean {
  return a === undefined || b === undefined || a === b;
}

/** Other commands whose keys clash with `keys` for command `id`. */
export function findConflicts(
  defs: readonly BindingDef[],
  overrides: Overrides,
  id: string,
  keys: readonly string[],
): Conflict[] {
  const self = defs.find((d) => d.id === id);
  const out: Conflict[] = [];
  for (const other of defs) {
    if (other.id === id || !panesOverlap(self?.pane, other.pane)) continue;
    const clash = effectiveKeys(other, overrides).filter((k) => keys.some((mine) => keysClash(mine, k)));
    if (clash.length > 0) out.push({ id: other.id, keys: [...clash] });
  }
  return out;
}

/** Every clashing pair in a set of bindings (none, for a valid set). */
export function allConflicts(defs: readonly BindingDef[], overrides: Overrides): [string, string][] {
  const pairs: [string, string][] = [];
  for (const d of defs) {
    for (const c of findConflicts(defs, overrides, d.id, effectiveKeys(d, overrides))) {
      if (d.id < c.id) pairs.push([d.id, c.id]);
    }
  }
  return pairs;
}

const same = (a: readonly string[], b: readonly string[]) =>
  a.length === b.length && a.every((k, i) => k === b[i]);

/** Stores `keys` for `id`, dropping the override when it equals the defaults. */
function withKeys(defs: readonly BindingDef[], overrides: Overrides, id: string, keys: string[]): Overrides {
  const unique = [...new Set(keys)];
  const def = defs.find((d) => d.id === id);
  const next: Record<string, readonly string[]> = { ...overrides };
  if (def && same(unique, def.keys.map(normalizeKeys))) delete next[id];
  else next[id] = unique;
  return next;
}

/**
 * Applies new keys for `id` (`next`), resolving clashes as asked: "replace"
 * takes the keys away from the other commands, "swap" gives them `freed`
 * (the key this one gave up). Never returns a set with a conflict.
 */
function apply(
  defs: readonly BindingDef[],
  overrides: Overrides,
  id: string,
  next: string[],
  mode: "replace" | "swap" | undefined,
  freed: string | undefined,
): BindResult {
  const conflicts = findConflicts(defs, overrides, id, next);
  let result = withKeys(defs, overrides, id, next);
  const resolve = (how: "replace" | "swap") => {
    let out = result;
    for (const c of conflicts) {
      const def = defs.find((d) => d.id === c.id);
      if (!def) continue;
      const kept = effectiveKeys(def, out).flatMap((k) =>
        c.keys.includes(k) ? (how === "swap" && freed ? [freed] : []) : [k],
      );
      out = withKeys(defs, out, c.id, kept);
    }
    return out;
  };
  const swapped = freed ? resolve("swap") : undefined;
  const canSwap = swapped !== undefined && allConflicts(defs, swapped).length === 0;
  if (conflicts.length > 0) {
    if (mode === "replace") result = resolve("replace");
    else if (mode === "swap" && canSwap && swapped) result = swapped;
    else return { ok: false, conflicts, canSwap };
  }
  if (allConflicts(defs, result).length > 0) return { ok: false, conflicts, canSwap: false };
  return { ok: true, overrides: result };
}

/**
 * Binds `keys` to command `id`: in place of its key at `index`, or as an
 * extra key when `index` is undefined.
 */
export function bindKeys(
  defs: readonly BindingDef[],
  overrides: Overrides,
  id: string,
  index: number | undefined,
  keys: string,
  mode?: "replace" | "swap",
): BindResult {
  const def = defs.find((d) => d.id === id);
  if (!def) return { ok: true, overrides };
  const wanted = normalizeKeys(keys);
  const current = effectiveKeys(def, overrides).map(normalizeKeys);
  const freed = index === undefined ? undefined : current[index];
  const next = [...current];
  if (index === undefined || index >= next.length) next.push(wanted);
  else next[index] = wanted;
  return apply(defs, overrides, id, next, mode, freed !== wanted ? freed : undefined);
}

/** Removes the key at `index` from command `id` (it may end up with none). */
export function unbindKey(
  defs: readonly BindingDef[],
  overrides: Overrides,
  id: string,
  index: number,
): Overrides {
  const def = defs.find((d) => d.id === id);
  if (!def) return overrides;
  const next = effectiveKeys(def, overrides).filter((_, i) => i !== index);
  return withKeys(defs, overrides, id, [...next]);
}

/** Back to the default keys; another command may hold one of them now. */
export function resetKeys(
  defs: readonly BindingDef[],
  overrides: Overrides,
  id: string,
  mode?: "replace",
): BindResult {
  const def = defs.find((d) => d.id === id);
  if (!def) return { ok: true, overrides };
  const rest: Record<string, readonly string[]> = { ...overrides };
  delete rest[id];
  return apply(defs, rest, id, def.keys.map(normalizeKeys), mode, undefined);
}

/** Reads stored overrides, keeping only well-formed entries. */
export function parseOverrides(raw: unknown): Overrides {
  if (!raw || typeof raw !== "object" || Array.isArray(raw)) return {};
  const out: Record<string, string[]> = {};
  for (const [id, keys] of Object.entries(raw)) {
    if (Array.isArray(keys) && keys.every((k) => typeof k === "string")) {
      out[id] = keys.map(normalizeKeys).filter(Boolean);
    }
  }
  return out;
}

// ── Matching ──────────────────────────────────────────────────────────────

/**
 * Matches key presses against bindings. A first key that starts a sequence
 * waits up to a second for the next.
 */
export class ShortcutMatcher {
  private pending: string | undefined;
  private pendingAt = 0;

  constructor(private readonly bindings: () => readonly Shortcut[]) {}

  /** Returns the binding to run for this press, if any. */
  press(
    name: string,
    now: number = Date.now(),
    list: readonly Shortcut[] = this.bindings(),
  ): Shortcut | undefined {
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

function typing(target: EventTarget | null): boolean {
  if (!(target instanceof HTMLElement)) return false;
  return target.isContentEditable || ["INPUT", "TEXTAREA", "SELECT"].includes(target.tagName);
}

/** Elements where Enter and Space already do something (press, follow, open). */
const INTERACTIVE = "button, a[href], summary, select, input, textarea, [role=button], [role=option]";

interface InstallOptions {
  /** Enter and Space on this element are ours even though it is a link or button. */
  claim?: (target: HTMLElement) => boolean;
}

/**
 * Whether a key belongs to an input method's composition (Chinese,
 * Japanese): Enter confirms a candidate, Escape cancels one. Safari and
 * WKWebView report the confirming Enter with `isComposing` false and
 * keyCode 229.
 */
export function composing(e: KeyboardEvent): boolean {
  return e.isComposing || e.keyCode === 229;
}

/** Listens on the document; returns a function that stops listening. */
export function installShortcuts(
  bindings: () => readonly Shortcut[],
  options: InstallOptions = {},
): () => void {
  const matcher = new ShortcutMatcher(bindings);
  const onKey = (e: KeyboardEvent) => {
    if (composing(e) || e.defaultPrevented) return;
    // AltGr (reported as Ctrl+Alt on Windows) types a character: "ś" isn't ⌘⌥S.
    if (e.getModifierState?.("AltGraph")) return;
    const name = keyName(e);
    if (isModifierOnly(name)) return;
    const target = e.target instanceof HTMLElement ? e.target : undefined;
    // Tab moves focus, unless nothing has it; Enter and Space press what has it.
    if ((name === "tab" || name === "shift+tab") && target && target !== document.body) return;
    if (
      (name === "enter" || name === "space") &&
      target?.closest(INTERACTIVE) &&
      !(options.claim?.(target) ?? false)
    )
      return;
    // The top dialog: the one with the focus (a modal keeps it), not the
    // last in the page (the lightbox over quick look comes before it).
    const dialogs = document.querySelectorAll("dialog[open]");
    const dialog = document.activeElement?.closest("dialog[open]") ?? dialogs[dialogs.length - 1];
    const inField = typing(e.target);
    const list = bindings().filter(
      (b) =>
        (!dialog || (b.dialog !== undefined && dialog.matches(b.dialog))) &&
        // Only ⌘ chords can work in a text field: plain keys are typing.
        (!inField || (b.anywhere && b.keys.startsWith("mod+"))),
    );
    if (list.length === 0) return;
    const hit = matcher.press(name, Date.now(), list);
    if (hit) {
      e.preventDefault();
      hit.run();
    }
  };
  document.addEventListener("keydown", onKey);
  return () => document.removeEventListener("keydown", onKey);
}
