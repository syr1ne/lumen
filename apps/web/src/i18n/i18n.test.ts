import { describe, expect, it } from "vitest";
import { format, pickLocale, tIn } from "./index";

describe("pickLocale", () => {
  it("maps browser languages to supported locales", () => {
    expect(pickLocale(["zh-TW", "en"])).toBe("zh-CN");
    expect(pickLocale(["ja-JP"])).toBe("ja");
    expect(pickLocale(["fr-FR", "en-GB"])).toBe("en");
    expect(pickLocale(["de"])).toBe("en");
    expect(pickLocale([])).toBe("en");
  });
});

describe("tIn", () => {
  it("translates and fills placeholders in every locale", () => {
    expect(tIn("ja", "app.title")).toBe("Lumen");
    expect(tIn("zh-CN", "nav.all")).not.toBe(tIn("en", "nav.all"));
    expect(tIn("en", "feed.edit", { name: "Blog" })).toBe("Edit Blog");
    expect(tIn("ja", "feed.edit", { name: "Blog" })).toContain("Blog");
  });

  it("leaves unknown placeholders alone", () => {
    expect(format("{a} and {b}", { a: 1 })).toBe("1 and {b}");
  });
});
