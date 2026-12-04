// A video's frame shown as its picture (frame.ts). It loads once it is on
// screen, a few at a time, and never plays. Once the frame is there it is
// copied to a canvas and the video is let go, which stops its download and
// frees its decoder; the copies are kept for a while, so tiles scrolled
// away and back don't load their video again.

import { createSignal, onCleanup, onMount, Show } from "solid-js";
import { FRAME_TIMEOUT_MS, frameSrc, stillWidth, takeFrameTurn } from "./frame";

/** How far outside the screen a frame starts loading. */
const AHEAD = "200px";

/** Frames kept (as canvases, at most `MAX_STILL_WIDTH` wide: about 1 MB each). */
const MAX_STILLS = 32;

/** Frames taken, by width and address; the least recently shown are dropped first. */
const stills = new Map<string, HTMLCanvasElement>();

function copyOf(from: HTMLCanvasElement): HTMLCanvasElement | undefined {
  const c = document.createElement("canvas");
  c.width = from.width;
  c.height = from.height;
  const g = c.getContext("2d");
  if (!g) return undefined;
  g.drawImage(from, 0, 0);
  return c;
}

/** A frame taken before; a copy when it is shown elsewhere (an element has one place). */
function keptStill(key: string): HTMLCanvasElement | undefined {
  const c = stills.get(key);
  if (!c) return undefined;
  stills.delete(key);
  stills.set(key, c);
  return c.isConnected ? copyOf(c) : c;
}

function keepStill(key: string, c: HTMLCanvasElement): void {
  stills.delete(key);
  stills.set(key, c);
  for (const old of stills.keys()) {
    if (stills.size <= MAX_STILLS) break;
    stills.delete(old);
  }
}

/** The video's current frame on a canvas `width` pixels wide, if it can be drawn. */
function snapshot(video: HTMLVideoElement, width: number): HTMLCanvasElement | undefined {
  const { videoWidth: vw, videoHeight: vh } = video;
  if (!vw || !vh) return undefined;
  const w = Math.min(width, vw);
  const c = document.createElement("canvas");
  c.width = w;
  c.height = Math.max(1, Math.round((w * vh) / vw));
  const g = c.getContext("2d");
  if (!g) return undefined;
  try {
    // Drawing another site's video is allowed (the canvas is only shown).
    g.drawImage(video, 0, 0, c.width, c.height);
  } catch {
    return undefined;
  }
  return c;
}

export function VideoFrame(props: { src: string; class?: string; onFail?: () => void }) {
  let video!: HTMLVideoElement;
  const [shown, setShown] = createSignal(false);
  const [still, setStill] = createSignal<HTMLCanvasElement>();
  const classes = () => ["video-frame-still", shown() && "shown", props.class].filter(Boolean).join(" ");
  onMount(() => {
    let giveBack: (() => void) | undefined;
    let timer: ReturnType<typeof setTimeout> | undefined;
    let key = "";
    let width = 0;
    let finished = false;
    const settle = () => {
      finished = true;
      clearTimeout(timer);
      giveBack?.();
      giveBack = undefined;
    };
    // Stops any download.
    const unload = () => {
      if (!video.hasAttribute("src")) return;
      video.removeAttribute("src");
      video.load();
    };
    const fail = () => {
      if (finished) return;
      settle();
      unload();
      props.onFail?.();
    };
    const show = (c: HTMLCanvasElement) => {
      c.className = classes();
      c.setAttribute("aria-hidden", "true");
      setStill(c);
    };
    const ready = () => {
      if (finished) return;
      settle();
      setShown(true);
      const c = snapshot(video, width);
      // A frame that can't be copied stays in the (paused) video.
      if (!c) return;
      keepStill(key, c);
      unload();
      show(c);
    };
    // Set here too: the attribute alone doesn't mute an element made by script everywhere.
    video.defaultMuted = true;
    video.muted = true;
    video.addEventListener("loadeddata", () => video.seeking || ready());
    video.addEventListener("seeked", ready);
    video.addEventListener("error", fail);
    // Never plays: no controls, but a media key or the OS could ask.
    video.addEventListener("play", () => video.pause());
    const start = (cssWidth: number) => {
      width = stillWidth(cssWidth, typeof devicePixelRatio === "number" ? devicePixelRatio : 1);
      key = `${width} ${props.src}`;
      const kept = keptStill(key);
      if (kept) {
        finished = true;
        setShown(true);
        show(kept);
        return;
      }
      giveBack = takeFrameTurn(() => {
        video.src = frameSrc(props.src);
        timer = setTimeout(fail, FRAME_TIMEOUT_MS);
      });
    };
    if (typeof IntersectionObserver === "undefined") start(video.clientWidth);
    else {
      const seen = new IntersectionObserver(
        (entries) => {
          const on = entries.find((e) => e.isIntersecting);
          if (!on) return;
          seen.disconnect();
          start(on.boundingClientRect.width);
        },
        { rootMargin: AHEAD },
      );
      seen.observe(video);
      onCleanup(() => seen.disconnect());
    }
    onCleanup(() => {
      settle();
      unload();
    });
  });
  return (
    <Show
      when={still()}
      fallback={
        // biome-ignore lint/a11y/noAriaHiddenOnFocusable: without controls it can't be focused; a picture like an `alt=""` one (the button around it is labelled).
        <video
          ref={video}
          class={classes()}
          muted
          playsinline
          preload="metadata"
          disablepictureinpicture
          disableremoteplayback
          aria-hidden="true"
        />
      }
    >
      {(c) => c()}
    </Show>
  );
}
