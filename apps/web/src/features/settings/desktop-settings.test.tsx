import { MemoryRouter, Route } from "@solidjs/router";
import { QueryClient, QueryClientProvider } from "@tanstack/solid-query";
import { render } from "solid-js/web";
import { describe, expect, it } from "vitest";
import { keys } from "../../api/queries";
import { DesktopSettings } from "./DesktopSettings";

describe("desktop switches", () => {
  it("go back when the app refuses the change", async () => {
    const qc = new QueryClient();
    qc.setQueryData(keys.desktop, {
      version: "1",
      os: "macos",
      server_url: null,
      signed_in: true,
      close_to_tray: false,
      start_at_login: false,
      dock_badge: false,
      notifications: false,
      can_update: false,
    });
    const host = document.createElement("div");
    document.body.append(host);
    const dispose = render(
      () => (
        <QueryClientProvider client={qc}>
          <MemoryRouter>
            <Route path="*" component={DesktopSettings} />
          </MemoryRouter>
        </QueryClientProvider>
      ),
      host,
    );
    const boxes = host.querySelectorAll<HTMLInputElement>('input[type="checkbox"]');
    expect(boxes.length).toBe(4);
    // Outside the desktop app every shell command rejects.
    for (const box of boxes) box.click();
    await new Promise((r) => setTimeout(r, 0));
    expect([...boxes].map((b) => b.checked)).toEqual([false, false, false, false]);
    dispose();
    host.remove();
  });
});
