import { readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { describe, expect, it } from "vitest";
import { type Key, tIn } from "../../i18n";
import { SETTINGS_SECTIONS, searchSettings } from "./search";
import { TABS } from "./tabs";

const en = (key: Key) => tIn("en", key);
const everyTab = TABS.map((x) => x.id);

describe("settings search", () => {
  it("finds a setting inside a section, and says which", () => {
    const [hit] = searchSettings("accent", en, everyTab);
    expect(hit).toEqual({ tab: "appearance", tabLabel: "Appearance", title: "Look", match: "Accent colour" });
  });

  it("puts sections whose heading matches first", () => {
    const hits = searchSettings("password", en, everyTab);
    expect(hits[0]?.title).toBe("Change password");
    expect(hits[0]?.match).toBeUndefined();
    // Then the sections that only hold a password setting.
    expect(hits.map((h) => h.title)).toContain("Hidden feeds");
  });

  it("needs every word, in any case, from the heading, the settings or the tab", () => {
    expect(searchSettings("REFRESH min", en, everyTab).map((h) => h.title)).toEqual(["Refreshing"]);
    expect(searchSettings("account email", en, everyTab).map((h) => h.title)).toContain("Sign-in email");
    expect(searchSettings("nothing like this", en, everyTab)).toEqual([]);
    expect(searchSettings("   ", en, everyTab)).toEqual([]);
  });

  it("leaves out tabs this person doesn't have (admin, desktop)", () => {
    const tabs = everyTab.filter((id) => id !== "server" && id !== "users");
    expect(searchSettings("rsshub", en, everyTab).some((h) => h.tab === "server")).toBe(true);
    expect(searchSettings("rsshub", en, tabs).some((h) => h.tab === "server")).toBe(false);
  });

  it("knows only real tabs", () => {
    for (const s of SETTINGS_SECTIONS) expect(everyTab).toContain(s.tab);
  });
});

/** Every settings file's source, by path. */
function sources(dir: string, out = new Map<string, string>()): Map<string, string> {
  for (const entry of readdirSync(dir, { withFileTypes: true })) {
    const path = join(dir, entry.name);
    if (entry.isDirectory()) sources(path, out);
    else if (/\.tsx$/.test(entry.name) && !/\.test\./.test(entry.name)) {
      const text = readFileSync(path, "utf8");
      if (text.includes("settings-section")) out.set(path, text);
    }
  }
  return out;
}

describe("the search index", () => {
  // Headings written as <h2 …>{t("key")…, or a SectionForm's title={t("key")}.
  const files = sources(join(__dirname, ".."));
  const headings = new Set<string>();
  for (const text of files.values()) {
    for (const m of text.matchAll(/<h2[^>]*>\s*\{t\("([^"]+)"/g)) if (m[1]) headings.add(m[1]);
    for (const m of text.matchAll(/<SectionForm[\s\S]*?title=\{t\("([^"]+)"\)\}/g))
      if (m[1]) headings.add(m[1]);
  }
  const indexed = new Set<string>(SETTINGS_SECTIONS.map((s) => s.title));

  it("lists every section of Settings (add new ones to search.ts)", () => {
    expect(headings.size).toBeGreaterThan(30);
    expect([...headings].filter((k) => !indexed.has(k))).toEqual([]);
  });

  it("lists only sections that exist", () => {
    expect([...indexed].filter((k) => !headings.has(k))).toEqual([]);
  });
});
