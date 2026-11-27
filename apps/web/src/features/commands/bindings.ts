// People's own keys for commands (Settings › Shortcuts), on top of the
// registry's defaults. Kept as one preference, `shortcuts`: command id → its
// keys. Every change goes through lib/shortcuts.ts, which never saves a
// conflict.

import { createSignal } from "solid-js";
import {
  type BindResult,
  bindKeys,
  effectiveKeys,
  type Overrides,
  parseOverrides,
  resetKeys,
  type Shortcut,
  unbindKey,
} from "../../lib/shortcuts";
import { readPref, writePref } from "../../lib/storage";
import { COMMAND_DEFS, type CommandDef, type Pane } from "./registry";

const PREF = "shortcuts";

const [overrides, setOverridesSignal] = createSignal<Overrides>(parseOverrides(readPref(PREF)));

export { overrides };

function save(next: Overrides): void {
  setOverridesSignal(next);
  writePref(PREF, next);
}

/** The keys a command answers to now (custom, else default). */
export function keysOf(def: CommandDef): readonly string[] {
  return effectiveKeys(def, overrides());
}

export function isCustom(id: string): boolean {
  return id in overrides();
}

/** Saves the result when it has no conflict; returns it either way. */
function commit(result: BindResult): BindResult {
  if (result.ok) save(result.overrides);
  return result;
}

export function bind(id: string, index: number | undefined, keys: string, mode?: "replace" | "swap") {
  return commit(bindKeys(COMMAND_DEFS, overrides(), id, index, keys, mode));
}

export function unbind(id: string, index: number): void {
  save(unbindKey(COMMAND_DEFS, overrides(), id, index));
}

export function reset(id: string, mode?: "replace") {
  return commit(resetKeys(COMMAND_DEFS, overrides(), id, mode));
}

export function resetAll(): void {
  save({});
}

/** Every key of every command (custom or default) that works in `pane`. */
export function shortcutsFor(
  commands: readonly (CommandDef & { run: () => void })[],
  pane: Pane,
  custom: Overrides = overrides(),
): Shortcut[] {
  return commands.flatMap((c) =>
    c.pane && c.pane !== pane
      ? []
      : effectiveKeys(c, custom).map((keys) => ({
          keys,
          run: c.run,
          dialog: c.dialog,
          anywhere: c.anywhere,
        })),
  );
}
