import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { setTransport } from "../../api/client";
import { readPref, writePref } from "../../lib/storage";
import { whileSignedIn } from "../auth/account";
import {
  ensurePlayback,
  isNearEnd,
  MIN_RESUME,
  newer,
  type PlaybackState,
  playbackOf,
  playbackSignedIn,
  resetPlaybackForTests,
  resumeAt,
  SaveThrottle,
  savePlayback,
  setPlaybackAccount,
} from "./playback";

const state = (s: Partial<PlaybackState>): PlaybackState => ({
  position: 0,
  completed: false,
  updatedAt: 1,
  ...s,
});

describe("resume rules", () => {
  it("resumes where it stopped", () => {
    expect(resumeAt(state({ position: 125.5, duration: 1800 }))).toBe(125.5);
    expect(resumeAt(state({ position: 125.5 }), 1800)).toBe(125.5);
  });

  it("starts over when played, barely started or at the end", () => {
    expect(resumeAt(undefined)).toBe(0);
    expect(resumeAt(state({ position: 900, completed: true, duration: 1800 }))).toBe(0);
    expect(resumeAt(state({ position: MIN_RESUME - 0.5 }))).toBe(0);
    expect(resumeAt(state({ position: 1797, duration: 1800 }))).toBe(0);
    // The file's real length wins over the saved one.
    expect(resumeAt(state({ position: 1797, duration: 3600 }), 1800)).toBe(0);
  });

  it("counts the last seconds as the end", () => {
    expect(isNearEnd(1796, 1800)).toBe(true);
    expect(isNearEnd(1790, 1800)).toBe(false);
    expect(isNearEnd(10, undefined)).toBe(false);
    expect(isNearEnd(0, 0)).toBe(false);
  });

  it("keeps the newer state, and a dirty one on a tie", () => {
    const a = state({ position: 1, updatedAt: 10 });
    const b = state({ position: 2, updatedAt: 20 });
    expect(newer(a, b)).toBe(b);
    expect(newer(b, a)).toBe(b);
    expect(newer(undefined, a)).toBe(a);
    const dirty = state({ position: 3, updatedAt: 20, dirty: true });
    expect(newer(dirty, b)).toBe(dirty);
    // An unsent save made over the server's copy of 20 (by the server's
    // clock): a copy saved after that wins, whatever this device's clock says.
    const ahead = state({ position: 4, updatedAt: 999, dirty: true, base: 20 });
    expect(newer(ahead, state({ position: 5, updatedAt: 30 }))).toMatchObject({ position: 5 });
    expect(newer(state({ position: 5, updatedAt: 30 }), ahead)).toMatchObject({ position: 5 });
    expect(newer(ahead, b)).toBe(ahead);
  });
});

describe("save throttling", () => {
  it("saves at most every interval, and only after moving", () => {
    let now = 0;
    const t = new SaveThrottle(10_000, () => now);
    t.reset();
    now = 5_000;
    expect(t.due(5)).toBe(false);
    now = 10_000;
    expect(t.due(10)).toBe(true);
    now = 15_000;
    expect(t.due(15)).toBe(false);
    // Paused: the position didn't move, nothing to save.
    now = 30_000;
    expect(t.due(10.4)).toBe(false);
    now = 31_000;
    expect(t.due(31)).toBe(true);
  });

  it("starts the interval again after a pause or seek save", () => {
    let now = 0;
    const t = new SaveThrottle(10_000, () => now);
    now = 9_000;
    t.mark(9);
    now = 12_000;
    expect(t.due(12)).toBe(false);
    now = 19_000;
    expect(t.due(19)).toBe(true);
  });
});

describe("sync", () => {
  const sent: { method: string; url: string; body: unknown; keepalive: boolean }[] = [];
  let online = true;
  /** Holds the answers back until called (a slow server). */
  let answer: Promise<void> | undefined;
  /** What the server has for one entry (GET /entries/{id}/playback), when set. */
  let onServer: Record<number, { position_secs: number; updated_at: string }> = {};
  beforeEach(() => {
    localStorage.clear();
    resetPlaybackForTests();
    setPlaybackAccount(1);
    sent.length = 0;
    online = true;
    answer = undefined;
    onServer = {};
    setTransport(async (req) => {
      const body = req.method === "GET" ? undefined : await req.json();
      sent.push({ method: req.method, url: new URL(req.url).pathname, body, keepalive: req.keepalive });
      await answer;
      if (!online) throw new TypeError("offline");
      const url = new URL(req.url).pathname;
      const json = (data: unknown) =>
        new Response(JSON.stringify(data), { status: 200, headers: { "content-type": "application/json" } });
      if (url === "/api/v1/playback")
        return json({
          items: [
            {
              entry_id: 7,
              position_secs: 300,
              duration_secs: 1200,
              completed: false,
              updated_at: "2026-11-27T10:00:00Z",
            },
          ],
        });
      if (url === "/api/v1/playback/import") return json({ imported: 1 });
      const one = /^\/api\/v1\/entries\/(\d+)\/playback$/.exec(url);
      if (req.method === "GET" && one) {
        const id = Number(one[1]);
        const p = onServer[id];
        return json({
          entry_id: id,
          position_secs: p?.position_secs ?? 0,
          duration_secs: null,
          completed: false,
          completed_at: null,
          updated_at: p?.updated_at ?? null,
        });
      }
      const b = body as { position_secs: number; duration_secs: number | null; completed: boolean };
      return json({
        entry_id: 5,
        position_secs: b.position_secs,
        duration_secs: b.duration_secs,
        completed: b.completed,
        updated_at: "2026-11-27T11:00:00Z",
      });
    });
  });
  afterEach(() => resetPlaybackForTests());

  it("saves here at once and on the server, with keepalive when asked", async () => {
    await savePlayback(5, { position: 42, duration: 600, completed: false }, { keepalive: true });
    expect(sent).toEqual([
      {
        method: "PUT",
        url: "/api/v1/entries/5/playback",
        body: { position_secs: 42, duration_secs: 600, completed: false },
        keepalive: true,
      },
    ]);
    expect(playbackOf(5)).toMatchObject({ position: 42, updatedAt: Date.parse("2026-11-27T11:00:00Z") });
    expect(playbackOf(5)?.dirty).toBeFalsy();
    expect(readPref("device.playback.1")).toHaveProperty("5");
  });

  it("keeps offline saves and sends them later", async () => {
    online = false;
    await savePlayback(5, { position: 90, completed: false });
    expect(playbackOf(5)).toMatchObject({ position: 90, dirty: true });
    online = true;
    sent.length = 0;
    await ensurePlayback();
    expect(sent.map((s) => `${s.method} ${s.url}`)).toEqual([
      "GET /api/v1/entries/5/playback",
      "PUT /api/v1/entries/5/playback",
      "GET /api/v1/playback",
    ]);
    expect(playbackOf(5)?.dirty).toBeFalsy();
    expect(playbackOf(7)).toMatchObject({ position: 300, duration: 1200, completed: false });
  });

  it("doesn't send an offline save over a later one another device made meanwhile", async () => {
    // Where this device last saw entry 5: 2:00, saved on the server at 10:00.
    await savePlayback(5, { position: 120, completed: false });
    expect(playbackOf(5)).toMatchObject({ position: 120, updatedAt: Date.parse("2026-11-27T11:00:00Z") });
    // Played on offline to 5:00, on a clock a day ahead (it can't be trusted).
    online = false;
    const clock = vi.spyOn(Date, "now").mockReturnValue(Date.parse("2026-11-28T12:00:00Z"));
    try {
      await savePlayback(5, { position: 300, completed: false });
    } finally {
      clock.mockRestore();
    }
    // Meanwhile another device played it to 40:00.
    onServer[5] = { position_secs: 2400, updated_at: "2026-11-27T11:30:00Z" };
    online = true;
    sent.length = 0;
    window.dispatchEvent(new Event("online"));
    await vi.waitFor(() => expect(playbackOf(5)?.dirty).toBeFalsy());
    expect(sent.map((s) => `${s.method} ${s.url}`)).toEqual(["GET /api/v1/entries/5/playback"]);
    expect(playbackOf(5)).toMatchObject({ position: 2400 });
  });

  it("sends an offline save when nobody saved that episode since", async () => {
    await savePlayback(5, { position: 120, completed: false });
    online = false;
    await savePlayback(5, { position: 300, completed: false });
    // The server still has this device's last save.
    onServer[5] = { position_secs: 120, updated_at: "2026-11-27T11:00:00Z" };
    online = true;
    sent.length = 0;
    window.dispatchEvent(new Event("online"));
    await vi.waitFor(() => expect(playbackOf(5)?.dirty).toBeFalsy());
    expect(sent.map((s) => `${s.method} ${s.url} ${JSON.stringify(s.body ?? null)}`)).toEqual([
      "GET /api/v1/entries/5/playback null",
      `PUT /api/v1/entries/5/playback ${JSON.stringify({ position_secs: 300, duration_secs: null, completed: false })}`,
    ]);
  });

  it("moves positions saved per device to the account once", async () => {
    writePref("positions", { "3": 61, "4": 0, bad: 5 });
    await ensurePlayback();
    expect(sent[0]).toMatchObject({
      method: "POST",
      url: "/api/v1/playback/import",
      body: { items: [{ entry_id: 3, position_secs: 61 }] },
    });
    expect(readPref("positions")).toBeUndefined();
  });

  it("keeps each account's positions apart on this device", async () => {
    online = false;
    await savePlayback(5, { position: 90, completed: false });
    online = true;
    // Another account signs in here: account 1's unsent save isn't shown or sent.
    setPlaybackAccount(2);
    expect(playbackOf(5)).toBeUndefined();
    sent.length = 0;
    await ensurePlayback();
    expect(sent.map((s) => `${s.method} ${s.url}`)).toEqual(["GET /api/v1/playback"]);
    expect(readPref("device.playback.2")).not.toHaveProperty("5");
    // Account 1 again: its save goes out now.
    setPlaybackAccount(1);
    expect(playbackOf(5)).toMatchObject({ position: 90, dirty: true });
    sent.length = 0;
    await ensurePlayback();
    expect(sent.find((s) => s.method === "PUT")).toMatchObject({ url: "/api/v1/entries/5/playback" });
  });

  it("sends nothing more of an account's once another tab signs in as someone else", async () => {
    online = false;
    await savePlayback(5, { position: 90, completed: false });
    online = true;
    sent.length = 0;
    const stop = whileSignedIn(1, [() => playbackSignedIn(1)], () => {});
    // Another tab signs in as account 2: the cookie is now theirs, though
    // this tab hasn't checked its session yet.
    window.dispatchEvent(
      new StorageEvent("storage", { key: "lumen-account", newValue: JSON.stringify({ user: 2, at: 1 }) }),
    );
    // The connection comes back: account 1's unsent save stays on this device.
    window.dispatchEvent(new Event("online"));
    await savePlayback(6, { position: 30, completed: false });
    await ensurePlayback();
    await new Promise((resolve) => setTimeout(resolve, 0));
    expect(sent).toEqual([]);
    expect(readPref("device.playback.1")).toHaveProperty("5");
    stop();
    // Account 1 signs in again: it goes out then.
    setPlaybackAccount(1);
    await ensurePlayback();
    expect(sent.find((s) => s.method === "PUT")).toMatchObject({ url: "/api/v1/entries/5/playback" });
  });

  it("doesn't put an answer that came after the account changed into the new account's copy", async () => {
    let release = () => {};
    answer = new Promise((resolve) => {
      release = resolve;
    });
    const saving = savePlayback(5, { position: 42, completed: false });
    setPlaybackAccount(2);
    release();
    await saving;
    expect(playbackOf(5)).toBeUndefined();
    expect(readPref("device.playback.2")).toBeUndefined();
  });

  it("keeps and sends nothing while signed out, and drops the copy no account owns", async () => {
    setPlaybackAccount(undefined);
    await savePlayback(5, { position: 42, completed: false });
    await ensurePlayback();
    expect(sent).toEqual([]);
    // From before positions were kept per account: unsent, and nobody knows whose.
    writePref("device.playback", { "8": { position: 30, completed: false, updatedAt: 1, dirty: true } });
    setPlaybackAccount(3);
    await ensurePlayback();
    expect(sent.map((s) => `${s.method} ${s.url}`)).toEqual(["GET /api/v1/playback"]);
    expect(playbackOf(8)).toBeUndefined();
    expect(readPref("device.playback")).toBeUndefined();
  });
});
