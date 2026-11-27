// The desktop app's menu → page commands bridge (`lumen://command`).

import { emit } from "@tauri-apps/api/event";
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { afterEach, describe, expect, it, vi } from "vitest";
import en from "../../../locales/en.json";
import { SHELL_LABELS, shellLabels } from "../../api/desktop";
import {
  listenShellCommands,
  resetShellCommands,
  runShellCommand,
  setCommandRunner,
  shellCommand,
} from "./shellCommands";

afterEach(() => {
  resetShellCommands();
  clearMocks();
  vi.useRealTimers();
});

const tick = () => new Promise((r) => setTimeout(r, 0));

describe("menu commands", () => {
  it("accepts registry ids and the desktop's own, nothing else", () => {
    expect(shellCommand({ id: "app.add" })).toEqual({ kind: "command", id: "app.add" });
    expect(shellCommand({ id: "app.refresh_all" })).toEqual({ kind: "command", id: "app.refresh_all" });
    expect(shellCommand({ id: "desktop.switch_server" })).toEqual({
      kind: "shell",
      id: "desktop.switch_server",
    });
    for (const bad of [{ id: "app.nope" }, { id: 3 }, {}, null, "app.add", { id: "__proto__" }])
      expect(shellCommand(bad)).toBeUndefined();
  });

  it("the reader runs commands while it is open", () => {
    const ran: string[] = [];
    const navigate = vi.fn();
    const stop = setCommandRunner((id) => ran.push(id));
    runShellCommand({ kind: "command", id: "app.add" }, navigate);
    runShellCommand({ kind: "command", id: "app.settings" }, navigate);
    expect(ran).toEqual(["app.add", "app.settings"]);
    expect(navigate).not.toHaveBeenCalled();
    stop();
    // Switching servers is a page of its own, reader or not.
    runShellCommand({ kind: "shell", id: "desktop.switch_server" }, navigate);
    expect(navigate).toHaveBeenCalledWith("/connect");
  });

  it("elsewhere, pages open directly and other commands wait for the reader", async () => {
    const navigate = vi.fn();
    runShellCommand({ kind: "command", id: "app.settings" }, navigate);
    expect(navigate).toHaveBeenLastCalledWith("/settings");
    runShellCommand({ kind: "command", id: "app.discover" }, navigate);
    expect(navigate).toHaveBeenLastCalledWith("/");
    const ran: string[] = [];
    setCommandRunner((id) => ran.push(id));
    await tick();
    expect(ran).toEqual(["app.discover"]);
    // It ran once.
    setCommandRunner((id) => ran.push(id));
    await tick();
    expect(ran).toEqual(["app.discover"]);
  });

  it("a waiting command expires", async () => {
    vi.useFakeTimers({ toFake: ["Date"] });
    runShellCommand({ kind: "command", id: "app.add" }, vi.fn());
    vi.setSystemTime(Date.now() + 60_000);
    const run = vi.fn();
    setCommandRunner(run);
    await tick();
    expect(run).not.toHaveBeenCalled();
  });

  it("listens to the shell's lumen://command events", async () => {
    mockIPC(() => null, { shouldMockEvents: true });
    const ran: string[] = [];
    setCommandRunner((id) => ran.push(id));
    const stop = listenShellCommands(vi.fn());
    await tick();
    await emit("lumen://command", { id: "app.palette" });
    await emit("lumen://command", { id: "rm -rf" });
    await tick();
    expect(ran).toEqual(["app.palette"]);
    stop();
    await tick();
    await emit("lumen://command", { id: "app.add" });
    await tick();
    expect(ran).toEqual(["app.palette"]);
  });

  it("sends every menu text the shell knows", () => {
    const keys = Object.keys(en)
      .filter((k) => k.startsWith("shell."))
      .map((k) => k.slice("shell.".length))
      .sort();
    expect([...SHELL_LABELS].sort()).toEqual(keys);
    expect(shellLabels().add_feed).toBe("Add Feed…");
  });
});
