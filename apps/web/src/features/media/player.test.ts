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
});
