import { QueryClient, QueryClientProvider } from "@tanstack/solid-query";
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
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
const { setSidebarSide } = await import("../../lib/prefs");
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

describe("Lightbox pictures", () => {
  let dispose = () => {};
  afterEach(() => {
    dispose();
    closeLightbox();
    clearMocks();
    document.body.innerHTML = "";
  });
  const NASA = "https://www.nasa.gov/wp-content/uploads/2026/11/iss075e0274930orig.jpg";
  const open = (src = NASA) => {
    openLightbox([src]);
    dispose = render(
      () => (
        <QueryClientProvider client={new QueryClient()}>
          <Lightbox onOpenEntry={() => {}} onSeen={() => {}} />
        </QueryClientProvider>
      ),
      document.body,
    );
  };
  const full = () => document.querySelector<HTMLImageElement>(".lb-full");
  const w = (img: HTMLImageElement | null) =>
    new URL(img?.getAttribute("src") ?? "", location.href).searchParams.get("w");

  it("shows a screen-sized copy over the grid's low copy, and falls back to the original", () => {
    open();
    expect(w(full())).toMatch(/^(1280|1920|2560|3840)$/);
    const low = document.querySelector<HTMLImageElement>(".lb-low");
    expect(w(low)).toBe("160");
    // Hidden until loaded and decoded.
    expect(full()?.classList.contains("ready")).toBe(false);
    // The copy couldn't be made: the original.
    full()?.dispatchEvent(new Event("error"));
    expect(full()?.getAttribute("src")).toBe(NASA);
    // Then that failed too: Retry, the preview stays.
    full()?.dispatchEvent(new Event("error"));
    expect(full()).toBeNull();
    expect(document.querySelector(".lb-error")).not.toBeNull();
    expect(document.querySelector(".lb-low")).not.toBeNull();
  });

  it("shows the copy once decoded", async () => {
    open();
    const img = full() as HTMLImageElement;
    let decodes = 0;
    img.decode = () => {
      decodes++;
      return Promise.resolve();
    };
    img.dispatchEvent(new Event("load"));
    await new Promise((r) => setTimeout(r, 0));
    expect(decodes).toBe(1);
    expect(img.classList.contains("ready")).toBe(true);
    expect(document.querySelector(".lb-low")).toBeNull();
  });

  it("links Download to the original in browsers", () => {
    open();
    const link = document.querySelector<HTMLAnchorElement>(`a[aria-label="${"Download image"}"]`);
    expect(link?.getAttribute("href")).toBe(
      `/api/v1/proxy/image?url=${encodeURIComponent(NASA)}&download=true`,
    );
  });

  it("asks the desktop app to save the original", async () => {
    const calls: [string, unknown][] = [];
    mockIPC((cmd, args) => {
      calls.push([cmd, args]);
      return cmd === "save_image" ? "/Users/me/Downloads/iss075e0274930orig.jpg" : null;
    });
    open();
    expect(document.querySelector(`a[aria-label="${"Download image"}"]`)).toBeNull();
    const button = document.querySelector<HTMLButtonElement>("button.lb-download");
    button?.click();
    expect(button?.disabled).toBe(true);
    await new Promise((r) => setTimeout(r, 0));
    expect(calls.filter(([cmd]) => cmd === "save_image")).toEqual([["save_image", { url: NASA }]]);
    expect(button?.disabled).toBe(false);
  });
});

describe("Lightbox on phones", () => {
  let dispose = () => {};
  const realMatchMedia = window.matchMedia;
  afterEach(() => {
    dispose();
    closeLightbox();
    document.body.innerHTML = "";
    window.matchMedia = realMatchMedia;
    setSidebarSide("right");
  });
  const open = (slides: string[]) => {
    window.matchMedia = ((query: string) => ({
      matches: query.includes("max-width: 700px"),
      media: query,
      addEventListener: () => {},
      removeEventListener: () => {},
    })) as unknown as typeof window.matchMedia;
    openLightbox(slides);
    dispose = render(
      () => (
        <QueryClientProvider client={new QueryClient()}>
          <Lightbox onOpenEntry={() => {}} onSeen={() => {}} />
        </QueryClientProvider>
      ),
      document.body,
    );
  };
  const mainRow = () =>
    [...document.querySelectorAll(".lb-dock .lb-main > *")].map((el) =>
      el.classList.contains("lb-close")
        ? "close"
        : el.classList.contains("lb-download")
          ? "download"
          : "step",
    );

  it("puts every control in a bar at the bottom, the close button in the thumb's corner", () => {
    open(["https://example.com/a.jpg", "https://example.com/b.jpg"]);
    expect(document.querySelector(".lightbox.compact")).not.toBeNull();
    expect(document.querySelector("header.lb-bar")).toBeNull();
    expect(document.querySelector(".lb-nav")).toBeNull();
    const dialog = document.querySelector(".lightbox");
    // The bar comes after the picture.
    expect(dialog?.lastElementChild?.classList.contains("lb-dock")).toBe(true);
    expect(mainRow()).toEqual(["step", "step", "download", "close"]);
    // At the first picture, Previous stays in place, disabled.
    const steps = [...document.querySelectorAll<HTMLButtonElement>(".lb-step")];
    expect(steps.map((b) => b.disabled)).toEqual([true, false]);
  });

  it("mirrors for the left hand, and leaves out the steps for one picture", () => {
    setSidebarSide("left");
    open(["https://example.com/a.jpg"]);
    expect(document.querySelector(".lb-dock.left")).not.toBeNull();
    expect(mainRow()).toEqual(["close", "download"]);
  });
});
