// The desktop app's server-address screen (lu-2ly): plain http:// only for
// a server on this computer.

import { MemoryRouter, Route } from "@solidjs/router";
import { QueryClient, QueryClientProvider } from "@tanstack/solid-query";
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { render } from "solid-js/web";
import { afterEach, describe, expect, it } from "vitest";
import { connectError } from "../../api/desktop";
import { keys } from "../../api/queries";
import { t } from "../../i18n";
import { ConnectPage } from "./ConnectPage";

afterEach(() => clearMocks());

function show(state: Record<string, unknown>) {
  const qc = new QueryClient();
  qc.setQueryData(keys.desktop, { server_url: null, signed_in: false, ...state });
  const host = document.createElement("div");
  document.body.append(host);
  const dispose = render(
    () => (
      <QueryClientProvider client={qc}>
        <MemoryRouter>
          <Route path="*" component={ConnectPage} />
        </MemoryRouter>
      </QueryClientProvider>
    ),
    host,
  );
  return {
    host,
    done: () => {
      dispose();
      host.remove();
    },
  };
}

describe("the server-address screen", () => {
  it("says why a saved plain-http LAN address is no longer used", () => {
    mockIPC(() => null);
    const { host, done } = show({
      refused_server: { url: "http://192.168.1.20:8080/", reason: "needs_https" },
    });
    const alert = host.querySelector('[role="alert"]')?.textContent ?? "";
    expect(alert).toBe(t("connect.saved_needs_https", { server: "192.168.1.20:8080" }));
    expect(alert).toContain("https://");
    expect(host.querySelector<HTMLInputElement>('input[name="url"]')?.value).toBe(
      "http://192.168.1.20:8080/",
    );
    done();
  });

  it("explains in the app's language that a network server needs https", async () => {
    mockIPC((cmd) => {
      if (cmd === "connect_server") throw "needs_https";
      return null;
    });
    const { host, done } = show({});
    const input = host.querySelector<HTMLInputElement>('input[name="url"]');
    if (!input) throw new Error("no address field");
    input.value = "http://nas.local:8080";
    host.querySelector("form")?.dispatchEvent(new Event("submit", { cancelable: true, bubbles: true }));
    await new Promise((r) => setTimeout(r, 0));
    expect(host.querySelector('[role="alert"]')?.textContent).toBe(t("connect.needs_https"));
    done();
  });

  it("puts other refusals inside a sentence", () => {
    expect(connectError("needs_https")).toBe(t("connect.needs_https"));
    expect(connectError("that isn't a web address")).toBe(
      t("connect.failed", { detail: "that isn't a web address" }),
    );
  });
});
