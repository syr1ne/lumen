import { describe, expect, it } from "vitest";
import { numericDate } from "../i18n";
import { accentShades, cleanFontName, fontStack, inkOn } from "./appearance";
import { moveCell, orderCells, toggleCell, visibleCells } from "./cells";
import { toggledTheme } from "./prefs";
import { compileRules, highlightDom, newRule, ruleError, segments } from "./spotlight";

describe("appearance", () => {
  it("resolves accents", () => {
    expect(accentShades("")).toBeUndefined();
    expect(accentShades("blue")).toMatchObject({ light: "#1d4ed8", dark: "#60a5fa" });
    expect(accentShades("#123abc")).toEqual({ light: "#123abc", dark: "#123abc" });
    expect(accentShades("url(x)")).toBeUndefined();
    expect(inkOn("#1d4ed8")).toBe("#ffffff");
    expect(inkOn("#facc15")).toBe("#111111");
  });

  it("builds font stacks without letting a name inject CSS", () => {
    expect(fontStack("", "serif")).toBeUndefined();
    expect(fontStack("mono", "serif")).toContain("monospace");
    expect(fontStack("Literata", "serif")).toBe('"Literata", serif');
    expect(cleanFontName('x"; } body { display:none')).toBe("x  body  displaynone");
    expect(fontStack('";}', "serif")).toBeUndefined();
  });

  it("flips the theme so what is on screen always changes", () => {
    for (const dark of [false, true]) {
      for (const start of ["system", "light", "dark"] as const) {
        const shown = (t: string) => (t === "system" ? dark : t === "dark");
        expect(shown(toggledTheme(start, dark))).toBe(!shown(start));
      }
    }
    expect(toggledTheme("system", true)).toBe("light");
    expect(toggledTheme("light", true)).toBe("system");
  });

  it("formats numeric dates", () => {
    const d = new Date(2026, 10, 5, 9, 7);
    expect(numericDate(d, "ymd", true)).toBe("2026-11-05 09:07");
    expect(numericDate(d, "dmy", false)).toBe("05/11/2026");
    expect(numericDate(d, "mdy", false)).toBe("11/05/2026");
  });
});

describe("cells", () => {
  const all = ["a", "b", "c", "d"];

  it("orders saved items first and slots new ones after their neighbour", () => {
    expect(orderCells(all, { order: [], hidden: [] })).toEqual(all);
    expect(orderCells(all, { order: ["c", "a", "zz"], hidden: [] })).toEqual(["c", "d", "a", "b"]);
    expect(orderCells([0, 1, 2, 3], { order: [3, 0, 2], hidden: [] }, 0)).toEqual([0, 1, 3, 2]);
  });

  it("hides, shows and moves", () => {
    const choice = toggleCell({ order: [], hidden: [] }, "b", false);
    expect(visibleCells(all, choice)).toEqual(["a", "c", "d"]);
    expect(visibleCells(all, toggleCell(choice, "b", true))).toEqual(all);
    expect(moveCell(all, 1, -1)).toEqual(["b", "a", "c", "d"]);
    expect(moveCell(all, 0, -1)).toEqual(all);
    // The fixed first item never moves.
    expect(moveCell(all, 1, -1, "a")).toEqual(all);
    // A fixed item can't be hidden from the visible list.
    expect(visibleCells([0, 1], { order: [], hidden: [0] }, 0)).toEqual([0, 1]);
  });
});

describe("spotlight", () => {
  it("marks words, earlier rules winning overlaps", () => {
    const rules = compileRules([
      { ...newRule("#ef4444"), pattern: "rust" },
      { ...newRule("#22c55e"), pattern: "st 2", caseSensitive: true },
      { ...newRule(), pattern: "off", enabled: false },
    ]);
    expect(segments(rules, "Rust 2.0")).toEqual([
      { text: "Rust", color: "#ef4444" },
      { text: " 2", color: "#22c55e" },
      { text: ".0" },
    ]);
    expect(segments(rules, "nothing here")).toEqual([{ text: "nothing here" }]);
  });

  it("validates regexes and treats keywords literally", () => {
    expect(ruleError({ ...newRule(), pattern: "(", regex: true })).toBeTruthy();
    expect(ruleError({ ...newRule(), pattern: "(" })).toBeUndefined();
    const rules = compileRules([
      { ...newRule(), pattern: "a.b" },
      { ...newRule(), pattern: "[0-9]+", regex: true },
      { ...newRule(), pattern: "(", regex: true },
    ]);
    expect(rules).toHaveLength(2);
    expect(
      segments(rules, "axb a.b 42")
        .filter((s) => s.color)
        .map((s) => s.text),
    ).toEqual(["a.b", "42"]);
    // A bad colour falls back to the palette.
    expect(compileRules([{ ...newRule("red;}"), pattern: "x" }])[0]?.color).toBe("#f59e0b");
  });

  it("marks text in an article but not in code", () => {
    const root = document.createElement("div");
    root.innerHTML = "<p>Hello <b>world</b></p><pre>world</pre><code>world</code>";
    highlightDom(compileRules([{ ...newRule(), pattern: "world" }]), root);
    const marks = root.querySelectorAll("mark.spot");
    expect(marks).toHaveLength(1);
    expect(marks[0]?.parentElement?.tagName).toBe("B");
    expect((marks[0] as HTMLElement).style.getPropertyValue("--spot")).toBe("#f59e0b");
  });
});
