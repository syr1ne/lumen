import { afterEach, describe, expect, it, vi } from "vitest";
import { announceAccount, watchAccount } from "./account";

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
