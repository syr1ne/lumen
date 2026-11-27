// Commands whose work belongs to a component (the reader's full-text toggle,
// for one). The component provides the handler while it is mounted; the
// command runs it, or says why it can't.

import { onCleanup } from "solid-js";

const handlers = new Map<string, () => void>();

/** Lets a mounted component do a command's work (call it during setup). */
export function provideCommand(id: string, run: () => void): void {
  handlers.set(id, run);
  onCleanup(() => {
    if (handlers.get(id) === run) handlers.delete(id);
  });
}

/** Runs a provided handler; false when nothing provides it right now. */
export function runProvided(id: string): boolean {
  const run = handlers.get(id);
  run?.();
  return run !== undefined;
}
