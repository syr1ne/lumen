import { createSignal, For } from "solid-js";
import { render } from "solid-js/web";
import { afterEach, describe, expect, it } from "vitest";
import { tabKeys } from "./tabs";

describe("tabKeys", () => {
  let dispose = () => {};
  afterEach(() => {
    dispose();
    document.body.innerHTML = "";
  });

  const tabs = () => {
    const [chosen, setChosen] = createSignal("a");
    dispose = render(
      () => (
        <div role="tablist" onKeyDown={tabKeys}>
          <For each={["a", "b", "c"]}>
            {(id) => (
              <button
                type="button"
                role="tab"
                id={id}
                aria-selected={chosen() === id}
                tabIndex={chosen() === id ? 0 : -1}
                onClick={() => setChosen(id)}
              >
                {id}
              </button>
            )}
          </For>
        </div>
      ),
      document.body,
    );
    return chosen;
  };
  const press = (key: string) => {
    const e = new KeyboardEvent("keydown", { key, bubbles: true, cancelable: true });
    document.activeElement?.dispatchEvent(e);
    return e.defaultPrevented;
  };
  const $ = (id: string) => document.getElementById(id) as HTMLElement;

  it("moves to the next or previous tab with the arrows and chooses it, round the ends", () => {
    const chosen = tabs();
    $("a").focus();
    expect(press("ArrowRight")).toBe(true);
    expect(document.activeElement).toBe($("b"));
    expect(chosen()).toBe("b");
    press("ArrowLeft");
    press("ArrowLeft");
    expect(chosen()).toBe("c");
    press("Home");
    expect(chosen()).toBe("a");
    press("End");
    expect(document.activeElement).toBe($("c"));
  });

  it("leaves only the chosen tab in the Tab order, and other keys alone", () => {
    const chosen = tabs();
    $("a").focus();
    press("ArrowRight");
    expect([...document.querySelectorAll('[role="tab"]')].map((t) => (t as HTMLElement).tabIndex)).toEqual([
      -1, 0, -1,
    ]);
    expect(press("ArrowDown")).toBe(false);
    expect(chosen()).toBe("b");
  });
});
