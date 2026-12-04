// Text colours against the backgrounds they sit on, in both themes: WCAG AA
// asks 4.5:1 for body-size text (the entry meta, bylines and read rows are
// 10-13 px in --faint).
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { describe, expect, it } from "vitest";
import { ACCENTS, DEFAULT_ACCENT } from "../lib/appearance";

const css = readFileSync(join(__dirname, "base.css"), "utf8");

/** The custom properties set in the first block that starts with `selector`. */
function tokens(selector: string): Record<string, string> {
  const at = css.indexOf(selector);
  const block = css.slice(css.indexOf("{", at) + 1, css.indexOf("}", at));
  return Object.fromEntries([...block.matchAll(/--([\w-]+):\s*(#[0-9a-f]{6})/gi)].map((m) => [m[1], m[2]]));
}

function luminance(hex: string): number {
  const n = Number.parseInt(hex.slice(1), 16);
  const c = (v: number) => {
    const s = v / 255;
    return s <= 0.03928 ? s / 12.92 : ((s + 0.055) / 1.055) ** 2.4;
  };
  return 0.2126 * c((n >> 16) & 255) + 0.7152 * c((n >> 8) & 255) + 0.0722 * c(n & 255);
}
const contrast = (a: string, b: string) => {
  const [hi, lo] = [luminance(a), luminance(b)].sort((x, y) => y - x) as [number, number];
  return (hi + 0.05) / (lo + 0.05);
};

const themes = { light: tokens(":root {"), dark: tokens(':root[data-theme="dark"]') };
const BACKGROUNDS = ["bg", "surface", "sidebar"];
const TEXT = ["fg", "muted", "faint", "accent", "danger"];

describe("colour contrast", () => {
  for (const [theme, t] of Object.entries(themes)) {
    it(`${theme}: every text colour reads at 4.5:1 on every background`, () => {
      const failing = TEXT.flatMap((fg) =>
        BACKGROUNDS.filter((bg) => contrast(t[fg] as string, t[bg] as string) < 4.5).map(
          (bg) => `${fg} on ${bg}: ${contrast(t[fg] as string, t[bg] as string).toFixed(2)}`,
        ),
      );
      expect(failing).toEqual([]);
    });
  }

  it("every accent preset reads at 4.5:1 as link text in its theme", () => {
    const failing = [...ACCENTS, { id: "default", ...DEFAULT_ACCENT }].flatMap((a) =>
      (["light", "dark"] as const).flatMap((theme) =>
        BACKGROUNDS.filter((bg) => contrast(a[theme], themes[theme][bg] as string) < 4.5).map(
          (bg) => `${a.id} (${theme}) on ${bg}`,
        ),
      ),
    );
    expect(failing).toEqual([]);
  });
});
