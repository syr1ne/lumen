import { createRoot, createSignal } from "solid-js";
import { afterEach, describe, expect, it, vi } from "vitest";

// The dissolve itself is mocked: these tests are about mounting and timing.
let animate = true;
const calls: { mode: string; el: HTMLElement; detached: boolean; finish: () => void }[] = [];
vi.mock(".", () => ({
  waveTrigger: () => {
    const run = new AbortController();
    return { animate, signal: run.signal, end: () => run.abort() };
  },
  isWaving: () => false,
  boxyWave: (el: HTMLElement, mode: string, opts: { detached?: boolean; signal?: AbortSignal }) =>
    new Promise<void>((resolve) => {
      calls.push({ mode, el, detached: !!opts.detached, finish: resolve });
      opts.signal?.addEventListener("abort", () => resolve());
    }),
}));

const { createPresence, swapWave } = await import("./solid");
const tick = () => new Promise((r) => setTimeout(r, 0));

describe("createPresence", () => {
  afterEach(() => {
    calls.length = 0;
    animate = true;
    document.body.innerHTML = "";
  });

  const setup = (initial: boolean) =>
    createRoot((dispose) => {
      const [when, setWhen] = createSignal(initial);
      const p = createPresence(when, "test", {});
      const el = document.createElement("div");
      document.body.append(el);
      p.ref(el);
      return { p, el, setWhen, dispose };
    });

  it("follows `when` at once when it may not animate (setting off, reduced motion, rapid)", () => {
    animate = false;
    const { p, setWhen, dispose } = setup(true);
    setWhen(false);
    expect(p.shown()).toBe(false);
    expect(calls).toHaveLength(0);
    dispose();
  });

  it("stays shown and inert until its disappear is over, then unmounts", async () => {
    const { p, el, setWhen, dispose } = setup(true);
    setWhen(false);
    expect(p.shown()).toBe(true);
    expect(p.closing()).toBe(true);
    expect(el.inert).toBe(true);
    expect(calls.map((c) => c.mode)).toEqual(["disappear"]);
    calls[0]?.finish();
    await tick();
    expect(p.shown()).toBe(false);
    expect(el.inert).toBe(false);
    dispose();
  });

  it("keeps the same element when shown again while closing", async () => {
    const { p, el, setWhen, dispose } = setup(true);
    setWhen(false);
    setWhen(true);
    expect(p.shown()).toBe(true);
    expect(p.closing()).toBe(false);
    expect(el.inert).toBe(false);
    await tick();
    // The old disappear ended (aborted) without unmounting it.
    expect(p.shown()).toBe(true);
    dispose();
  });

  it("appears when `when` turns true, not when created already shown", async () => {
    const { setWhen, dispose } = setup(true);
    await tick();
    expect(calls).toHaveLength(0);
    setWhen(false);
    calls[0]?.finish();
    await tick();
    calls.length = 0;
    setWhen(true);
    await tick();
    expect(calls.map((c) => c.mode)).toEqual(["appear"]);
    dispose();
  });
});

describe("swapWave", () => {
  afterEach(() => {
    calls.length = 0;
    animate = true;
    document.body.innerHTML = "";
  });

  it("captures the old content detached, then brings the new content in once ready", async () => {
    const box = document.createElement("div");
    document.body.append(box);
    let ready = false;
    swapWave(box, "list", {}, { ready: () => ready });
    expect(calls.map((c) => [c.mode, c.detached])).toEqual([["disappear", true]]);
    await tick();
    expect(calls).toHaveLength(1);
    ready = true;
    await new Promise((r) => requestAnimationFrame(r));
    await tick();
    expect(calls.map((c) => [c.mode, c.detached])).toEqual([
      ["disappear", true],
      ["appear", false],
    ]);
  });

  it("does nothing when it may not animate", async () => {
    animate = false;
    const box = document.createElement("div");
    document.body.append(box);
    swapWave(box, "list", {});
    await tick();
    expect(calls).toHaveLength(0);
  });
});
