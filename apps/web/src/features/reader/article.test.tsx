import { QueryClient, QueryClientProvider } from "@tanstack/solid-query";
import { createSignal } from "solid-js";
import { render } from "solid-js/web";
import { afterEach, describe, expect, it } from "vitest";
import type { Entry } from "../../api/client";
import { Artwork } from "../media/PlayerBar";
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
    // A thumbnail that fails tries the picture itself once, then leaves.
    images()[1]?.dispatchEvent(new Event("error"));
    expect(images()[1]?.getAttribute("src")).toBe("https://a.example/2.jpg");
    images()[1]?.dispatchEvent(new Event("error"));
    expect(images().map((i) => new URL(i.src).searchParams.get("url"))).toEqual([
      "https://a.example/1.jpg",
      "https://a.example/3.jpg",
    ]);
    expect(grid()?.dataset.count).toBe("2");
    // The next entry's pictures all show.
    setCurrent(entry(2, ["https://b.example/1.jpg", "https://b.example/2.jpg"]));
    expect(images().length).toBe(2);
    expect(grid()?.dataset.count).toBe("2");
  });

  it("plays the next entry's video, not the last one's, when the reader moves on", () => {
    const withVideo = (id: number, url: string, extra: Partial<Entry> = {}): Entry =>
      ({
        ...entry(id, [`https://p.example/${id}.jpg`]),
        media: [
          { kind: "video", url, mime: "video/mp4" },
          { kind: "image", url: `https://p.example/${id}.jpg` },
        ],
        ...extra,
      }) as unknown as Entry;
    const [current, setCurrent] = createSignal(withVideo(1, "https://a.example/1.mp4"));
    dispose = render(
      () => (
        <QueryClientProvider client={new QueryClient()}>
          <EntryMedia entry={current()} bodyHtml="" pictures={false} />
        </QueryClientProvider>
      ),
      document.body,
    );
    const player = () => document.querySelector<HTMLVideoElement>("video.video-file");
    const first = player();
    expect(first?.getAttribute("src")).toBe("https://a.example/1.mp4");
    // The same entry again (refetched after a star): the same player, still playing.
    setCurrent(
      withVideo(1, "https://a.example/1.mp4", { starred_at: "2026-01-01T00:00:00Z" } as Partial<Entry>),
    );
    expect(player()).toBe(first);
    // The next entry (already loaded, so the reader stays mounted).
    setCurrent(withVideo(2, "https://b.example/2.mp4"));
    expect(player()?.getAttribute("src")).toBe("https://b.example/2.mp4");
    expect(player()?.getAttribute("poster")).toContain("p.example/2.jpg");
    // Then one on YouTube: its player, not the file's.
    setCurrent(withVideo(3, "https://www.youtube.com/watch?v=abcdefghijk"));
    expect(player()).toBeNull();
    expect(document.querySelector("iframe")?.getAttribute("src")).toContain("abcdefghijk");
  });

  it("shows the grid's pictures as copies sized to its tiles (lu-x7j)", () => {
    const pics = ["https://a.example/1.jpg", "https://a.example/2.jpg", "https://a.example/3.jpg"];
    dispose = render(
      () => (
        <QueryClientProvider client={new QueryClient()}>
          <EntryMedia entry={entry(1, pics)} bodyHtml="" pictures={false} columnWidth={() => 720} />
        </QueryClientProvider>
      ),
      document.body,
    );
    const images = [...document.querySelectorAll<HTMLImageElement>(".reader-gallery-image img")];
    // Four 180-pixel tiles across 720 (one device pixel per CSS pixel here): 320-pixel copies.
    expect(images.map((i) => i.getAttribute("src"))).toEqual(
      pics.map((p) => `/api/v1/proxy/image?url=${encodeURIComponent(p)}&w=320`),
    );
    expect(images.every((i) => i.getAttribute("decoding") === "async")).toBe(true);
  });

  it("shows an episode's artwork as a thumbnail (lu-x7j)", () => {
    const art = "https://a.example/cover.jpg";
    const episode = {
      ...entry(1, [art]),
      media: [
        { kind: "image", url: art },
        { kind: "audio", url: "https://a.example/ep.mp3" },
      ],
    } as unknown as Entry;
    dispose = render(
      () => (
        <QueryClientProvider client={new QueryClient()}>
          <EntryMedia entry={episode} bodyHtml="" pictures={false} />
        </QueryClientProvider>
      ),
      document.body,
    );
    expect(document.querySelector(".episode-art")?.getAttribute("src")).toBe(
      `/api/v1/proxy/image?url=${encodeURIComponent(art)}&w=160`,
    );
  });
});

describe("Artwork", () => {
  it("loads a thumbnail as wide as it is shown, not the original (lu-x7j)", () => {
    const art = "https://a.example/cover.jpg";
    const dispose = render(
      () => (
        <>
          <Artwork src={art} class="player-art" size={48} />
          <Artwork src={art} class="xp-art" size={320} />
        </>
      ),
      document.body,
    );
    const [bar, full] = [...document.querySelectorAll("img")];
    expect(bar?.getAttribute("src")).toBe(`/api/v1/proxy/image?url=${encodeURIComponent(art)}&w=160`);
    expect(full?.getAttribute("src")).toBe(`/api/v1/proxy/image?url=${encodeURIComponent(art)}&w=320`);
    // A thumbnail the server can't make: the picture itself.
    bar?.dispatchEvent(new Event("error"));
    expect(bar?.getAttribute("src")).toBe(art);
    dispose();
    document.body.innerHTML = "";
  });
});
