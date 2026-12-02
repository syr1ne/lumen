import { render } from "solid-js/web";
import { afterEach, describe, expect, it, vi } from "vitest";
import { setReduceMotion } from "../lib/prefs";
import { ScrollHint } from "./ScrollHints";

describe("ScrollHint", () => {
  const realMatchMedia = window.matchMedia;
  let dispose = () => {};
  afterEach(() => {
    dispose();
    document.body.innerHTML = "";
    window.matchMedia = realMatchMedia;
    setReduceMotion(false);
  });

  const slide = () => {
    // The system asks for no less motion.
    window.matchMedia = ((query: string) => ({
      matches: false,
      media: query,
      addEventListener: () => {},
      removeEventListener: () => {},
    })) as unknown as typeof window.matchMedia;
    dispose = render(
      () => (
        <nav>
          <ScrollHint side="end" />
        </nav>
      ),
      document.body,
    );
    const row = document.querySelector("nav") as HTMLElement;
    const scrollBy = vi.fn();
    row.scrollBy = scrollBy as unknown as typeof row.scrollBy;
    document.querySelector<HTMLButtonElement>(".scroll-hint")?.click();
    return scrollBy.mock.calls[0]?.[0] as ScrollToOptions | undefined;
  };

  it("slides the row smoothly when motion is welcome", () => {
    expect(slide()?.behavior).toBe("smooth");
  });

  it("jumps instead with the app's own Reduce motion on", () => {
    setReduceMotion(true);
    expect(slide()?.behavior).toBe("auto");
  });
});
