import { createRoot, createSignal } from "solid-js";
import { describe, expect, it } from "vitest";
import { createFullText } from "./fullText";

/** A promise to settle by hand. */
function deferred() {
  let resolve!: () => void;
  let reject!: (err: unknown) => void;
  const promise = new Promise<void>((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}

const tick = () => new Promise((r) => setTimeout(r, 0));

function setup() {
  const [openId, setOpenId] = createSignal<number | undefined>(1);
  const requests = new Map<number, ReturnType<typeof deferred>>();
  let dispose = () => {};
  const full = createRoot((d) => {
    dispose = d;
    return createFullText({
      openId,
      has: () => false,
      fetch: (id) => {
        const r = deferred();
        requests.set(id, r);
        return r.promise;
      },
      failed: (err) => `failed: ${String(err)}`,
    });
  });
  return { full, setOpenId, requests, dispose };
}

describe("createFullText", () => {
  it("shows the full text once fetched", async () => {
    const { full, requests, dispose } = setup();
    const done = full.load(1);
    expect(full.busy()).toBe(true);
    requests.get(1)?.resolve();
    await done;
    expect(full.shown()).toBe(true);
    expect(full.busy()).toBe(false);
    dispose();
  });

  it("ignores an answer for an entry that is no longer open", async () => {
    const { full, setOpenId, requests, dispose } = setup();
    const done = full.load(1);
    setOpenId(2);
    await tick();
    // The next entry isn't busy while the first one's request runs.
    expect(full.busy()).toBe(false);
    requests.get(1)?.resolve();
    await done;
    expect(full.shown()).toBe(false);
    expect(full.busy()).toBe(false);
    dispose();
  });

  it("doesn't show another entry's error", async () => {
    const { full, setOpenId, requests, dispose } = setup();
    const done = full.load(1);
    setOpenId(2);
    await tick();
    requests.get(1)?.reject("offline");
    await done;
    expect(full.error()).toBeUndefined();
    dispose();
  });

  it("does nothing for an entry that isn't open", async () => {
    const { full, requests, dispose } = setup();
    await full.load(5);
    expect(requests.size).toBe(0);
    expect(full.busy()).toBe(false);
    dispose();
  });
});
