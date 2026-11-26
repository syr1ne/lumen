import { describe, expect, it } from "vitest";
import { pickLocale, t } from "./index";

describe("pickLocale", () => {
  it("maps browser languages to supported locales", () => {
    expect(pickLocale(["zh-TW", "en"])).toBe("zh-CN");
    expect(pickLocale(["ja-JP"])).toBe("ja");
    expect(pickLocale(["fr-FR", "en-GB"])).toBe("en");
    expect(pickLocale(["de"])).toBe("en");
    expect(pickLocale([])).toBe("en");
  });
});

describe("t", () => {
  it("translates and names the app in every locale", () => {
    expect(t("app.title", "ja")).toBe("Lumen");
    expect(t("app.rebuilding", "zh-CN")).not.toBe(t("app.rebuilding", "en"));
  });
});
