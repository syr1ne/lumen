import { render } from "solid-js/web";
import { afterEach, beforeAll, describe, expect, it, vi } from "vitest";
import { setProxyImages } from "../../lib/prefs";
import {
  FRAME_AT,
  FRAME_TIMEOUT_MS,
  frameOf,
  frameSrc,
  MAX_FRAME_LOADS,
  stillWidth,
  takeFrameTurn,
  videoFileOf,
} from "./frame";
import { VideoFrame } from "./VideoFrame";

const entry = (media: unknown[], attachments: unknown[] = []) =>
  ({ media, attachments }) as unknown as Parameters<typeof frameOf>[0];

const mp4 = { kind: "video", url: "https://cdn.example/clip.mp4", mime: "video/mp4" };

describe("frameOf", () => {
  afterEach(() => {
    setProxyImages(false);
    vi.unstubAllGlobals();
  });

  it("takes a frame of a video file when there is no picture", () => {
    expect(frameOf(entry([mp4]), undefined)).toBe("https://cdn.example/clip.mp4");
    // By extension, without a MIME type; a WebM enclosure among the attachments.
    expect(frameOf(entry([{ kind: "video", url: "https://cdn.example/v.webm?x=1" }]), undefined)).toBe(
      "https://cdn.example/v.webm?x=1",
    );
    expect(
      frameOf(entry([], [{ url: "https://cdn.example/ep.bin", mime: "video/mp4", rel: null }]), undefined),
    ).toBe("https://cdn.example/ep.bin");
  });

  it("keeps the feed's picture", () => {
    expect(frameOf(entry([mp4]), "https://cdn.example/poster.jpg")).toBeUndefined();
  });

  it("has nothing for players, streams and odd addresses", () => {
    const none = [
      { kind: "video", url: "https://www.youtube.com/watch?v=dQw4w9WgXcQ" },
      { kind: "video", url: "https://vimeo.com/123456" },
      { kind: "video", url: "https://cdn.example/live.m3u8" },
      { kind: "video", url: "blob:https://x/1", mime: "video/mp4" },
      { kind: "video", url: "data:video/mp4;base64,AAAA", mime: "video/mp4" },
      { kind: "audio", url: "https://cdn.example/ep.mp3" },
    ];
    for (const m of none) expect(frameOf(entry([m]), undefined), m.url).toBeUndefined();
    expect(
      frameOf(entry([], [{ url: "https://x/t.vtt", mime: "video/mp4", rel: "transcript" }]), undefined),
    ).toBe(undefined);
    expect(frameOf(entry([]), undefined)).toBeUndefined();
  });

  it("skips past a player to the file", () => {
    expect(videoFileOf(entry([{ kind: "video", url: "https://youtu.be/dQw4w9WgXcQ" }, mp4]))).toBe(mp4.url);
  });

  it("loads nothing from video hosts while pictures go through the server, or to save data", () => {
    setProxyImages(true);
    expect(frameOf(entry([mp4]), undefined)).toBeUndefined();
    setProxyImages(false);
    vi.stubGlobal("navigator", { ...navigator, connection: { saveData: true } });
    expect(frameOf(entry([mp4]), undefined)).toBeUndefined();
    vi.stubGlobal("navigator", { ...navigator, connection: { effectiveType: "2g" } });
    expect(frameOf(entry([mp4]), undefined)).toBeUndefined();
    vi.stubGlobal("navigator", { ...navigator, connection: { effectiveType: "4g" } });
    expect(frameOf(entry([mp4]), undefined)).toBe(mp4.url);
  });
});

describe("frameSrc", () => {
  it("asks for the moment to paint", () => {
    expect(frameSrc("https://cdn.example/a.mp4")).toBe(`https://cdn.example/a.mp4#t=${FRAME_AT}`);
    expect(frameSrc("https://cdn.example/a.mp4?s=1#t=30")).toBe(
      `https://cdn.example/a.mp4?s=1#t=${FRAME_AT}`,
    );
  });
});

describe("takeFrameTurn", () => {
  it("loads a few at a time; a turn given back starts the next", () => {
    const started: number[] = [];
    const turns = Array.from({ length: MAX_FRAME_LOADS + 2 }, (_, i) => takeFrameTurn(() => started.push(i)));
    expect(started).toEqual([...Array(MAX_FRAME_LOADS).keys()]);
    // One still waiting leaves the queue without starting.
    turns[MAX_FRAME_LOADS]?.();
    turns[0]?.();
    expect(started).toEqual([...Array(MAX_FRAME_LOADS).keys(), MAX_FRAME_LOADS + 1]);
    // Giving a turn back twice frees one place only.
    turns[0]?.();
    for (const give of turns) give();
    const later: number[] = [];
    const more = Array.from({ length: MAX_FRAME_LOADS + 1 }, (_, i) => takeFrameTurn(() => later.push(i)));
    expect(later).toHaveLength(MAX_FRAME_LOADS);
    for (const give of more) give();
  });
});

describe("VideoFrame", () => {
  beforeAll(() => {
    // jsdom has no media pipeline.
    HTMLMediaElement.prototype.load = () => {};
    HTMLMediaElement.prototype.pause = () => {};
  });
  let dispose = () => {};
  afterEach(() => {
    dispose();
    document.body.innerHTML = "";
    vi.useRealTimers();
  });

  const mount = (onFail = () => {}, src = "https://cdn.example/a.mp4") => {
    const root = document.createElement("div");
    document.body.append(root);
    dispose = render(() => <VideoFrame src={src} onFail={onFail} />, root);
    return { root, video: root.querySelector("video") as HTMLVideoElement };
  };

  it("loads the frame paused and muted, and shows it once painted", () => {
    const { video } = mount();
    expect(video.getAttribute("src")).toBe(`https://cdn.example/a.mp4#t=${FRAME_AT}`);
    expect(video.muted).toBe(true);
    expect(video.autoplay).toBe(false);
    expect(video.getAttribute("preload")).toBe("metadata");
    expect(video.classList.contains("shown")).toBe(false);
    video.dispatchEvent(new Event("loadeddata"));
    expect(video.classList.contains("shown")).toBe(true);
  });

  it("gives up on an error or after a while, and stops loading when unmounted", () => {
    vi.useFakeTimers();
    const onFail = vi.fn();
    const { video } = mount(onFail);
    video.dispatchEvent(new Event("error"));
    expect(onFail).toHaveBeenCalledTimes(1);
    expect(video.hasAttribute("src")).toBe(false);
    dispose();

    const slow = vi.fn();
    const second = mount(slow);
    vi.advanceTimersByTime(FRAME_TIMEOUT_MS);
    expect(slow).toHaveBeenCalledTimes(1);
    dispose();

    const third = mount();
    expect(third.video.hasAttribute("src")).toBe(true);
    dispose();
    expect(third.video.hasAttribute("src")).toBe(false);
    expect(second.video.hasAttribute("src")).toBe(false);
  });

  it("keeps the frame on a canvas, lets the video go, and shows it again without loading", () => {
    const draw = vi.fn();
    const getContext = vi
      .spyOn(HTMLCanvasElement.prototype, "getContext")
      .mockReturnValue({ drawImage: draw } as unknown as CanvasRenderingContext2D);
    const src = "https://cdn.example/kept.mp4";
    const first = mount(() => {}, src);
    Object.defineProperties(first.video, { videoWidth: { value: 1280 }, videoHeight: { value: 720 } });
    first.video.dispatchEvent(new Event("seeked"));
    const canvas = first.root.querySelector("canvas") as HTMLCanvasElement;
    expect(canvas.classList.contains("shown")).toBe(true);
    expect([canvas.width, canvas.height]).toEqual([320, 180]);
    expect(draw).toHaveBeenCalledWith(first.video, 0, 0, 320, 180);
    expect(first.root.querySelector("video")).toBeNull();
    expect(first.video.hasAttribute("src")).toBe(false);
    dispose();

    const again = mount(() => {}, src);
    expect(again.root.querySelector("video")).toBeNull();
    expect(again.root.querySelector("canvas")).toBe(canvas);
    getContext.mockRestore();
  });
});

describe("stillWidth", () => {
  it("keeps frames at thumbnail widths, at most 640 pixels", () => {
    expect(stillWidth(64, 2)).toBe(160);
    expect(stillWidth(262, 1)).toBe(320);
    expect(stillWidth(300, 2)).toBe(640);
    expect(stillWidth(600, 3)).toBe(640);
    expect(stillWidth(0, 1)).toBe(320);
  });
});
