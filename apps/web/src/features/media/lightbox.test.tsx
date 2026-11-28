import { QueryClient, QueryClientProvider } from "@tanstack/solid-query";
import { render } from "solid-js/web";
import { afterEach, describe, expect, it, vi } from "vitest";

vi.mock("../../lib/boxyWave", () => ({
  waveEnabled: () => false,
  waveTrigger: () => ({ animate: false, signal: new AbortController().signal, end: () => {} }),
  WAVES: { viewerIn: {}, viewerOut: {} },
  boxyWave: () => Promise.resolve(),
}));

// jsdom has <dialog> without showModal() and close(); showModal focuses as browsers do.
HTMLDialogElement.prototype.showModal = function (this: HTMLDialogElement) {
  this.open = true;
  const first =
    this.querySelector<HTMLElement>("[autofocus]") ??
    this.querySelector<HTMLElement>("button:not([disabled]), a[href]");
  first?.focus();
};
HTMLDialogElement.prototype.close ??= function (this: HTMLDialogElement) {
  this.open = false;
  this.dispatchEvent(new Event("close"));
};

const { closeLightbox, gallery, openLightbox } = await import("./gallery");
const { default: Lightbox } = await import("./Lightbox");

const press = (target: Element, key: string) =>
  target.dispatchEvent(new KeyboardEvent("keydown", { key, bubbles: true, cancelable: true }));

describe("Lightbox keys", () => {
  let dispose = () => {};
  afterEach(() => {
    dispose();
    closeLightbox();
    document.body.innerHTML = "";
  });

  const open = () => {
    openLightbox(["https://example.com/a.jpg", "https://example.com/b.jpg", "https://example.com/c.jpg"]);
    dispose = render(
      () => (
        <QueryClientProvider client={new QueryClient()}>
          <Lightbox onOpenEntry={() => {}} onSeen={() => {}} />
        </QueryClientProvider>
      ),
      document.body,
    );
  };

  it("opens with the focus on the picture, where Space steps", () => {
    open();
    expect(document.activeElement?.classList.contains("lb-stage")).toBe(true);
    press(document.activeElement as Element, " ");
    expect(gallery()?.index).toBe(1);
  });

  it("leaves Space to a button chosen with Tab, arrows still step", () => {
    open();
    const fit = document.querySelector<HTMLButtonElement>(".lb-zoom-level");
    fit?.focus();
    const space = new KeyboardEvent("keydown", { key: " ", bubbles: true, cancelable: true });
    fit?.dispatchEvent(space);
    expect(gallery()?.index).toBe(0);
    expect(space.defaultPrevented).toBe(false);
    press(fit as Element, "ArrowRight");
    expect(gallery()?.index).toBe(1);
  });
});
