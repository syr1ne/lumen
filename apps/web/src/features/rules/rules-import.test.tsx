import { QueryClient, QueryClientProvider } from "@tanstack/solid-query";
import { render } from "solid-js/web";
import { afterEach, describe, expect, it, vi } from "vitest";
import { setTransport } from "../../api/client";
import RulesSettings from "./RulesSettings";

const rule = (id: number, name: string) => ({
  id,
  name,
  enabled: true,
  sort_order: id,
  trigger: "new_entry",
  scope: { kind: "all" },
  conditions: { any: [] },
  actions: [{ type: "mark_read" }],
  created_at: "2026-12-01T00:00:00Z",
  updated_at: "2026-12-01T00:00:00Z",
});

const json = (body: unknown) =>
  new Response(JSON.stringify(body), { status: 200, headers: { "content-type": "application/json" } });

async function settle(check: () => boolean) {
  for (let i = 0; i < 50 && !check(); i++) await new Promise((r) => setTimeout(r, 10));
}

afterEach(() => {
  vi.unstubAllGlobals();
});

describe("importing a file with an invalid rule", () => {
  it("imports the valid rules once, then stops offering them", async () => {
    const file = [
      { name: "Good", actions: [{ type: "star" }] },
      { name: "Bad", actions: [] },
    ];
    vi.stubGlobal("navigator", { ...navigator, clipboard: { readText: async () => JSON.stringify(file) } });
    const imports: boolean[] = [];
    setTransport(async (req) => {
      const path = new URL(req.url).pathname;
      if (path === "/api/v1/rules/import") {
        const body = (await req.json()) as { skip_invalid: boolean };
        imports.push(body.skip_invalid);
        // The server reports the invalid rule either way.
        const errors = [{ index: 1, name: "Bad", message: "choose at least one thing for the rule to do" }];
        return json({ created: body.skip_invalid ? [rule(1, "Good")] : [], errors });
      }
      if (path === "/api/v1/rules") return json([]);
      return json({});
    });
    const host = document.createElement("div");
    document.body.append(host);
    const dispose = render(
      () => (
        <QueryClientProvider client={new QueryClient()}>
          <RulesSettings />
        </QueryClientProvider>
      ),
      host,
    );
    // The files section's buttons: Paste, then Export (off with no rules).
    const paste = host.querySelector<HTMLButtonElement>(
      '[aria-labelledby="rules-files-h"] button:not(:disabled)',
    );
    if (!paste) throw new Error("no paste button");
    paste.click();
    const importValid = () => host.querySelector<HTMLButtonElement>(".import-report button.primary");
    await settle(() => importValid() !== null);
    expect(imports).toEqual([false]);
    importValid()?.click();
    await settle(() => imports.length === 2 && importValid() === null);
    expect(imports).toEqual([false, true]);
    // Nothing left to click that would import "Good" a second time.
    expect(importValid()).toBeNull();
    dispose();
    host.remove();
  });
});
