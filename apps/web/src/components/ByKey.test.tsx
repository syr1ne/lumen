import { createSignal } from "solid-js";
import { render } from "solid-js/web";
import { describe, expect, it } from "vitest";
import { ByKey } from "./ByKey";

describe("ByKey", () => {
  it("keeps a row mounted when its object is replaced by one with the same key", () => {
    // A recomputed sidebar tree: fresh objects, same ids, new counts.
    const [rows, setRows] = createSignal([
      { id: 1, n: 3 },
      { id: 2, n: 5 },
    ]);
    let made = 0;
    const host = document.createElement("ul");
    const dispose = render(
      () => (
        <ByKey each={rows()} by={(r) => r.id}>
          {(row) => {
            made++;
            return <li data-id={row().id}>{row().n}</li>;
          }}
        </ByKey>
      ),
      host,
    );
    const first = host.querySelector('[data-id="1"]');
    setRows([
      { id: 2, n: 4 },
      { id: 1, n: 2 },
    ]);
    expect(made).toBe(2);
    expect(host.querySelector('[data-id="1"]')).toBe(first);
    expect(host.textContent).toBe("42");
    setRows([{ id: 1, n: 0 }]);
    expect(host.querySelectorAll("li")).toHaveLength(1);
    expect(host.querySelector('[data-id="1"]')).toBe(first);
    dispose();
  });
});
