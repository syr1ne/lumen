import { MemoryRouter, Route } from "@solidjs/router";
import { QueryClient, QueryClientProvider } from "@tanstack/solid-query";
import { render } from "solid-js/web";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { Library } from "../../api/client";
import { keys } from "../../api/queries";
import { statsKey } from "./actions";

vi.mock("../../lib/boxyWave", async (original) => ({
  ...(await original<typeof import("../../lib/boxyWave")>()),
  waveTrigger: () => ({ animate: false, signal: new AbortController().signal, end: () => {} }),
}));

vi.mock("../../components/Confirm", () => ({ confirmAction: vi.fn(() => Promise.resolve(true)) }));
vi.mock("./actions", async (original) => ({
  ...(await original<typeof import("./actions")>()),
  unsubscribeWithUndo: vi.fn(() => Promise.resolve(true)),
}));

// jsdom has <dialog> without showModal() and close().
HTMLDialogElement.prototype.showModal ??= function (this: HTMLDialogElement) {
  this.open = true;
};
HTMLDialogElement.prototype.close ??= function (this: HTMLDialogElement) {
  this.open = false;
};

const { default: FeedManager } = await import("./FeedManager");
const { setFeedManagerOpen } = await import("../layout/ui");

const sub = (id: number, title: string) => ({
  id,
  feed_id: id,
  title,
  url: `https://example.com/${id}.xml`,
  folder_id: null,
  view_type: 0,
  created_at: "2026-11-01T00:00:00Z",
  paused: false,
  hidden: false,
  error_count: 0,
  last_error: null,
  last_success_at: null,
  image: null,
});

describe("the feed manager", () => {
  let dispose = () => {};
  afterEach(() => {
    dispose();
    setFeedManagerOpen(false);
    document.body.innerHTML = "";
  });

  const open = () => {
    const qc = new QueryClient();
    qc.setQueryData(keys.library, {
      folders: [],
      subscriptions: [sub(1, "Alpha"), sub(2, "Beta")],
    } as unknown as Library);
    qc.setQueryData(statsKey, []);
    setFeedManagerOpen(true);
    dispose = render(
      () => (
        <QueryClientProvider client={qc}>
          <MemoryRouter>
            <Route path="*" component={FeedManager} />
          </MemoryRouter>
        </QueryClientProvider>
      ),
      document.body,
    );
    return [...document.querySelectorAll<HTMLInputElement>(".manager-table input[type=checkbox]")];
  };

  it("shows Select all as mixed while only some of the feeds are chosen", () => {
    const boxes = open();
    const [all, first, second] = boxes;
    expect(boxes).toHaveLength(3);
    expect(all?.indeterminate).toBe(false);
    first?.click();
    expect(all?.checked).toBe(false);
    expect(all?.indeterminate).toBe(true);
    second?.click();
    expect(all?.checked).toBe(true);
    expect(all?.indeterminate).toBe(false);
  });

  it("moves the focus to Select all once Unsubscribe is disabled (nothing chosen any more)", async () => {
    const [all, first] = open();
    first?.click();
    const unsubscribe = [...document.querySelectorAll<HTMLButtonElement>(".manager-buttons button")].find(
      (b) => b.textContent === "Unsubscribe",
    ) as HTMLButtonElement;
    unsubscribe.focus();
    unsubscribe.click();
    await vi.waitFor(() => expect(unsubscribe.disabled).toBe(true));
    await vi.waitFor(() => expect(document.activeElement).toBe(all));
  });
});
