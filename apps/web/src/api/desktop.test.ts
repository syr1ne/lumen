// The web client inside the desktop shell, with Tauri's IPC mocked.

import { QueryClient } from "@tanstack/solid-query";
import { emit } from "@tauri-apps/api/event";
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { afterEach, describe, expect, it, vi } from "vitest";
import { desktop } from "./desktop";
import { connectLiveEvents } from "./events";
import { keys } from "./queries";
import { defaultTransport, isDesktop } from "./transport";

afterEach(() => clearMocks());

describe("inside the desktop shell", () => {
  it("sends API calls through api_request", async () => {
    const calls: unknown[] = [];
    mockIPC((cmd, args) => {
      calls.push([cmd, args]);
      if (cmd === "api_request")
        return { status: 200, headers: { "content-type": "application/json" }, body: "[]" };
      return null;
    });
    expect(isDesktop()).toBe(true);
    const res = await defaultTransport()(new Request("http://tauri.localhost/api/v1/library"));
    expect(res.status).toBe(200);
    expect(calls[0]).toEqual([
      "api_request",
      { request: { method: "GET", path: "/api/v1/library", headers: {}, body: null } },
    ]);
  });

  it("calls the shell's commands", async () => {
    const seen: string[] = [];
    mockIPC((cmd, args) => {
      seen.push(`${cmd} ${JSON.stringify(args)}`);
      if (cmd === "take_deep_links") return [{ kind: "entry", id: 7 }];
      return null;
    });
    await desktop.setStartAtLogin(true);
    await desktop.setTrayLabels({ open: "Open", quit: "Quit", unread: "{count} unread" });
    expect(await desktop.takeDeepLinks()).toEqual([{ kind: "entry", id: 7 }]);
    expect(seen[0]).toBe('set_start_at_login {"value":true}');
    expect(seen[1]).toContain('"unread":"{count} unread"');
  });

  it("takes live events from the shell instead of EventSource", async () => {
    mockIPC(() => null, { shouldMockEvents: true });
    const qc = new QueryClient();
    const invalidate = vi.spyOn(qc, "invalidateQueries");
    const onNew = vi.fn();
    const stop = connectLiveEvents(qc, { onNewEntries: onNew });
    await new Promise((r) => setTimeout(r, 0));
    await emit("lumen://event", { type: "entries_added", feed_id: 1, count: 2 });
    await new Promise((r) => setTimeout(r, 400));
    expect(onNew).toHaveBeenCalled();
    expect(invalidate).toHaveBeenCalledWith({ queryKey: keys.library });
    await emit("lumen://signed-out", null);
    await new Promise((r) => setTimeout(r, 0));
    expect(invalidate).toHaveBeenCalledWith({ queryKey: keys.session });
    stop();
  });
});
