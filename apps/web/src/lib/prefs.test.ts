import { afterEach, describe, expect, it, vi } from "vitest";
import { readerSize, setReaderSize } from "./prefs";

describe("preferences without storage", () => {
  afterEach(() => vi.unstubAllGlobals());

  it("keep a change for the session when the device can't save it", () => {
    // Blocked site data: every write fails, every read finds nothing.
    vi.stubGlobal("localStorage", {
      getItem: () => null,
      setItem: () => {
        throw new DOMException("blocked", "SecurityError");
      },
      removeItem: () => {},
      key: () => null,
      length: 0,
    });
    setReaderSize(24);
    expect(readerSize()).toBe(24);
  });
});
