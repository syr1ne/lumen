// The web client inside the desktop shell, with Tauri's IPC mocked.

import { QueryClient } from "@tanstack/solid-query";
import { emit } from "@tauri-apps/api/event";
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { afterEach, describe, expect, it, vi } from "vitest";
import { saveAccountExport, saveBlob } from "../lib/save";
import { ApiError } from "./client";
import { type DeepLink, desktop, exportName, listenDeepLinks } from "./desktop";
import { connectLiveEvents } from "./events";
import { keys } from "./queries";
import { defaultTransport, isDesktop, setShellServer, shellServerOrigin } from "./transport";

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

  it("remembers the server's origin from the shell's state", async () => {
    mockIPC((cmd) => (cmd === "desktop_state" ? { server_url: "https://reader.example.com:8443/" } : null));
    try {
      await desktop.state();
      expect(shellServerOrigin()).toBe("https://reader.example.com:8443");
      clearMocks();
      // Browsers never use it.
      expect(shellServerOrigin()).toBeUndefined();
      mockIPC((cmd) => (cmd === "desktop_state" ? { server_url: null } : null));
      await desktop.state();
      expect(shellServerOrigin()).toBeUndefined();
    } finally {
      setShellServer(null);
    }
  });

  it("calls the shell's commands", async () => {
    const seen: string[] = [];
    mockIPC((cmd, args) => {
      seen.push(`${cmd} ${JSON.stringify(args)}`);
      if (cmd === "take_deep_links") return [{ kind: "entry", id: 7 }];
      return null;
    });
    await desktop.setStartAtLogin(true);
    await desktop.setTrayLabels({ open: "Open", quit: "Quit", unread: "{count} unread", refresh: "Refresh" });
    expect(await desktop.takeDeepLinks()).toEqual([{ kind: "entry", id: 7 }]);
    expect(seen[0]).toBe('set_start_at_login {"value":true}');
    expect(seen[1]).toContain('"unread":"{count} unread"');
  });

  it("listens for deep links before taking the ones that came first", async () => {
    // From take_deep_links on, the shell sends links as events: one sent
    // before the listener is in place would be lost.
    const order: string[] = [];
    mockIPC((cmd) => {
      order.push(cmd);
      if (cmd === "take_deep_links") return [{ kind: "entry", id: 7 }];
      if (cmd === "plugin:event|listen") return 1;
      return null;
    });
    const followed: DeepLink[] = [];
    const stop = listenDeepLinks((link) => followed.push(link));
    await vi.waitFor(() => expect(followed).toEqual([{ kind: "entry", id: 7 }]));
    const listen = order.indexOf("plugin:event|listen");
    expect(listen).toBeGreaterThanOrEqual(0);
    expect(order.indexOf("take_deep_links")).toBeGreaterThan(listen);
    stop();
  });

  it("leaves deep links with the shell when it stops before asking", async () => {
    const order: string[] = [];
    mockIPC((cmd) => {
      order.push(cmd);
      if (cmd === "take_deep_links") return [{ kind: "entry", id: 7 }];
      return 1;
    });
    const followed: DeepLink[] = [];
    listenDeepLinks((link) => followed.push(link))();
    await vi.waitFor(() => expect(order).toContain("plugin:event|unlisten"));
    expect(order).not.toContain("take_deep_links");
    expect(followed).toEqual([]);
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

  it("saves exports through the shell: raw bytes, a clean name", async () => {
    const invoke = vi.fn().mockResolvedValue("/Users/me/Downloads/lumen-rules.json");
    const w = window as unknown as { __TAURI_INTERNALS__?: unknown };
    const before = w.__TAURI_INTERNALS__;
    w.__TAURI_INTERNALS__ = { invoke };
    try {
      await saveBlob(new Blob(["{}"], { type: "application/json" }), "lumen-rules.json");
      const [cmd, body, options] = invoke.mock.calls[0] ?? [];
      expect(cmd).toBe("save_export");
      expect(body).toBeInstanceOf(Uint8Array);
      expect(new TextDecoder().decode(body as Uint8Array)).toBe("{}");
      expect(options).toEqual({ headers: { "x-lumen-file-name": "lumen-rules.json" } });
      // The shell's refusal reaches the caller.
      invoke.mockRejectedValueOnce("the app can't save that kind of file");
      await expect(saveBlob(new Blob(["x"]), "x.command")).rejects.toThrow("can't save");
    } finally {
      w.__TAURI_INTERNALS__ = before;
    }
    expect(exportName("Résumé 1/2.json")).toBe("R-sum--1-2.json");
  });

  it("has the shell stream the account's data to Downloads (lu-9cp)", async () => {
    const calls: unknown[] = [];
    mockIPC((cmd, args) => {
      calls.push([cmd, args]);
      if (cmd === "export_data") return "/Users/me/Downloads/lumen-export-2026-12-02.json";
      return null;
    });
    await saveAccountExport(true);
    // No api_request: its answers are capped below what an export can be.
    expect(calls).toEqual([["export_data", { includeHidden: true }]]);
  });

  it("passes the server's refusal of an export on as an ApiError", async () => {
    mockIPC((cmd) => {
      if (cmd === "export_data")
        throw {
          status: 429,
          error: "rate_limited",
          message: "you exported your data several times this hour",
        };
      return null;
    });
    const err = await saveAccountExport(false).catch((e: unknown) => e);
    expect(err).toBeInstanceOf(ApiError);
    expect(err).toMatchObject({ status: 429, code: "rate_limited" });
    clearMocks();
    mockIPC((cmd) => {
      if (cmd === "export_data") throw "the file is too large to save";
      return null;
    });
    await expect(saveAccountExport(false)).rejects.toThrow("too large");
  });
});
