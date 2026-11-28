import { createSignal, Show } from "solid-js";
import { render } from "solid-js/web";
import { afterEach, describe, expect, it, vi } from "vitest";

// What the dialog held when its dissolve started.
const seen: { mode: string; text: string; open: boolean }[] = [];
vi.mock("../lib/boxyWave", () => ({
  waveEnabled: () => true,
  waveTrigger: () => ({ animate: true, signal: new AbortController().signal, end: () => {} }),
  WAVES: { quick: {}, dialogIn: {}, dialogOut: {} },
  boxyWave: (el: HTMLDialogElement, mode: string) => {
    seen.push({ mode, text: el.textContent ?? "", open: el.open });
    return Promise.resolve();
  },
}));

// jsdom has <dialog> without showModal() and close().
HTMLDialogElement.prototype.showModal ??= function (this: HTMLDialogElement) {
  this.open = true;
};
HTMLDialogElement.prototype.close ??= function (this: HTMLDialogElement) {
  this.open = false;
  this.dispatchEvent(new Event("close"));
};

const { Dialog } = await import("./Dialog");

describe("Dialog", () => {
  let dispose = () => {};
  afterEach(() => {
    dispose();
    seen.length = 0;
    document.body.innerHTML = "";
  });

  it("dissolves with its content even when the parent empties it in the same update", () => {
    const [ask, setAsk] = createSignal<string>();
    dispose = render(
      () => (
        <Dialog open={!!ask()} onClose={() => setAsk(undefined)} title="Title">
          <Show when={ask()}>{(q) => <p>{q()}</p>}</Show>
        </Dialog>
      ),
      document.body,
    );
    setAsk("Delete it?");
    expect(seen).toEqual([{ mode: "appear", text: expect.stringContaining("Delete it?"), open: true }]);
    setAsk(undefined);
    // Captured while still open, with the question still there.
    expect(seen[1]).toEqual({ mode: "disappear", text: expect.stringContaining("Delete it?"), open: true });
    // Then the content goes.
    const dialog = document.querySelector("dialog");
    expect(dialog?.open).toBe(false);
    expect(dialog?.textContent).toBe("");
  });

  it("opens fresh content each time and skips the dissolve when asked", () => {
    const [open, setOpen] = createSignal(false);
    dispose = render(
      () => (
        <Dialog open={open()} onClose={() => setOpen(false)} title="Palette" wave={false}>
          <input />
        </Dialog>
      ),
      document.body,
    );
    setOpen(true);
    const first = document.querySelector("input");
    setOpen(false);
    setOpen(true);
    expect(document.querySelector("input")).not.toBe(first);
    expect(seen).toEqual([]);
  });
});
