import { MemoryRouter, Route } from "@solidjs/router";
import { QueryClient, QueryClientProvider } from "@tanstack/solid-query";
import { render } from "solid-js/web";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { ReaderState } from "../layout/state";

// A phone.
vi.mock("../../lib/prefs", async (original) => ({
  ...(await original<typeof import("../../lib/prefs")>()),
  isPhone: () => true,
}));

const { ReadingBar } = await import("./ReadingBar");
const { setDrawerOpen } = await import("../layout/ui");
const { setReadingBarHidden } = await import("./phone");

describe("the phone's reading bar", () => {
  let dispose = () => {};
  afterEach(() => {
    dispose();
    setDrawerOpen(false);
    setReadingBarHidden(false);
    document.body.innerHTML = "";
  });

  it("is inert under the drawer and while slid away, whichever changes first", () => {
    const state = { selectedId: () => undefined, close: () => {} } as unknown as ReaderState;
    dispose = render(
      () => (
        <QueryClientProvider client={new QueryClient()}>
          <MemoryRouter>
            <Route path="*" component={() => <ReadingBar state={state} commands={() => []} />} />
          </MemoryRouter>
        </QueryClientProvider>
      ),
      document.body,
    );
    // Solid sets `inert` as the property (jsdom doesn't reflect it to the attribute).
    const inert = () => !!(document.querySelector(".reading-bar") as HTMLElement).inert;
    expect(inert()).toBe(false);
    setDrawerOpen(true);
    expect(inert()).toBe(true);
    // Slides back while the drawer is open: still under it.
    setReadingBarHidden(true);
    setReadingBarHidden(false);
    expect(inert()).toBe(true);
    // Slid away as the drawer closes: stays out of reach.
    setReadingBarHidden(true);
    setDrawerOpen(false);
    expect(inert()).toBe(true);
    setReadingBarHidden(false);
    expect(inert()).toBe(false);
  });
});
