import { QueryClient, QueryClientProvider } from "@tanstack/solid-query";
import { render } from "solid-js/web";
import { afterEach, describe, expect, it, vi } from "vitest";

const me = { id: 1, username: "admin", name: null, is_admin: true };
let people = [
  { id: 1, username: "admin" },
  { id: 2, username: "bea" },
  { id: 3, username: "cai" },
].map((u) => ({
  ...u,
  name: null,
  is_admin: u.id === 1,
  disabled: false,
  subscriptions: 0,
  last_active_at: null,
  created_at: "2026-11-01T00:00:00Z",
}));
const ok = (data: unknown) => Promise.resolve({ data, error: undefined, response: new Response(null) });

vi.mock("../auth/AuthGate", () => ({ useUser: () => () => me }));
vi.mock("../../components/Confirm", () => ({ confirmAction: vi.fn(() => Promise.resolve(true)) }));
vi.mock("../../api/client", async (original) => ({
  ...(await original<typeof import("../../api/client")>()),
  api: {
    GET: vi.fn(() => ok({ counts: { total: people.length, admins: 1, disabled: 0 }, users: people })),
    DELETE: vi.fn((_path: string, opts: { params: { path: { id: number } } }) => {
      people = people.filter((u) => u.id !== opts.params.path.id);
      return ok(null);
    }),
  },
}));
vi.mock("../../lib/boxyWave", async (original) => ({
  ...(await original<typeof import("../../lib/boxyWave")>()),
  waveTrigger: () => ({ animate: false, signal: new AbortController().signal, end: () => {} }),
}));

const { default: Users } = await import("./Users");
const { MenuHost } = await import("../../components/Menu");

describe("Settings › Users", () => {
  let dispose = () => {};
  afterEach(() => {
    dispose();
    document.body.innerHTML = "";
  });

  it("moves the focus to the next account's actions after one is deleted from its menu", async () => {
    dispose = render(
      () => (
        <QueryClientProvider client={new QueryClient()}>
          <Users />
          <MenuHost />
        </QueryClientProvider>
      ),
      document.body,
    );
    const actions = (name: string) =>
      document.querySelector<HTMLButtonElement>(`[data-username="${name}"] button`) as HTMLButtonElement;
    await vi.waitFor(() => expect(actions("bea")).not.toBeNull());
    actions("bea").focus();
    actions("bea").click();
    const del = [...document.querySelectorAll<HTMLButtonElement>(".menu [role=menuitem]")].find(
      (b) => b.textContent === "Delete account and library",
    );
    del?.click();
    await vi.waitFor(() => expect(document.querySelector('[data-username="bea"]')).toBeNull());
    await vi.waitFor(() => expect(document.activeElement).toBe(actions("cai")));
  });
});
