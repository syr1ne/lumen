import { QueryClient, QueryClientProvider } from "@tanstack/solid-query";
import { createSignal } from "solid-js";
import { render } from "solid-js/web";
import { afterEach, describe, expect, it } from "vitest";
import type { EntrySummary } from "../../api/client";
import { setLinkWarning } from "../../lib/prefs";
import { clearPendingLink, pendingLink } from "../reader/links";
import { EntryCard } from "./Cards";
import { EntryActions } from "./EntryActions";

const entry = (id: number, picture: string): EntrySummary =>
  ({
    id,
    feed_id: 1,
    feed_title: "Feed",
    title: `Entry ${id}`,
    url: `https://example.com/${id}`,
    summary: null,
    author: null,
    author_avatar: null,
    sort_at: "2026-11-01T10:00:00Z",
    published_at: null,
    read_at: null,
    starred_at: null,
    read_later_at: null,
    hidden_at: null,
    media: [{ kind: "image", url: picture }],
    attachments: [],
    inline_html: null,
  }) as unknown as EntrySummary;

describe("EntryCard", () => {
  let dispose = () => {};
  afterEach(() => {
    dispose();
    document.body.innerHTML = "";
  });

  it("starts over for another entry: a picture that failed doesn't hide the next one's", () => {
    const [current, setCurrent] = createSignal(entry(1, "https://a.example/broken.jpg"));
    const qc = new QueryClient();
    dispose = render(
      () => (
        <QueryClientProvider client={qc}>
          <EntryCard layout="list" entry={current()} selected={false} onOpen={() => {}} />
        </QueryClientProvider>
      ),
      document.body,
    );
    const thumb = () => document.querySelector<HTMLImageElement>("img.entry-thumb");
    // The thumbnail fails, then the original: the picture is left out.
    thumb()?.dispatchEvent(new Event("error"));
    thumb()?.dispatchEvent(new Event("error"));
    expect(thumb()).toBeNull();
    // The virtual list puts another entry in the same row.
    setCurrent(entry(2, "https://b.example/fine.jpg"));
    expect(thumb()?.getAttribute("src")).toContain("fine.jpg");
    expect(document.querySelector(".entry-title")?.textContent).toBe("Entry 2");
  });

  it("keeps the card while the same entry changes (marked read)", () => {
    const [current, setCurrent] = createSignal(entry(1, "https://a.example/p.jpg"));
    const qc = new QueryClient();
    dispose = render(
      () => (
        <QueryClientProvider client={qc}>
          <EntryCard layout="list" entry={current()} selected={false} onOpen={() => {}} />
        </QueryClientProvider>
      ),
      document.body,
    );
    const row = document.querySelector(".entry-row");
    expect(row?.classList.contains("unread")).toBe(true);
    setCurrent({ ...current(), read_at: "2026-11-02T00:00:00Z" });
    expect(document.querySelector(".entry-row")).toBe(row);
    expect(row?.classList.contains("unread")).toBe(false);
  });
  it("names each of a Social post's picture buttons, which show only the picture", () => {
    const post = {
      ...entry(4, "https://a.example/1.jpg"),
      title: null,
      media: [
        { kind: "image", url: "https://a.example/1.jpg" },
        { kind: "image", url: "https://a.example/2.jpg" },
      ],
    } as unknown as EntrySummary;
    const qc = new QueryClient();
    dispose = render(
      () => (
        <QueryClientProvider client={qc}>
          <EntryCard layout="social" entry={post} selected={false} onOpen={() => {}} />
        </QueryClientProvider>
      ),
      document.body,
    );
    const names = [...document.querySelectorAll<HTMLButtonElement>("button.social-image")].map((b) =>
      b.textContent?.trim(),
    );
    expect(names).toEqual(["Picture 1 of 2", "Picture 2 of 2"]);
  });
});

describe("EntryActions", () => {
  afterEach(() => {
    setLinkWarning(false);
    clearPendingLink();
    document.body.innerHTML = "";
  });

  it("asks before a Social post's original opens, as the post's own links do", () => {
    setLinkWarning(true);
    const e = entry(3, "https://a.example/p.jpg");
    const dispose = render(
      () => (
        <QueryClientProvider client={new QueryClient()}>
          <EntryActions entry={e} variant="hover" original />
        </QueryClientProvider>
      ),
      document.body,
    );
    const link = document.querySelector<HTMLAnchorElement>("a.entry-action");
    const click = new MouseEvent("click", { bubbles: true, cancelable: true });
    link?.dispatchEvent(click);
    expect(click.defaultPrevented).toBe(true);
    expect(pendingLink()).toBe("https://example.com/3");
    dispose();
  });
});
