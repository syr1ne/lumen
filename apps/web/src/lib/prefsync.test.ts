import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { setTransport } from "../api/client";
import { afterSave, documentToSave, mergeServer, sameJson, startPrefSync, syncPrefsNow } from "./prefsync";
import { isDevicePref, readPref, readSyncState, type SyncState, syncedPrefs, writePref } from "./storage";

const state = (s: Partial<SyncState>): SyncState => ({ user: 1, version: 1, base: {}, pending: [], ...s });

describe("merge", () => {
  it("compares JSON structurally, ignoring key order", () => {
    expect(sameJson({ a: 1, b: [1, { c: 2 }] }, { b: [1, { c: 2 }], a: 1 })).toBe(true);
    expect(sameJson({ a: 1 }, { a: 1, b: undefined })).toBe(false);
    expect(sameJson([1, 2], [2, 1])).toBe(false);
    expect(sameJson(undefined, undefined)).toBe(true);
  });

  it("seeds an account without preferences from this device", () => {
    const r = mergeServer(undefined, 7, { prefs: {}, version: 0 }, { accent: "blue" });
    expect(r.push).toBe(true);
    expect(r.state).toEqual({ user: 7, version: 0, base: {}, pending: ["accent"] });
    expect(r.local).toEqual({ accent: "blue" });
  });

  it("doesn't give a new account the preferences another account left here", () => {
    const r = mergeServer(state({ user: 3 }), 7, { prefs: {}, version: 0 }, { trustedSites: ["a.example"] });
    expect(r.push).toBe(false);
    expect(r.local).toEqual({});
    expect(r.state).toEqual({ user: 7, version: 0, base: {}, pending: [] });
  });

  it("lets the account win on a device new to it", () => {
    const r = mergeServer(
      undefined,
      7,
      { prefs: { accent: "red" }, version: 4 },
      { accent: "blue", dimRead: false },
    );
    expect(r.push).toBe(false);
    expect(r.local).toEqual({ accent: "red" });
    // Another account signed in on this device: the same.
    const other = mergeServer(
      state({ user: 3, pending: ["dimRead"] }),
      7,
      { prefs: { accent: "red" }, version: 4 },
      {},
    );
    expect(other.local).toEqual({ accent: "red" });
    expect(other.state.pending).toEqual([]);
  });

  it("keeps changes made here unless another device changed the same key", () => {
    const before = state({
      version: 2,
      base: { accent: "blue", readerSize: 18 },
      pending: ["accent", "readerSize"],
    });
    const local = { accent: "green", readerSize: 20 };
    // Elsewhere: readerSize changed to 16 and dimRead added.
    const server = { prefs: { accent: "blue", readerSize: 16, dimRead: false }, version: 3 };
    const r = mergeServer(before, 1, server, local);
    expect(r.local).toEqual({ accent: "green", readerSize: 16, dimRead: false });
    expect(r.state).toEqual({ user: 1, version: 3, base: server.prefs, pending: ["accent"] });
    expect(r.push).toBe(true);
  });

  it("knows its own save whose answer was lost (the page closed while saving)", () => {
    // Sent [3]; the page closed before the answer; then changed back to [].
    const before = state({
      version: 2,
      base: { listCategories: [] },
      pending: ["listCategories"],
      sent: { listCategories: [3] },
    });
    // The account has [3]: this device's own save, so the newer [] stays.
    const r = mergeServer(before, 1, { prefs: { listCategories: [3] }, version: 3 }, { listCategories: [] });
    expect(r.local).toEqual({ listCategories: [] });
    expect(r.push).toBe(true);
    expect(r.state).toEqual({
      user: 1,
      version: 3,
      base: { listCategories: [3] },
      pending: ["listCategories"],
    });
    // Another device's value (neither seen nor sent here) still wins.
    const other = mergeServer(
      before,
      1,
      { prefs: { listCategories: [5] }, version: 3 },
      { listCategories: [] },
    );
    expect(other.local).toEqual({ listCategories: [5] });
    expect(other.state.pending).toEqual([]);
  });

  it("keeps a removal made here", () => {
    const r = mergeServer(
      state({ base: { accent: "blue" }, pending: ["accent"] }),
      1,
      { prefs: { accent: "blue" }, version: 1 },
      {},
    );
    expect(r.local).toEqual({});
    expect(documentToSave(r.state, r.local)).toEqual({});
  });

  it("builds the document to save and what stays pending after it", () => {
    const s = state({ base: { a: 1, b: 2 }, pending: ["b", "c"] });
    const sent = documentToSave(s, { a: 9, b: 3, c: 4 });
    // `a` wasn't changed here, so the base value is sent.
    expect(sent).toEqual({ a: 1, b: 3, c: 4 });
    // `c` changed again while saving.
    const after = afterSave(s, sent, { prefs: sent, version: 2 }, { a: 1, b: 3, c: 5 });
    expect(after).toEqual({ user: 1, version: 2, base: sent, pending: ["c"] });
  });
});

describe("storage", () => {
  beforeEach(() => localStorage.clear());

  it("marks synced preferences pending and keeps per-device ones local", () => {
    writePref("accent", "blue");
    writePref("theme", "dark");
    writePref("device.paneWidth", 300);
    writePref("customCss", "body{}");
    expect(readSyncState()?.pending).toEqual(["accent"]);
    expect(syncedPrefs()).toEqual({ accent: "blue" });
    expect(isDevicePref("phoneSidebarSide")).toBe(true);
    expect(isDevicePref("keys.custom")).toBe(false);
    // Writing the same value again isn't a change.
    writePref("accent", "blue");
    expect(readSyncState()?.pending).toEqual(["accent"]);
  });
});

/** A fake server holding one account's document. */
function fakeServer(initial: { prefs: Record<string, unknown>; version: number }) {
  const server = { ...initial, puts: 0, conflicts: 0 };
  setTransport(async (req) => {
    if (req.method === "GET")
      return Response.json({ prefs: server.prefs, version: server.version, updated_at: null });
    const body = (await req.json()) as { prefs: Record<string, unknown>; version: number };
    server.puts++;
    if (body.version !== server.version) {
      server.conflicts++;
      return Response.json({ error: "stale", message: "stale" }, { status: 409 });
    }
    server.prefs = body.prefs;
    server.version++;
    return Response.json({ prefs: server.prefs, version: server.version, updated_at: null });
  });
  return server;
}

describe("sync", () => {
  let stop: (() => void) | undefined;
  beforeEach(() => localStorage.clear());
  afterEach(() => stop?.());

  it("loads the account's preferences, then saves changes made here", async () => {
    const server = fakeServer({ prefs: { accent: "red", readerSize: 20 }, version: 5 });
    writePref("accent", "blue"); // before sign-in: the account wins
    stop = startPrefSync(1);
    await syncPrefsNow();
    expect(readPref("accent")).toBe("red");
    expect(readPref("readerSize")).toBe(20);

    writePref("dimRead", false);
    writePref("theme", "dark");
    await syncPrefsNow();
    expect(server.version).toBe(6);
    expect(server.prefs).toEqual({ accent: "red", readerSize: 20, dimRead: false });
    expect(readSyncState()?.pending).toEqual([]);
  });

  it("merges and retries when another device saved first", async () => {
    const server = fakeServer({ prefs: { accent: "red" }, version: 1 });
    stop = startPrefSync(1);
    await syncPrefsNow();
    // Another device saves while this one changes something else.
    server.prefs = { accent: "red", readerSize: 22 };
    server.version = 2;
    writePref("dimRead", false);
    await syncPrefsNow();
    expect(server.conflicts).toBe(1);
    expect(server.prefs).toEqual({ accent: "red", readerSize: 22, dimRead: false });
    expect(readPref("readerSize")).toBe(22);
  });

  it("lets the other device win when both changed the same preference", async () => {
    const server = fakeServer({ prefs: { accent: "red" }, version: 1 });
    stop = startPrefSync(1);
    await syncPrefsNow();
    server.prefs = { accent: "green" };
    server.version = 2;
    writePref("accent", "blue");
    await syncPrefsNow();
    expect(server.prefs).toEqual({ accent: "green" });
    expect(readPref("accent")).toBe("green");
  });
});
