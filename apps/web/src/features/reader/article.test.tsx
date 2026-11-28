import { QueryClient, QueryClientProvider } from "@tanstack/solid-query";
import { createSignal } from "solid-js";
import { render } from "solid-js/web";
import { afterEach, describe, expect, it } from "vitest";
import type { Entry } from "../../api/client";
import { EntryMedia } from "./Article";

const entry = (id: number, pictures: string[]): Entry =>
  ({
    id,
    feed_id: 1,
    url: null,
    media: pictures.map((url) => ({ kind: "image", url })),
    attachments: [],
  }) as unknown as Entry;

describe("EntryMedia", () => {
  let dispose = () => {};
  afterEach(() => {
    dispose();
    document.body.innerHTML = "";
  });

  it("leaves out a picture that fails, keeping the grid's count right", () => {
    const [current, setCurrent] = createSignal(
      entry(1, ["https://a.example/1.jpg", "https://a.example/2.jpg", "https://a.example/3.jpg"]),
    );
    dispose = render(
      () => (
        <QueryClientProvider client={new QueryClient()}>
          <EntryMedia entry={current()} bodyHtml="" pictures={false} />
        </QueryClientProvider>
      ),
      document.body,
    );
    const grid = () => document.querySelector<HTMLElement>(".reader-gallery");
    const images = () => [...document.querySelectorAll<HTMLImageElement>(".reader-gallery-image img")];
    expect(images().length).toBe(3);
    images()[1]?.dispatchEvent(new Event("error"));
    expect(images().map((i) => i.getAttribute("src"))).toEqual([
      "https://a.example/1.jpg",
      "https://a.example/3.jpg",
    ]);
    expect(grid()?.dataset.count).toBe("2");
    // The next entry's pictures all show.
    setCurrent(entry(2, ["https://b.example/1.jpg", "https://b.example/2.jpg"]));
    expect(images().length).toBe(2);
    expect(grid()?.dataset.count).toBe("2");
  });
});
