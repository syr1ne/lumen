import { QueryClient } from "@tanstack/solid-query";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { setTransport } from "../../api/client";

const calls: string[] = [];

vi.mock("../media/player", () => ({ stop: () => calls.push("stop player") }));
vi.mock("../../lib/offline/worker", () => ({
  clearCachedAccountData: () => calls.push("clear worker caches"),
  workerSupported: () => false,
}));
vi.mock("../../lib/notify", () => ({
  turnOffPushHere: async () => {
    calls.push("push off");
  },
  pushSubscription: async () => ({
    unsubscribe: async () => {
      calls.push("unsubscribe");
      return true;
    },
  }),
}));

const { leaveDeletedAccount, signOut } = await import("./signOut");

describe("leaving an account", () => {
  beforeEach(() => {
    calls.length = 0;
    localStorage.clear();
    setTransport(async (req) => {
      calls.push(`${req.method} ${new URL(req.url).pathname}`);
      return new Response(null, { status: 204 });
    });
  });

  it("signs out, then forgets the cached answers and the query cache", async () => {
    const qc = new QueryClient();
    qc.setQueryData(["library"], { folders: [], subscriptions: [] });
    const navigate = vi.fn();
    await signOut(qc, navigate);
    // The episode closes and push stops while still signed in; the worker's
    // caches are dropped again after the session ended, so a request still
    // running when it began can't leave the account's data on the device.
    expect(calls).toEqual([
      "stop player",
      "push off",
      "clear worker caches",
      "POST /api/v1/auth/logout",
      "clear worker caches",
    ]);
    expect(qc.getQueryData(["library"])).toBeUndefined();
    expect(navigate).toHaveBeenCalledWith("/login", { replace: true });
  });

  it("still leaves when the server can't be reached", async () => {
    setTransport(async () => {
      throw new TypeError("offline");
    });
    const navigate = vi.fn();
    await signOut(new QueryClient(), navigate);
    expect(calls.at(-1)).toBe("clear worker caches");
    expect(navigate).toHaveBeenCalledWith("/login", { replace: true });
  });

  it("after deleting the account, drops its waiting changes and this browser's push", async () => {
    localStorage.setItem("lumen-offline:state-queue:7", "[]");
    localStorage.setItem("lumen-offline:state-queue:8", "[]");
    const qc = new QueryClient();
    qc.setQueryData(["session"], { user: { id: 7 } });
    await leaveDeletedAccount(qc, vi.fn(), 7);
    expect(localStorage.getItem("lumen-offline:state-queue:7")).toBeNull();
    expect(localStorage.getItem("lumen-offline:state-queue:8")).toBe("[]");
    expect(calls).toEqual(["stop player", "unsubscribe", "clear worker caches"]);
    expect(qc.getQueryData(["session"])).toBeUndefined();
  });
});
