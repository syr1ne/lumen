import { QueryClient, QueryClientProvider } from "@tanstack/solid-query";
import { render } from "solid-js/web";
import { describe, expect, it } from "vitest";
import type { Library } from "../../api/client";
import { keys } from "../../api/queries";
import { noteHiddenLocked, noteHiddenUnlocked } from "../hidden/lock";
import { createFollowState } from "./FollowFields";

const folder = (id: number, hidden: boolean) => ({
  id,
  name: `F${id}`,
  parent_id: null,
  category: 0,
  hidden,
  sort_order: id,
  created_at: "2026-11-27T00:00:00Z",
});

describe("following a feed into a folder", () => {
  it("doesn't keep a hidden folder once Hide is unchecked", () => {
    noteHiddenUnlocked();
    const qc = new QueryClient({ defaultOptions: { queries: { staleTime: Number.POSITIVE_INFINITY } } });
    qc.setQueryData<Library>(keys.library, {
      folders: [folder(1, false), folder(2, true)],
      subscriptions: [],
    } as unknown as Library);
    let state: ReturnType<typeof createFollowState> | undefined;
    const dispose = render(
      () => (
        <QueryClientProvider client={qc}>
          {(() => {
            state = createFollowState(null, () => undefined);
            return null;
          })()}
        </QueryClientProvider>
      ),
      document.createElement("div"),
    );
    if (!state) throw new Error("no state");
    state.setHide(true);
    state.setFolder(2);
    state.setHide(false);
    expect(state.body()).toMatchObject({ folder_id: null, hidden: false });
    // A visible folder stays chosen.
    state.setFolder(1);
    state.setHide(true);
    state.setHide(false);
    expect(state.body().folder_id).toBe(1);
    dispose();
    noteHiddenLocked();
  });
});
