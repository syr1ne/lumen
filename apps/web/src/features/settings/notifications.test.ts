import { describe, expect, it } from "vitest";
import { setLocale, tIn } from "../../i18n";
import { browserName, keyBytes } from "./Notifications";

describe("push helpers", () => {
  it("decodes the server key (base64url)", () => {
    expect([...keyBytes("AQID_-8")]).toEqual([1, 2, 3, 255, 239]);
    expect(
      keyBytes("BCVxsr7N_eNgVRqvHtD0zTZsEc6-VV-JvLexhqUzORcxaOzi6-AYWXvTBHm4bjyPjs7Vd8pZGH6SRpkNtoIAiw4"),
    ).toHaveLength(65);
  });

  it("names the browser", () => {
    expect(
      browserName(
        "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36",
      ),
    ).toBe("Chrome on macOS");
    expect(browserName("curl/8")).toBe("Web browser on this device");
  });

  it("names it in the language in use", async () => {
    await setLocale("ja");
    try {
      expect(browserName("curl/8")).toBe(
        tIn("ja", "devices.browser_on", {
          browser: tIn("ja", "settings.browser"),
          os: tIn("ja", "settings.this_device"),
        }),
      );
      expect(browserName("curl/8")).not.toMatch(/Browser|this device/);
    } finally {
      await setLocale("en");
    }
  });
});
