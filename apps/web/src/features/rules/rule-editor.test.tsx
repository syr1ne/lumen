import { MemoryRouter, Route } from "@solidjs/router";
import { QueryClient, QueryClientProvider } from "@tanstack/solid-query";
import { render } from "solid-js/web";
import { describe, expect, it } from "vitest";
import { type Rule, setTransport } from "../../api/client";
import { RuleEditor } from "./RuleEditor";

const json = (body: unknown) =>
  new Response(JSON.stringify(body), { status: 200, headers: { "content-type": "application/json" } });

describe("the rule editor", () => {
  it("saves rewrites of spaces as they are (two spaces to one, a no-break space)", async () => {
    const rule: Rule = {
      id: 7,
      name: "Tidy",
      enabled: true,
      sort_order: 1,
      trigger: "new_entry",
      scope: { kind: "all" },
      conditions: { any: [] },
      actions: [
        { type: "rewrite", from: "  ", to: " ", regex: false, target: "all" },
        { type: "rewrite", from: " ", to: " ", regex: false, target: "title" },
      ],
      created_at: "2026-12-01T00:00:00Z",
      updated_at: "2026-12-01T00:00:00Z",
    };
    const saved: { actions: unknown[] }[] = [];
    setTransport(async (req) => {
      const path = new URL(req.url).pathname;
      if (req.method === "PUT" && path === "/api/v1/rules/7") {
        const body = (await req.json()) as Rule;
        saved.push(body);
        return json({ ...rule, ...body });
      }
      if (path === "/api/v1/rules/preview") return json({ checked: 0, matched: 0, samples: [] });
      if (path === "/api/v1/library") return json({ folders: [], subscriptions: [] });
      return json({});
    });
    const host = document.createElement("div");
    document.body.append(host);
    const dispose = render(
      () => (
        <QueryClientProvider client={new QueryClient()}>
          <MemoryRouter>
            <Route path="*" component={() => <RuleEditor rule={rule} onDone={() => {}} />} />
          </MemoryRouter>
        </QueryClientProvider>
      ),
      host,
    );
    // Rename it, then save.
    const name = host.querySelector<HTMLInputElement>("input[required]");
    if (!name) throw new Error("no name field");
    name.value = "Tidy spaces";
    name.dispatchEvent(new InputEvent("input", { bubbles: true }));
    host.querySelector<HTMLButtonElement>('button[type="submit"]')?.click();
    for (let i = 0; i < 50 && saved.length === 0; i++) await new Promise((r) => setTimeout(r, 10));
    expect(saved).toHaveLength(1);
    expect(saved[0]?.actions).toEqual(rule.actions);
    dispose();
    host.remove();
  });
});
