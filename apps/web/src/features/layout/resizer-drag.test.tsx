import { render } from "solid-js/web";
import { describe, expect, it, vi } from "vitest";
import { Resizer } from "./Resizer";

describe("dragging a pane's edge", () => {
  it("shows each step but saves the width once, when the drag ends", () => {
    const host = document.createElement("div");
    document.body.append(host);
    const onWidth = vi.fn();
    const dispose = render(() => <Resizer pane="sidebar" side="left" width={300} onWidth={onWidth} />, host);
    const rule = host.querySelector<HTMLElement>(".pane-resizer");
    if (!rule) throw new Error("no resizer");
    rule.setPointerCapture = () => {};
    const at = (type: string, x: number) =>
      rule.dispatchEvent(new MouseEvent(type, { clientX: x, button: 0, bubbles: true }));
    at("pointerdown", 100);
    at("pointermove", 110);
    at("pointermove", 130);
    at("pointerup", 130);
    expect(onWidth.mock.calls).toEqual([
      [310, true],
      [330, true],
      [330],
    ]);
    dispose();
    host.remove();
  });
});
