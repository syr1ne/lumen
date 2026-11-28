import { createRoot } from "solid-js";
import { describe, expect, it } from "vitest";
import { useFormStatus } from "./FormStatus";

describe("useFormStatus", () => {
  it("keeps the message the work reported when run has none of its own", async () => {
    await createRoot(async (dispose) => {
      const status = useFormStatus();
      await status.run(async () => status.succeed("Imported 3 rules"), "");
      expect(status.ok()).toBe("Imported 3 rules");
      await status.run(async () => {}, "Saved");
      expect(status.ok()).toBe("Saved");
      dispose();
    });
  });
});
