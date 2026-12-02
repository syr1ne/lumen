import { QueryClient, QueryClientProvider } from "@tanstack/solid-query";
import { render } from "solid-js/web";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { Entry } from "../../api/client";
import type { Highlight } from "./data";

vi.mock("./data", async (original) => ({
  ...(await original<typeof import("./data")>()),
  deleteHighlight: vi.fn(() => Promise.resolve()),
  updateHighlight: vi.fn(() => Promise.resolve()),
}));

const { default: Layer } = await import("./Layer");
const { setEditing } = await import("./data");

const TEXT = "Alpha beta gamma delta";
const mark = (id: number, quote: string): Highlight =>
  ({
    id,
    entry_id: 1,
    quote,
    prefix: "",
    suffix: "",
    start_offset: TEXT.indexOf(quote),
    end_offset: TEXT.indexOf(quote) + quote.length,
    body: "feed",
    color: "yellow",
    note: "",
  }) as unknown as Highlight;

describe("deleting or closing a highlight", () => {
  let dispose = () => {};
  afterEach(() => {
    setEditing(undefined);
    dispose();
    document.body.innerHTML = "";
  });

  const show = (list: Highlight[]) => {
    const scroller = document.createElement("div");
    scroller.tabIndex = -1;
    const body = document.createElement("div");
    body.textContent = TEXT;
    scroller.append(body);
    const host = document.createElement("div");
    document.body.append(scroller, host);
    dispose = render(
      () => (
        <QueryClientProvider client={new QueryClient()}>
          <Layer
            entry={{ id: 1, title: "Entry", url: null, feed_title: "Feed" } as unknown as Entry}
            body={() => body}
            rendered={() => 1}
            text={() => "feed"}
            container={() => scroller}
            scroller={() => scroller}
            list={() => list}
          />
        </QueryClientProvider>
      ),
      host,
    );
    return scroller;
  };
  const deletes = () => [...document.querySelectorAll<HTMLButtonElement>(".hl-panel .hl-delete")];

  it("moves the focus to the next highlight in the notes, not to the page", () => {
    show([mark(1, "Alpha"), mark(2, "gamma")]);
    const [first] = deletes();
    first?.focus();
    first?.click();
    expect(document.activeElement).toBe(document.querySelectorAll(".hl-panel .hl-quote")[1]);
  });

  it("moves the focus to the article when the last one goes", () => {
    const scroller = show([mark(1, "Alpha")]);
    deletes()[0]?.click();
    expect(document.activeElement).toBe(scroller);
  });

  it("gives the focus back to the article when the editor closes with Done or is deleted", async () => {
    const scroller = show([mark(1, "Alpha"), mark(2, "gamma")]);
    const editor = () => document.querySelector<HTMLElement>(".hl-editor");
    const press = (label: string) =>
      [...(editor()?.querySelectorAll("button") ?? [])].find((b) => b.textContent?.includes(label))?.click();

    // Placed beside its mark a frame after it opens.
    const frame = () => new Promise((r) => requestAnimationFrame(r));
    setEditing({ id: 1 });
    await frame();
    editor()?.querySelector("textarea")?.focus();
    press("Done");
    expect(editor()).toBeNull();
    expect(document.activeElement).toBe(scroller);

    setEditing({ id: 2 });
    await frame();
    editor()?.querySelector("textarea")?.focus();
    press("Delete");
    expect(editor()).toBeNull();
    expect(document.activeElement).toBe(scroller);
  });
});
