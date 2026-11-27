// Commands from the desktop app's native menu (apps/desktop/src/menu.rs).
// The shell emits `lumen://command` with a command id; we run it like a
// shortcut would. The reader owns the commands (they need its state), so
// a command that arrives elsewhere (Settings, say) opens the reader first
// and runs once it's there. Navigation-only commands go straight to their
// page.

import { onShellEvent } from "../../api/desktop";
import { COMMANDS, type CommandId } from "./registry";

/** Commands only the desktop app sends (not in the registry). */
export type ShellOnly = "desktop.switch_server";

export type ShellCommand = { kind: "command"; id: CommandId } | { kind: "shell"; id: ShellOnly };

const IDS = new Set<string>(COMMANDS.map((c) => c.id));
const SHELL_ONLY = new Set<string>(["desktop.switch_server"] satisfies ShellOnly[]);

/** Reads `lumen://command`'s payload; anything unknown is ignored. */
export function shellCommand(payload: unknown): ShellCommand | undefined {
  const id = (payload as { id?: unknown } | null)?.id;
  if (typeof id !== "string") return undefined;
  if (IDS.has(id)) return { kind: "command", id: id as CommandId };
  if (SHELL_ONLY.has(id)) return { kind: "shell", id: id as ShellOnly };
  return undefined;
}

/** Commands that only open a page: they don't need the reader. */
export const ROUTES: Partial<Record<CommandId | ShellOnly, string>> = {
  "app.settings": "/settings",
  "app.account": "/settings/account",
  "app.rules": "/settings/rules",
  "app.data": "/settings/library",
  "desktop.switch_server": "/connect",
};

/** A command waiting for the reader; dropped if it waits too long. */
const PENDING_FOR_MS = 15_000;

let runner: ((id: CommandId) => void) | undefined;
let pending: { id: CommandId; at: number } | undefined;

/**
 * The reader runs commands while it is mounted (call during its setup with
 * a function that runs one; returns the cleanup). A command that was
 * waiting for it runs now.
 */
export function setCommandRunner(run: (id: CommandId) => void): () => void {
  runner = run;
  const waiting = pending;
  pending = undefined;
  if (waiting && Date.now() - waiting.at < PENDING_FOR_MS) queueMicrotask(() => run(waiting.id));
  return () => {
    if (runner === run) runner = undefined;
  };
}

/** Runs a menu command; `navigate` opens pages. */
export function runShellCommand(cmd: ShellCommand, navigate: (path: string) => void): void {
  const route = ROUTES[cmd.id];
  if (cmd.kind === "shell" || (route && !runner)) {
    if (route) navigate(route);
    return;
  }
  if (runner) {
    runner(cmd.id);
    return;
  }
  pending = { id: cmd.id, at: Date.now() };
  navigate("/");
}

/** Listens to the menu (desktop only); returns a function that stops. */
export function listenShellCommands(navigate: (path: string) => void): () => void {
  const stop = onShellEvent<unknown>("lumen://command", (payload) => {
    const cmd = shellCommand(payload);
    if (cmd) runShellCommand(cmd, navigate);
  });
  return () => void stop.then((s) => s());
}

/** For tests. */
export function resetShellCommands(): void {
  runner = undefined;
  pending = undefined;
}
