import { render } from "solid-js/web";
import { afterEach, describe, expect, it } from "vitest";
import { bind, resetAll } from "../commands/bindings";
import Shortcuts from "./Shortcuts";

describe("Settings › Shortcuts", () => {
  let dispose = () => {};
  afterEach(() => {
    dispose();
    resetAll();
    document.body.innerHTML = "";
  });

  it("moves the focus to the command's Add key once its Reset (pressed) has gone", () => {
    // A key of its own, unused anywhere: the command is custom and offers Reset.
    expect(bind("entry.first", undefined, "ctrl+alt+shift+f9").ok).toBe(true);
    dispose = render(() => <Shortcuts />, document.body);
    const reset = [...document.querySelectorAll<HTMLButtonElement>(".shortcut-row button")].find(
      (b) => b.textContent === "Reset",
    ) as HTMLButtonElement;
    const row = reset.closest("li") as HTMLElement;
    reset.focus();
    reset.click();
    expect(reset.isConnected).toBe(false);
    expect(document.activeElement).toBe(row.querySelector(".key-button.add"));
  });
});
