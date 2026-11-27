// The i18n layer: every user-facing string goes through t(), with an entry in
// each of locales/en.json, zh-CN.json and ja.json (`pnpm check:locales`
// checks the keys match). English is bundled (it is the fallback); the
// others load on demand, so the first download carries one language.

import { createSignal } from "solid-js";
import en from "../../locales/en.json";
import { type DateFormat, dateFormat } from "../lib/prefs";
import { readPref, watchPref, writePref } from "../lib/storage";

export type Key = keyof typeof en;
export type Locale = "en" | "zh-CN" | "ja";
export type Vars = Record<string, string | number>;

export const LOCALES: readonly { id: Locale; name: string }[] = [
  { id: "en", name: "English" },
  { id: "zh-CN", name: "简体中文" },
  { id: "ja", name: "日本語" },
];

type Catalog = Partial<Record<Key, string>>;
const [catalogs, setCatalogs] = createSignal<Partial<Record<Locale, Catalog>>>({ en });
const loaders: Record<Exclude<Locale, "en">, () => Promise<{ default: Catalog }>> = {
  "zh-CN": () => import("../../locales/zh-CN.json"),
  ja: () => import("../../locales/ja.json"),
};

/** Loads a language's strings (once); English is always there. */
export async function loadLocale(lang: Locale): Promise<void> {
  if (catalogs()[lang]) return;
  if (lang === "en") return;
  const strings = (await loaders[lang]()).default;
  setCatalogs((all) => ({ ...all, [lang]: strings }));
}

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

function isLocale(v: unknown): v is Locale {
  return v === "en" || v === "zh-CN" || v === "ja";
}

function savedLocale(): Locale {
  const saved = readPref("locale");
  if (isLocale(saved)) return saved;
  return typeof navigator === "undefined" ? "en" : pickLocale(navigator.languages);
}
const [locale, setLocaleSignal] = createSignal<Locale>(savedLocale());
// The language follows the account: another device may change it.
watchPref("locale", () => {
  const next = savedLocale();
  void loadLocale(next).then(() => {
    setLocaleSignal(next);
    if (typeof document !== "undefined") document.documentElement.lang = next;
  });
});

export { locale };

/** Switches the language once its strings are loaded (and saves the choice). */
export async function setLocale(next: Locale): Promise<void> {
  writePref("locale", next);
  await loadLocale(next);
  setLocaleSignal(next);
  if (typeof document !== "undefined") document.documentElement.lang = next;
}

/** Replaces `{name}` placeholders. */
export function format(template: string, vars?: Vars): string {
  if (!vars) return template;
  return template.replace(/\{(\w+)\}/g, (m, name: string) => (name in vars ? String(vars[name]) : m));
}

/** The string for `key` in the current locale, falling back to English. */
export function t(key: Key, vars?: Vars): string {
  return tIn(locale(), key, vars);
}

export function tIn(lang: Locale, key: Key, vars?: Vars): string {
  return format(catalogs()[lang]?.[key] ?? en[key], vars);
}

/**
 * A date as 2026-11-25, 25/11/2026 or 11/25/2026 (the date format
 * preference), optionally with the time, in local time.
 */
export function numericDate(date: Date, format: Exclude<DateFormat, "">, withTime: boolean): string {
  const pad = (n: number) => String(n).padStart(2, "0");
  const [y, m, d] = [date.getFullYear(), pad(date.getMonth() + 1), pad(date.getDate())];
  const day = format === "dmy" ? `${d}/${m}/${y}` : format === "mdy" ? `${m}/${d}/${y}` : `${y}-${m}-${d}`;
  return withTime ? `${day} ${pad(date.getHours())}:${pad(date.getMinutes())}` : day;
}

/** "3 minutes ago"-style text in the current locale; older dates follow the date format. */
export function relativeTime(iso: string, now: number = Date.now()): string {
  const seconds = Math.round((new Date(iso).getTime() - now) / 1000);
  const rtf = new Intl.RelativeTimeFormat(locale(), { numeric: "auto", style: "short" });
  const abs = Math.abs(seconds);
  if (abs < 60) return rtf.format(seconds, "second");
  if (abs < 3600) return rtf.format(Math.round(seconds / 60), "minute");
  if (abs < 86_400) return rtf.format(Math.round(seconds / 3600), "hour");
  if (abs < 7 * 86_400) return rtf.format(Math.round(seconds / 86_400), "day");
  const format = dateFormat();
  if (format) return numericDate(new Date(iso), format, false);
  return new Intl.DateTimeFormat(locale(), { dateStyle: "medium" }).format(new Date(iso));
}

/** A full date and time in the current locale (or the date format). */
export function dateTime(iso: string): string {
  const format = dateFormat();
  if (format) return numericDate(new Date(iso), format, true);
  return new Intl.DateTimeFormat(locale(), { dateStyle: "long", timeStyle: "short" }).format(new Date(iso));
}
