import { describe, expect, it, vi } from "vitest";
import { format, loadLocale, pickLocale, tIn } from "./index";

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
  it("falls back to English until a language is loaded", () => {
    expect(tIn("zh-CN", "nav.all")).toBe(tIn("en", "nav.all"));
  });

  it("translates and fills placeholders in every locale", async () => {
    await loadLocale("zh-CN");
    await loadLocale("ja");
    expect(tIn("ja", "nav.all")).not.toBe(tIn("en", "nav.all"));
    expect(tIn("zh-CN", "nav.all")).not.toBe(tIn("en", "nav.all"));
    expect(tIn("en", "feed.edit", { name: "Blog" })).toBe("Edit Blog");
    expect(tIn("ja", "feed.edit", { name: "Blog" })).toContain("Blog");
  });

  it("names the phone's Back cells with the word they show, for voice control", async () => {
    await loadLocale("zh-CN");
    await loadLocale("ja");
    for (const lang of ["en", "zh-CN", "ja"] as const) {
      const shown = tIn(lang, "action.back").toLocaleLowerCase();
      expect(tIn(lang, "settings.back_to_all").toLocaleLowerCase()).toContain(shown);
      expect(tIn(lang, "settings.back").toLocaleLowerCase()).toContain(shown);
    }
  });

  it("leaves unknown placeholders alone", () => {
    expect(format("{a} and {b}", { a: 1 })).toBe("1 and {b}");
  });
});

describe("setLocale", () => {
  it("keeps the last choice when an earlier language loads later", async () => {
    vi.resetModules(); // a fresh module: Japanese not loaded yet
    const { locale, setLocale } = await import("./index");
    // Japanese still loading (a chunk) while English is chosen.
    const slow = setLocale("ja");
    await setLocale("en");
    await slow;
    expect(locale()).toBe("en");
  });
});

describe("dates", () => {
  it("show nothing for a date that isn't one, instead of throwing", async () => {
    const { dateTime, relativeTime } = await import("./index");
    expect(relativeTime("not a date")).toBe("");
    expect(dateTime("")).toBe("");
    expect(relativeTime(new Date(Date.now() - 120_000).toISOString())).not.toBe("");
  });
});
