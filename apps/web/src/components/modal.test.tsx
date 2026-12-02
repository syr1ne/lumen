import { createSignal } from "solid-js";
import { render } from "solid-js/web";
import { afterEach, describe, expect, it, vi } from "vitest";

vi.mock("../lib/boxyWave", () => ({
  waveTrigger: () => ({ animate: false, signal: new AbortController().signal, end: () => {} }),
  WAVES: {},
  boxyWave: () => Promise.resolve(),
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
const { MenuHost, openMenu } = await import("./Menu");
const { Toasts, toast } = await import("./Toasts");

describe("over a modal dialog", () => {
  let dispose = () => {};
  afterEach(() => {
    dispose();
    document.body.innerHTML = "";
  });

  it("shows the toasts inside the topmost dialog, usable, and back on the page once it closes", () => {
    const [outer, setOuter] = createSignal(false);
    const [inner, setInner] = createSignal(false);
    dispose = render(
      () => (
        <>
          <Toasts />
          <Dialog open={outer()} onClose={() => setOuter(false)} title="Feeds">
            <p>feeds</p>
          </Dialog>
          <Dialog open={inner()} onClose={() => setInner(false)} title="Delete">
            <p>delete</p>
          </Dialog>
        </>
      ),
      document.body,
    );
    const undo = vi.fn();
    const toastIn = () => document.querySelector(".toast")?.closest("dialog")?.getAttribute("aria-label");
    setOuter(true);
    toast({ title: "Feed deleted", action: undo, actionLabel: "Undo" });
    expect(toastIn()).toBe("Feeds");
    setInner(true);
    expect(toastIn()).toBe("Delete");
    (document.querySelector(".toast-body") as HTMLButtonElement).click();
    expect(undo).toHaveBeenCalledOnce();

    toast({ title: "Another" });
    setInner(false);
    expect(toastIn()).toBe("Feeds");
    setOuter(false);
    expect(document.querySelectorAll(".toast")).toHaveLength(1);
    expect(toastIn()).toBeUndefined();
    expect(document.querySelector(".toasts")?.isConnected).toBe(true);
  });

  it("closes an open menu when a modal opens over it (the command palette)", () => {
    const [palette, setPalette] = createSignal(false);
    dispose = render(
      () => (
        <>
          <MenuHost />
          <Dialog open={palette()} onClose={() => setPalette(false)} title="Commands">
            <input />
          </Dialog>
        </>
      ),
      document.body,
    );
    openMenu({ label: "Feed", items: [{ label: "Rename", run: () => {} }] }, { x: 10, y: 10 });
    expect(document.querySelector("[role=menu]")).not.toBeNull();
    setPalette(true);
    expect(document.querySelector("[role=menu]")).toBeNull();
  });
});
