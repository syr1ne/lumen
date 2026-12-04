import { createSignal, ErrorBoundary, Show } from "solid-js";
import { render } from "solid-js/web";
import { afterEach, describe, expect, it, vi } from "vitest";
import { lazyPart } from "./lazyPart";

const toasts: string[] = [];
vi.mock("../components/Toasts", () => ({ toast: (t: { title: string }) => toasts.push(t.title) }));

describe("a part loaded when first shown (lu-z9d follow-up)", () => {
  let dispose = () => {};
  afterEach(() => {
    dispose();
    document.body.innerHTML = "";
    toasts.length = 0;
  });

  it("that fails to load shows nothing and says why, not the crash screen; shown again, it loads", async () => {
    vi.spyOn(console, "error").mockImplementation(() => {});
    let fail = true;
    const load = vi.fn(async () => {
      if (fail) throw new TypeError("Failed to fetch dynamically imported module: /assets/Lightbox-a.js");
      return { default: (props: { name: string }) => <p class="part">{props.name}</p> };
    });
    const Part = lazyPart(load);
    const [open, setOpen] = createSignal(true);
    const root = document.createElement("div");
    document.body.append(root);
    dispose = render(
      () => (
        <ErrorBoundary fallback={<p class="crash">crashed</p>}>
          <p class="article">The open article</p>
          <Show when={open()}>
            <Part name="Lightbox" />
          </Show>
        </ErrorBoundary>
      ),
      root,
    );
    await vi.waitFor(() =>
      expect(toasts).toEqual(["This part of Lumen couldn't load. Check the connection and try again."]),
    );
    expect(root.querySelector(".crash")).toBeNull();
    expect(root.querySelector(".article")).not.toBeNull();
    expect(root.querySelector(".part")).toBeNull();

    // Back online: closed and opened again, it loads.
    fail = false;
    setOpen(false);
    setOpen(true);
    await vi.waitFor(() => expect(root.querySelector(".part")?.textContent).toBe("Lightbox"));
    expect(load).toHaveBeenCalledTimes(2);
    expect(toasts).toHaveLength(1);
  });
});
