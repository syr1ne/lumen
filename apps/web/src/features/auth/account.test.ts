import { afterEach, describe, expect, it, vi } from "vitest";
import { setTransport } from "../../api/client";
import { queueStateChange, startStateQueue } from "../../lib/offline/sync";
import { announceAccount, watchAccount, whileSignedIn } from "./account";

/** What another tab's announcement looks like here. */
function fromOtherTab(user: number | null) {
  window.dispatchEvent(
    new StorageEvent("storage", { key: "lumen-account", newValue: JSON.stringify({ user, at: 1 }) }),
  );
}

describe("the account other tabs signed in to", () => {
  let stopWatching = () => {};
  afterEach(() => {
    stopWatching();
    localStorage.clear();
  });

  it("tells a tab when another one signs out or in as someone else", () => {
    const changed = vi.fn();
    stopWatching = watchAccount(1, changed);
    fromOtherTab(1);
    expect(changed).not.toHaveBeenCalled();
    fromOtherTab(2);
    expect(changed).toHaveBeenCalledTimes(1);
    fromOtherTab(null);
    expect(changed).toHaveBeenCalledTimes(2);
    window.dispatchEvent(new StorageEvent("storage", { key: "lumen.theme", newValue: '"dark"' }));
    expect(changed).toHaveBeenCalledTimes(2);
    stopWatching();
    fromOtherTab(3);
    expect(changed).toHaveBeenCalledTimes(2);
  });

  it("announces sign-ins and sign-outs, each one a change", () => {
    announceAccount(4);
    const first = localStorage.getItem("lumen-account");
    expect(JSON.parse(first ?? "{}")).toMatchObject({ user: 4 });
    vi.useFakeTimers();
    vi.setSystemTime(Date.now() + 1000);
    announceAccount(null);
    vi.useRealTimers();
    expect(JSON.parse(localStorage.getItem("lumen-account") ?? "{}")).toMatchObject({ user: null });
  });
});

describe("what sends as the signed-in account (lu-flu follow-up)", () => {
  afterEach(() => localStorage.clear());

  it("stops before the session is checked again when another tab changes the account", () => {
    const calls: string[] = [];
    const stop = whileSignedIn(
      1,
      [
        () => {
          calls.push("start queue");
          return () => calls.push("stop queue");
        },
        () => {
          calls.push("start prefs");
          return () => calls.push("stop prefs");
        },
      ],
      () => calls.push("check session"),
    );
    fromOtherTab(2);
    expect(calls).toEqual(["start queue", "start prefs", "stop queue", "stop prefs", "check session"]);
    // Unmounted afterwards: nothing is stopped twice.
    stop();
    expect(calls).toHaveLength(5);
  });

  it("doesn't send account 1's waiting changes under account 2's cookie when the connection comes back", async () => {
    const sent: string[] = [];
    let online = false;
    setTransport(async (req) => {
      if (!online) throw new TypeError("Failed to fetch");
      sent.push(new URL(req.url).pathname);
      return Response.json({ ids: [5], hidden_locked: false });
    });
    const stop = whileSignedIn(1, [() => startStateQueue(1, () => {})], () => {});
    // Read offline as account 1: waits on the device.
    await queueStateChange([5], { read: true });
    await new Promise((r) => setTimeout(r, 0));
    // Another tab signs in as account 2 (the cookie is now theirs), then the
    // connection comes back before this tab checks its session.
    fromOtherTab(2);
    online = true;
    window.dispatchEvent(new Event("online"));
    await new Promise((r) => setTimeout(r, 0));
    expect(sent).toEqual([]);
    // Still on the device, for account 1's next sign-in.
    expect(localStorage.getItem("lumen-offline:state-queue:1")).toContain("5");
    stop();
  });
});
