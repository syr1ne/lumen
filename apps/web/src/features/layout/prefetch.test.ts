import type { QueryClient } from "@tanstack/solid-query";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { Library } from "../../api/client";
import { keys } from "../../api/queries";
import {
  installIntentPrefetch,
  LINK_DWELL_MS,
  listFilterForLink,
  mayPrefetch,
  ROW_DWELL_MS,
} from "./prefetch";
import { listFilter } from "./state";

const library: Library = {
  folders: [],
  subscriptions: [
    {
      id: 1,
      feed_id: 10,
      title: "F",
      url: "https://f.example/feed",
      view_type: 0,
      sort_order: 1,
      created_at: "2026-11-27T00:00:00Z",
      unread_count: 3,
      error_count: 0,
      hidden: false,
      paused: false,
      mute_notifications: false,
    },
  ],
};

describe("listFilterForLink", () => {
  it("asks for the list as the timeline would", () => {
    expect(listFilterForLink("/feed/10", library)).toEqual(
      listFilter({ kind: "feed", feedId: 10 }, library, "", false),
    );
    expect(listFilterForLink("/view/0", library)).toEqual(
      listFilter({ kind: "view", view: 0 }, library, "", false),
    );
    expect(listFilterForLink("/starred", library)).toEqual(
      listFilter({ kind: "starred" }, library, "", false),
    );
  });
  it("leaves alone what isn't a list it may fetch", () => {
    expect(listFilterForLink("/feed/10", undefined)).toBeUndefined();
    expect(listFilterForLink("/hidden/feed/10", library)).toBeUndefined();
    expect(listFilterForLink("/highlights", library)).toBeUndefined();
    expect(listFilterForLink("/settings/library", library)).toBeUndefined();
    expect(listFilterForLink("https://elsewhere.example/feed/10", library)).toBeUndefined();
  });
});

describe("mayPrefetch", () => {
  it("not offline", () => {
    const online = vi.spyOn(navigator, "onLine", "get").mockReturnValue(false);
    expect(mayPrefetch()).toBe(false);
    online.mockRestore();
    expect(mayPrefetch()).toBe(true);
  });
  it("not with Save-Data or on 2G", () => {
    for (const connection of [{ saveData: true }, { effectiveType: "2g" }, { effectiveType: "slow-2g" }]) {
      Object.defineProperty(navigator, "connection", { value: connection, configurable: true });
      expect(mayPrefetch()).toBe(false);
    }
    Object.defineProperty(navigator, "connection", { value: { effectiveType: "4g" }, configurable: true });
    expect(mayPrefetch()).toBe(true);
    Reflect.deleteProperty(navigator, "connection");
  });
});

describe("installIntentPrefetch", () => {
  let root: HTMLElement;
  let stop: () => void;
  let lists: unknown[];
  let entries: unknown[];
  let settle: (() => void)[];
  /** The query on screen (observed). */
  let onScreen: unknown = keys.entry(99);

  const fire = (
    type: string,
    el: Element,
    init: { pointerType?: string; relatedTarget?: Element | null } = {},
  ) => {
    const event = new MouseEvent(type, {
      bubbles: true,
      button: 0,
      relatedTarget: init.relatedTarget ?? null,
    });
    Object.defineProperty(event, "pointerType", { value: init.pointerType ?? "mouse" });
    el.dispatchEvent(event);
  };

  beforeEach(() => {
    vi.useFakeTimers();
    lists = [];
    entries = [];
    settle = [];
    root = document.createElement("div");
    root.innerHTML = `
      <nav><a id="feed" href="/feed/10">F</a><a id="hidden" href="/hidden/feed/10">H</a><a id="settings" href="/settings">S</a></nav>
      <div class="timeline"><div data-entry-id="7"><div class="entry-row" id="row">Row</div></div>
        <div data-entry-id="8"><div class="tile" id="tile">Tile</div></div></div>`;
    document.body.append(root);
    const pending = () => new Promise<void>((resolve) => settle.push(resolve));
    const qc = {
      getQueryCache: () => ({
        find: ({ queryKey }: { queryKey: unknown }) =>
          JSON.stringify(queryKey) === JSON.stringify(onScreen) ? { getObserversCount: () => 1 } : undefined,
      }),
      prefetchInfiniteQuery: (opts: { queryKey: unknown }) => {
        lists.push(opts.queryKey);
        return pending();
      },
      prefetchQuery: (opts: { queryKey: unknown }) => {
        entries.push(opts.queryKey);
        return pending();
      },
    } as unknown as QueryClient;
    stop = installIntentPrefetch(root, { qc, library: () => library });
  });
  afterEach(() => {
    stop();
    root.remove();
    vi.useRealTimers();
  });
  const el = (id: string) => root.querySelector(`#${id}`) as Element;
  const feedKey = keys.entries(listFilter({ kind: "feed", feedId: 10 }, library, "", false));

  it("fetches a link's list once the pointer rests on it", () => {
    fire("pointerover", el("feed"));
    vi.advanceTimersByTime(LINK_DWELL_MS - 1);
    expect(lists).toEqual([]);
    vi.advanceTimersByTime(1);
    expect(lists).toEqual([feedKey]);
  });
  it("not when the pointer only passes over it", () => {
    fire("pointerover", el("feed"));
    fire("pointerout", el("feed"), { relatedTarget: root });
    vi.advanceTimersByTime(LINK_DWELL_MS * 2);
    expect(lists).toEqual([]);
  });
  it("at once on a press, touch included, and once only while under way", () => {
    fire("pointerover", el("feed"), { pointerType: "touch" });
    vi.advanceTimersByTime(LINK_DWELL_MS * 2);
    expect(lists).toEqual([]);
    fire("pointerdown", el("feed"), { pointerType: "touch" });
    fire("pointerdown", el("feed"), { pointerType: "touch" });
    expect(lists).toEqual([feedKey]);
  });
  it("on keyboard focus", () => {
    (el("feed") as HTMLElement).focus();
    root.querySelector("#feed")?.dispatchEvent(new FocusEvent("focusin", { bubbles: true }));
    vi.advanceTimersByTime(LINK_DWELL_MS);
    expect(lists).toEqual([feedKey]);
  });
  it("never hidden feeds or other pages", () => {
    for (const id of ["hidden", "settings"]) {
      fire("pointerover", el(id));
      vi.advanceTimersByTime(LINK_DWELL_MS);
      fire("pointerdown", el(id));
    }
    expect(lists).toEqual([]);
  });
  it("fetches a list row's entry after a longer rest, not a tile's, not while scrolling", () => {
    fire("pointerover", el("row"));
    vi.advanceTimersByTime(LINK_DWELL_MS);
    expect(entries).toEqual([]);
    vi.advanceTimersByTime(ROW_DWELL_MS - LINK_DWELL_MS);
    expect(entries).toEqual([keys.entry(7)]);
    fire("pointerover", el("tile"));
    vi.advanceTimersByTime(ROW_DWELL_MS);
    expect(entries).toEqual([keys.entry(7)]);
    // Rows passing under a resting pointer while the list scrolls.
    entries.length = 0;
    settle.splice(0).forEach((done) => {
      done();
    });
    root.dispatchEvent(new Event("scroll"));
    fire("pointerover", el("row"));
    root.querySelector(".timeline")?.dispatchEvent(new Event("scroll"));
    vi.advanceTimersByTime(ROW_DWELL_MS);
    expect(entries).toEqual([]);
  });
  it("at most two at once", async () => {
    fire("pointerdown", el("feed"));
    fire("pointerdown", el("row"));
    expect(lists.length + entries.length).toBe(2);
    root.insertAdjacentHTML("beforeend", `<a id="other" href="/view/0">V</a>`);
    fire("pointerdown", el("other"));
    expect(lists.length + entries.length).toBe(2);
    for (const done of settle.splice(0)) done();
    await vi.runAllTimersAsync();
    fire("pointerdown", el("other"));
    expect(lists.length + entries.length).toBe(3);
  });
  it("never what is on screen already", () => {
    onScreen = feedKey;
    fire("pointerdown", el("feed"));
    expect(lists).toEqual([]);
    onScreen = keys.entry(99);
  });
});
