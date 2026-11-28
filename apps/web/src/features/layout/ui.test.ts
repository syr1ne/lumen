import { createRoot, createSignal } from "solid-js";
import { describe, expect, it } from "vitest";
import { latch } from "./ui";

describe("latch", () => {
  it("stays true once wanted, so a lazy dialog stays mounted to close", () => {
    createRoot((dispose) => {
      const [open, setOpen] = createSignal(false);
      const wanted = latch(open);
      expect(wanted()).toBe(false);
      setOpen(true);
      expect(wanted()).toBe(true);
      setOpen(false);
      expect(wanted()).toBe(true);
      dispose();
    });
  });
});
