import { afterEach, describe, expect, it, vi } from "vitest";

const saves: { id: number; position: number }[] = [];
vi.mock("./playback", async (original) => ({
  ...(await original<typeof import("./playback")>()),
  savePlayback: (id: number, s: { position: number }) => {
    saves.push({ id, position: s.position });
    return Promise.resolve();
  },
  fetchPlayback: () => new Promise(() => {}),
}));

// jsdom's media elements don't play: remember the element and resolve.
let audio: HTMLMediaElement | undefined;
HTMLMediaElement.prototype.play = function (this: HTMLMediaElement) {
  audio = this;
  return Promise.resolve();
};
HTMLMediaElement.prototype.pause = () => {};
HTMLMediaElement.prototype.load = () => {};

// The OS media controls: which actions the page handles right now.
const handlers = new Map<string, unknown>();
Object.defineProperty(navigator, "mediaSession", {
  configurable: true,
  value: {
    metadata: null,
    playbackState: "none",
    setActionHandler: (action: string, handler: unknown) => {
      if (handler) handlers.set(action, handler);
      else handlers.delete(action);
    },
  },
});

const { play, stop } = await import("./player");

describe("player saves", () => {
  afterEach(() => {
    stop();
    vi.useRealTimers();
    saves.length = 0;
  });

  it("saves a run of seeks (dragging the position) once, after it settles", () => {
    vi.useFakeTimers();
    play({ entryId: 7, title: "Episode", feedTitle: "Feed", src: "https://cdn.example/ep.mp3" });
    const a = audio as HTMLMediaElement;
    a.dispatchEvent(new Event("loadedmetadata"));
    for (let i = 1; i <= 20; i++) {
      a.currentTime = i * 10;
      a.dispatchEvent(new Event("seeked"));
    }
    expect(saves).toEqual([]);
    vi.advanceTimersByTime(1000);
    expect(saves).toEqual([{ id: 7, position: 200 }]);
  });

  it("a pause saves at once and drops the pending seek save", () => {
    vi.useFakeTimers();
    play({ entryId: 8, title: "Episode", feedTitle: "Feed", src: "https://cdn.example/ep2.mp3" });
    const a = audio as HTMLMediaElement;
    a.dispatchEvent(new Event("loadedmetadata"));
    a.currentTime = 42;
    a.dispatchEvent(new Event("seeked"));
    a.dispatchEvent(new Event("pause"));
    vi.advanceTimersByTime(1000);
    expect(saves).toEqual([{ id: 8, position: 42 }]);
  });

  it("doesn't save a paused episode again on hiding the page or closing it (another device may be further)", () => {
    vi.useFakeTimers();
    const hidden = vi.spyOn(document, "visibilityState", "get").mockReturnValue("hidden");
    try {
      play({ entryId: 10, title: "Episode", feedTitle: "Feed", src: "https://cdn.example/ep4.mp3" });
      const a = audio as HTMLMediaElement;
      a.dispatchEvent(new Event("loadedmetadata"));
      a.currentTime = 120;
      a.dispatchEvent(new Event("pause"));
      expect(saves).toEqual([{ id: 10, position: 120 }]);
      // Paused where it was saved: switching tabs, leaving or closing the
      // player would put 120 back over a later position from another device.
      document.dispatchEvent(new Event("visibilitychange"));
      window.dispatchEvent(new Event("pagehide"));
      stop();
      expect(saves).toEqual([{ id: 10, position: 120 }]);
      // Never started (autoplay refused) where the account had it: nothing to save either.
      play({ entryId: 11, title: "Episode", feedTitle: "Feed", src: "https://cdn.example/ep5.mp3" });
      // A new file starts at 0 (jsdom doesn't load it).
      (audio as HTMLMediaElement).currentTime = 0;
      (audio as HTMLMediaElement).dispatchEvent(new Event("loadedmetadata"));
      document.dispatchEvent(new Event("visibilitychange"));
      expect(saves).toEqual([{ id: 10, position: 120 }]);
      // Moved while paused (a seek not yet saved): hiding the page saves it.
      const b = audio as HTMLMediaElement;
      b.currentTime = 300;
      b.dispatchEvent(new Event("seeked"));
      document.dispatchEvent(new Event("visibilitychange"));
      expect(saves).toEqual([
        { id: 10, position: 120 },
        { id: 11, position: 300 },
      ]);
    } finally {
      hidden.mockRestore();
    }
  });

  it("stops without saving when the signed-in account changed", () => {
    vi.useFakeTimers();
    play({ entryId: 9, title: "Episode", feedTitle: "Feed", src: "https://cdn.example/ep3.mp3" });
    const a = audio as HTMLMediaElement;
    a.dispatchEvent(new Event("loadedmetadata"));
    a.currentTime = 30;
    a.dispatchEvent(new Event("seeked"));
    stop({ save: false });
    // Nor later: the pending seek save, the pause or the page going away.
    a.dispatchEvent(new Event("pause"));
    document.dispatchEvent(new Event("visibilitychange"));
    vi.advanceTimersByTime(1000);
    expect(saves).toEqual([]);
  });

  it("gives the media keys back to the page's other players once it closes", () => {
    play({ entryId: 12, title: "Episode", feedTitle: "Feed", src: "https://cdn.example/ep6.mp3" });
    expect([...handlers.keys()].sort()).toEqual([
      "pause",
      "play",
      "seekbackward",
      "seekforward",
      "seekto",
      "stop",
    ]);
    // Closed: play / pause keys reach an article's video again, not an empty player.
    stop();
    expect([...handlers.keys()]).toEqual([]);
    play({ entryId: 13, title: "Episode", feedTitle: "Feed", src: "https://cdn.example/ep7.mp3" });
    expect(handlers.has("play")).toBe(true);
  });
});
