// The i18n layer: every user-facing string goes through t(), with an entry in
// each of locales/en.json, zh-CN.json and ja.json (CI checks the keys match).
import { createSignal } from "solid-js";
import en from "../../locales/en.json";
import ja from "../../locales/ja.json";
import zhCN from "../../locales/zh-CN.json";

export type Key = keyof typeof en;
export type Locale = "en" | "zh-CN" | "ja";

const catalogs: Record<Locale, Partial<Record<Key, string>>> = { en, "zh-CN": zhCN, ja };

/** The best supported locale for a list of BCP 47 tags (e.g. navigator.languages). */
export function pickLocale(tags: readonly string[]): Locale {
  for (const tag of tags) {
    const lower = tag.toLowerCase();
    if (lower.startsWith("zh")) return "zh-CN";
    if (lower.startsWith("ja")) return "ja";
    if (lower.startsWith("en")) return "en";
  }
  return "en";
}

const initial = typeof navigator === "undefined" ? "en" : pickLocale(navigator.languages);
const [locale, setLocale] = createSignal<Locale>(initial);

export { locale, setLocale };

/** The string for `key` in `lang` (the current locale by default), falling back to English. */
export function t(key: Key, lang: Locale = locale()): string {
  return catalogs[lang][key] ?? en[key];
}
