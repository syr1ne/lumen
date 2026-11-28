import { describe, expect, it } from "vitest";
import type { Library } from "../../api/client";
import { toggledTheme } from "../../lib/prefs";
import {
  allConflicts,
  bindKeys,
  composing,
  displayKeys,
  findConflicts,
  installShortcuts,
  keyName,
  keysClash,
  normalizeKeys,
  type Overrides,
  parseOverrides,
  resetKeys,
  ShortcutMatcher,
  unbindKey,
} from "../../lib/shortcuts";
import { stepTab } from "../layout/categories";
import { buildTree } from "../library/tree";
import { shortcutsFor } from "./bindings";
import { stepRow, visibleRows } from "./nav";
import { fuzzyScore } from "./Palette";
import { COMMAND_DEFS, type Pane } from "./registry";

const PANES: Pane[] = ["list", "reader", "sidebar"];

/** A keydown for one canonical chord (jsdom isn't Apple: mod is Ctrl). */
function eventFor(chord: string): KeyboardEventInit {
  const parts = chord.split("+");
  const key = chord.endsWith("++") ? "+" : (parts.pop() ?? "");
  const mods = new Set(parts);
  const named: Record<string, string> = {
    space: " ",
    escape: "Escape",
    enter: "Enter",
    tab: "Tab",
    backspace: "Backspace",
    arrowup: "ArrowUp",
    arrowdown: "ArrowDown",
    arrowleft: "ArrowLeft",
    arrowright: "ArrowRight",
  };
  return {
    key: named[key] ?? (mods.has("shift") && key.length === 1 ? key.toUpperCase() : key),
    ctrlKey: mods.has("mod") || mods.has("ctrl"),
    metaKey: mods.has("meta"),
    altKey: mods.has("alt"),
    shiftKey: mods.has("shift") || key === "?",
    bubbles: true,
    cancelable: true,
  };
}

/** Presses a binding (each chord of a sequence) on the document. */
function press(keys: string) {
  for (const chord of keys.split(" "))
    document.body.dispatchEvent(new KeyboardEvent("keydown", eventFor(chord)));
}

describe("command registry", () => {
  it("has unique ids and canonical default keys", () => {
    const ids = COMMAND_DEFS.map((d) => d.id);
    expect(new Set(ids).size).toBe(ids.length);
    for (const d of COMMAND_DEFS) for (const k of d.keys) expect(normalizeKeys(k)).toBe(k);
  });

  it("has no clashing defaults", () => {
    expect(allConflicts(COMMAND_DEFS, {})).toEqual([]);
  });

  it("dispatches every registered binding, in its pane", () => {
    for (const pane of PANES) {
      const ran: string[] = [];
      const commands = COMMAND_DEFS.map((d) => ({ ...d, run: () => ran.push(d.id) }));
      const stop = installShortcuts(() => shortcutsFor(commands, pane, {}));
      try {
        for (const d of COMMAND_DEFS) {
          if (d.pane && d.pane !== pane) continue;
          for (const keys of d.keys) {
            ran.length = 0;
            press(keys);
            expect([keys, ran]).toEqual([keys, [d.id]]);
          }
        }
      } finally {
        stop();
      }
    }
  });

  it("dispatches rebound keys and leaves the old ones inert", () => {
    const ran: string[] = [];
    const commands = COMMAND_DEFS.map((d) => ({ ...d, run: () => ran.push(d.id) }));
    const result = bindKeys(COMMAND_DEFS, {}, "entry.star", 0, "x");
    expect(result.ok).toBe(true);
    const custom = result.ok ? result.overrides : {};
    const stop = installShortcuts(() => shortcutsFor(commands, "list", custom));
    try {
      press("x");
      press("s");
      expect(ran).toEqual(["entry.star"]);
    } finally {
      stop();
    }
  });

  it("ignores keys that confirm an input method's candidate (Safari: keyCode 229)", () => {
    const ran: string[] = [];
    const commands = COMMAND_DEFS.map((d) => ({ ...d, run: () => ran.push(d.id) }));
    const stop = installShortcuts(() => shortcutsFor(commands, "list", {}));
    try {
      document.body.dispatchEvent(new KeyboardEvent("keydown", { key: "s", keyCode: 229, bubbles: true }));
      expect(ran).toEqual([]);
      expect(composing(new KeyboardEvent("keydown", { key: "Enter", keyCode: 229 }))).toBe(true);
      expect(composing(new KeyboardEvent("keydown", { key: "Enter", isComposing: true }))).toBe(true);
      expect(composing(new KeyboardEvent("keydown", { key: "Enter", keyCode: 13 }))).toBe(false);
    } finally {
      stop();
    }
  });

  it("leaves AltGr characters alone (Windows reports them as Ctrl+Alt)", () => {
    const ran: string[] = [];
    const stop = installShortcuts(() => [{ keys: "mod+alt+s", run: () => ran.push("share") }]);
    try {
      const e = new KeyboardEvent("keydown", {
        key: "ś",
        code: "KeyS",
        ctrlKey: true,
        altKey: true,
        bubbles: true,
      });
      Object.defineProperty(e, "getModifierState", { value: (k: string) => k === "AltGraph" });
      document.body.dispatchEvent(e);
      expect(ran).toEqual([]);
    } finally {
      stop();
    }
  });

  it("uses the bindings of the dialog with the focus, wherever it is in the page", () => {
    const ran: string[] = [];
    const lightbox = document.createElement("dialog");
    lightbox.className = "lightbox";
    const quick = document.createElement("dialog");
    quick.className = "quick";
    const button = document.createElement("button");
    lightbox.append(button);
    document.body.append(lightbox, quick);
    lightbox.setAttribute("open", "");
    quick.setAttribute("open", "");
    button.focus();
    const stop = installShortcuts(() => [
      { keys: "p", dialog: ".quick", run: () => ran.push("quick") },
      { keys: "p", dialog: ".lightbox", run: () => ran.push("lightbox") },
    ]);
    try {
      button.dispatchEvent(new KeyboardEvent("keydown", { key: "p", bubbles: true }));
      expect(ran).toEqual(["lightbox"]);
    } finally {
      stop();
      lightbox.remove();
      quick.remove();
    }
  });

  it("lets ⌘K and ? close the dialogs they opened, and nothing else", () => {
    const ran: string[] = [];
    const commands = COMMAND_DEFS.map((d) => ({ ...d, run: () => ran.push(d.id) }));
    const stop = installShortcuts(() => shortcutsFor(commands, "list", {}));
    const dialog = document.body.appendChild(document.createElement("dialog"));
    const input = dialog.appendChild(document.createElement("input"));
    try {
      dialog.setAttribute("open", "");
      dialog.className = "dialog palette";
      input.dispatchEvent(new KeyboardEvent("keydown", eventFor("mod+k")));
      input.dispatchEvent(new KeyboardEvent("keydown", eventFor("j")));
      press("?");
      dialog.className = "dialog help-sheet";
      press("?");
      press("mod+k");
      expect(ran).toEqual(["app.palette", "app.help"]);
    } finally {
      dialog.remove();
      stop();
    }
  });

  it("leaves typing alone, except for ⌘ chords that say so", () => {
    const ran: string[] = [];
    const commands = COMMAND_DEFS.map((d) => ({ ...d, run: () => ran.push(d.id) }));
    const stop = installShortcuts(() => shortcutsFor(commands, "list", {}));
    const input = document.body.appendChild(document.createElement("input"));
    try {
      for (const keys of ["j", "g", "p", "n", "mod+backspace", "mod+k"])
        for (const chord of keys.split(" "))
          input.dispatchEvent(new KeyboardEvent("keydown", eventFor(chord)));
      expect(ran).toEqual(["app.palette"]);
    } finally {
      input.remove();
      stop();
    }
  });

  it("leaves Enter and Space to focused buttons and links", () => {
    const ran: string[] = [];
    const commands = COMMAND_DEFS.map((d) => ({ ...d, run: () => ran.push(d.id) }));
    const stop = installShortcuts(() => shortcutsFor(commands, "list", {}));
    const button = document.body.appendChild(document.createElement("button"));
    try {
      button.dispatchEvent(new KeyboardEvent("keydown", eventFor("enter")));
      button.dispatchEvent(new KeyboardEvent("keydown", eventFor("tab")));
      expect(ran).toEqual([]);
      press("enter");
      expect(ran).toEqual(["entry.open"]);
    } finally {
      button.remove();
      stop();
    }
  });
});

describe("rebinding", () => {
  const defs = [
    { id: "star", keys: ["s"] },
    { id: "later", keys: ["b"] },
    { id: "starred", keys: ["g s"] },
    { id: "next", keys: ["j"], pane: "list" },
    { id: "down", keys: ["j", "space"], pane: "reader" },
  ];

  it("finds clashes, including sequence prefixes, only where panes meet", () => {
    expect(keysClash("g", "g s")).toBe(true);
    expect(keysClash("g s", "g")).toBe(true);
    expect(keysClash("g s", "g a")).toBe(false);
    expect(keysClash("Shift+A", "shift+a")).toBe(true);
    expect(findConflicts(defs, {}, "star", ["g"])).toEqual([{ id: "starred", keys: ["g s"] }]);
    // `j` in the list and `j` in the reader never meet…
    expect(allConflicts(defs, {})).toEqual([]);
    // …but a key that works everywhere meets both.
    expect(findConflicts(defs, {}, "star", ["j"]).map((c) => c.id)).toEqual(["next", "down"]);
  });

  it("never saves a clash: asks, then swaps or replaces", () => {
    const asked = bindKeys(defs, {}, "star", 0, "b");
    expect(asked).toEqual({ ok: false, conflicts: [{ id: "later", keys: ["b"] }], canSwap: true });

    const swapped = bindKeys(defs, {}, "star", 0, "b", "swap");
    expect(swapped).toEqual({ ok: true, overrides: { star: ["b"], later: ["s"] } });

    const replaced = bindKeys(defs, {}, "star", 0, "b", "replace");
    expect(replaced).toEqual({ ok: true, overrides: { star: ["b"], later: [] } });
    if (replaced.ok) expect(allConflicts(defs, replaced.overrides)).toEqual([]);
  });

  it("can't swap when adding a key (nothing to give back)", () => {
    const asked = bindKeys(defs, {}, "star", undefined, "b");
    expect(asked.ok).toBe(false);
    if (!asked.ok) expect(asked.canSwap).toBe(false);
    expect(bindKeys(defs, {}, "star", undefined, "b", "swap").ok).toBe(false);
    expect(bindKeys(defs, {}, "star", undefined, "b", "replace")).toEqual({
      ok: true,
      overrides: { star: ["s", "b"], later: [] },
    });
  });

  it("drops overrides that equal the defaults, and unbinds", () => {
    const moved = bindKeys(defs, {}, "star", 0, "x");
    expect(moved).toEqual({ ok: true, overrides: { star: ["x"] } });
    const back = bindKeys(defs, moved.ok ? moved.overrides : {}, "star", 0, "s");
    expect(back).toEqual({ ok: true, overrides: {} });
    expect(unbindKey(defs, {}, "down", 1)).toEqual({ down: ["j"] });
  });

  it("resets to defaults, asking when another command took one of them", () => {
    const custom: Overrides = { star: ["x"], later: ["s"] };
    const asked = resetKeys(defs, custom, "star");
    expect(asked.ok).toBe(false);
    expect(resetKeys(defs, custom, "star", "replace")).toEqual({ ok: true, overrides: { later: [] } });
    expect(resetKeys(defs, { star: ["x"] }, "star")).toEqual({ ok: true, overrides: {} });
  });

  it("reads stored keys defensively", () => {
    expect(parseOverrides(null)).toEqual({});
    expect(parseOverrides([1])).toEqual({});
    expect(parseOverrides({ a: ["Shift+A", "G  S"], b: "x", c: [1] })).toEqual({ a: ["shift+a", "g s"] });
  });
});

describe("keys", () => {
  const name = (key: string, mods: Partial<KeyboardEvent> & { code?: string } = {}) =>
    keyName({ key, metaKey: false, ctrlKey: false, altKey: false, shiftKey: false, ...mods });

  it("names presses canonically", () => {
    expect(name(" ")).toBe("space");
    expect(name("ArrowDown")).toBe("arrowdown");
    expect(name("Tab", { shiftKey: true })).toBe("shift+tab");
    expect(name("K", { ctrlKey: true, shiftKey: true })).toBe("mod+shift+k");
    // Alt types another character on macOS: the physical key decides.
    expect(name("ß", { altKey: true, ctrlKey: true, code: "KeyS" })).toBe("mod+alt+s");
  });

  it("shows keys for the platform", () => {
    expect(displayKeys("mod+shift+k", true)).toBe("⌘⇧K");
    expect(displayKeys("mod+shift+k", false)).toBe("Ctrl+Shift+K");
    expect(displayKeys("g s", false)).toBe("G S");
    expect(displayKeys("arrowdown", false)).toBe("↓");
    expect(displayKeys("mod+,", true)).toBe("⌘,");
    expect(displayKeys("shift++", false)).toBe("Shift++");
  });

  it("matches a sequence's second key within a second", () => {
    const m = new ShortcutMatcher(() => [{ keys: "g g", run: () => {} }]);
    expect(m.press("g", 0)).toBeUndefined();
    expect(m.press("g", 500)?.keys).toBe("g g");
  });
});

describe("navigation helpers", () => {
  it("toggles the theme relative to what's on screen", () => {
    // "system" on a dark device: the first press goes light.
    expect(toggledTheme("system", true)).toBe("light");
    expect(toggledTheme("light", true)).toBe("system");
    expect(toggledTheme("system", false)).toBe("dark");
    expect(toggledTheme("dark", false)).toBe("system");
    expect(toggledTheme("dark", true)).toBe("light");
    expect(toggledTheme("light", false)).toBe("dark");
  });

  it("cycles tabs", () => {
    const tabs = ["all", 0, 2, 4] as const;
    expect(stepTab(tabs, 4, 1)).toBe("all");
    expect(stepTab(tabs, "all", -1)).toBe(4);
    // Follows the strip's order (hidden categories skipped).
    expect(stepTab(tabs, 2, 1)).toBe(4);
    expect(stepTab([...tabs, "hidden"], 4, 1)).toBe("hidden");
  });

  it("steps through the visible sidebar rows", () => {
    const sub = (id: number, folder: number | null) => ({
      id,
      feed_id: id * 10,
      folder_id: folder,
      title: `s${id}`,
      sort_order: id,
      unread_count: 0,
    });
    const library = {
      folders: [{ id: 1, name: "A", parent_id: null, sort_order: 0 }],
      subscriptions: [sub(1, 1), sub(2, null)],
    } as unknown as Library;
    const tree = buildTree(library);
    const open = visibleRows(tree, new Set());
    expect(open).toEqual([
      { kind: "folder", id: 1 },
      { kind: "feed", feedId: 10 },
      { kind: "feed", feedId: 20 },
    ]);
    const closed = visibleRows(tree, new Set([1]));
    expect(closed).toHaveLength(2);
    expect(stepRow(open, { kind: "folder", id: 1 }, 1)).toEqual({ kind: "feed", feedId: 10 });
    expect(stepRow(open, { kind: "feed", feedId: 20 }, 1)).toEqual({ kind: "feed", feedId: 20 });
    expect(stepRow(open, undefined, -1)).toEqual({ kind: "feed", feedId: 20 });
  });
});

describe("palette ranking", () => {
  it("prefers every word in any order, then letters in order", () => {
    expect(fuzzyScore("light theme", "Theme: light")).toBeLessThan(100);
    expect(fuzzyScore("thlt", "Theme: light")).toBeGreaterThanOrEqual(100);
    expect(fuzzyScore("zzz", "Theme: light")).toBeUndefined();
  });
});
