import { describe, expect, it } from "vitest";
import type { Condition } from "../../api/client";
import { addressProblem, cleanAddress, listAddress, shareUrl, suggestAddress } from "../library/share";
import {
  cleanConditions,
  FIELDS,
  groupsOf,
  KIND_OPS,
  normalise,
  opsFor,
  parseRulesFile,
  placeholderFor,
  portable,
  regexErrorFor,
  rowProblem,
  withField,
} from "./conditions";
import { resetOpenModes, takeOpenMode } from "./openMode";

const c = (field: Condition["field"], op: Condition["op"], value = ""): Condition => ({ field, op, value });

describe("typed conditions", () => {
  it("offers only the operators each field takes (as the server does)", () => {
    // lumen_core::rules::Field::ops, field by field.
    const server: Record<string, string[]> = {
      text: ["contains", "not_contains", "eq", "not_eq", "regex"],
      number: ["eq", "not_eq", "gt", "lt"],
      view: ["eq", "not_eq"],
      status: ["eq"],
    };
    for (const f of FIELDS) expect([...opsFor(f.id)].sort()).toEqual([...(server[f.kind] ?? [])].sort());
    expect(FIELDS).toHaveLength(13);
    expect(new Set(FIELDS.map((f) => f.id)).size).toBe(13);
    expect(KIND_OPS.status).toEqual(["eq"]);
  });

  it("keeps the operator and value only while they still apply", () => {
    // Text to text: both kept.
    expect(withField(c("entry_title", "regex", "^Rust"), "feed_title")).toEqual(
      c("feed_title", "regex", "^Rust"),
    );
    // Text to a number: "contains" doesn't apply, the text isn't a number.
    expect(withField(c("entry_title", "contains", "rust"), "media_count")).toEqual(
      c("media_count", "eq", ""),
    );
    // "is" survives into a view, which starts at its first choice.
    expect(withField(c("entry_title", "eq", "x"), "view")).toEqual(c("view", "eq", "articles"));
    expect(withField(c("view", "not_eq", "videos"), "status")).toEqual(c("status", "eq", "unread"));
    // Number to number keeps the value.
    expect(withField(c("media_count", "gt", "3"), "attachment_duration")).toEqual(
      c("attachment_duration", "gt", "3"),
    );
  });

  it("normalises stored and imported rows", () => {
    expect(normalise(c("view", "eq", "2"))).toEqual(c("view", "eq", "pictures"));
    expect(normalise(c("view", "not_eq", "Videos"))).toEqual(c("view", "not_eq", "videos"));
    expect(normalise(c("view", "contains", "nonsense"))).toEqual(c("view", "eq", "articles"));
    expect(normalise(c("status", "eq", "maybe"))).toEqual(c("status", "eq", "unread"));
    expect(normalise(c("media_count", "contains", " 4 "))).toEqual(c("media_count", "eq", "4"));
    // Text keeps its spaces (they can matter in "contains").
    expect(normalise(c("entry_title", "contains", " a "))).toEqual(c("entry_title", "contains", " a "));
    expect(groupsOf(undefined)).toEqual([[c("entry_title", "contains", "")]]);
    expect(groupsOf({ any: [[c("view", "eq", "5")]] })).toEqual([[c("view", "eq", "notifications")]]);
  });

  it("saves filled rows only, numbers trimmed", () => {
    const groups = [
      [c("entry_title", "contains", "  "), c("view", "eq", "audio"), c("media_count", "gt", " 2 ")],
      [c("entry_author", "eq", "")],
      [c("status", "eq", "starred")],
    ];
    expect(cleanConditions(groups)).toEqual({
      any: [[c("view", "eq", "audio"), c("media_count", "gt", "2")], [c("status", "eq", "starred")]],
    });
  });

  it("flags bad numbers before the server does, and places the server's regex reason", () => {
    expect(rowProblem(c("media_count", "gt", "lots"))).toBe("rules.problem.number");
    expect(rowProblem(c("attachment_duration", "lt", "-5"))).toBe("rules.problem.negative");
    expect(rowProblem(c("media_count", "gt", ""))).toBeUndefined();
    expect(rowProblem(c("entry_title", "contains", "lots"))).toBeUndefined();
    const message = "invalid regex “(”: regex parse error";
    expect(regexErrorFor(c("entry_title", "regex", "("), message)).toBe(true);
    expect(regexErrorFor(c("entry_title", "regex", "ok"), message)).toBe(false);
    expect(regexErrorFor(c("entry_title", "contains", "("), message)).toBe(false);
    expect(regexErrorFor(c("entry_title", "regex", "("), undefined)).toBe(false);
  });

  it("says what a value is", () => {
    expect(placeholderFor(c("entry_title", "regex"))).toBe("rules.placeholder.regex");
    expect(placeholderFor(c("entry_title", "contains"))).toBe("rules.placeholder.text");
    expect(placeholderFor(c("attachment_duration", "gt"))).toBe("rules.placeholder.seconds");
    expect(placeholderFor(c("media_count", "gt"))).toBe("rules.placeholder.count");
    expect(placeholderFor(c("view", "eq"))).toBeUndefined();
  });
});

describe("rules as files", () => {
  it("reads one rule, a list, or an export wrapper", () => {
    expect(parseRulesFile('{"name":"a","actions":[]}')).toEqual([{ name: "a", actions: [] }]);
    expect(parseRulesFile('[{"name":"a"},{"name":"b"}]')).toHaveLength(2);
    expect(parseRulesFile('{"rules":[{"name":"a"}]}')).toEqual([{ name: "a" }]);
    expect(parseRulesFile("[]")).toBeUndefined();
    expect(parseRulesFile("not json")).toBeUndefined();
    expect(parseRulesFile('"text"')).toBeUndefined();
    expect(parseRulesFile("null")).toBeUndefined();
  });

  it("copies a rule without its id or version", () => {
    const out = portable({
      name: "Mute",
      enabled: false,
      scope: { kind: "all" },
      conditions: { any: [] },
      actions: [{ type: "mark_read" }],
    });
    expect(out).toEqual({
      name: "Mute",
      enabled: false,
      trigger: "new_entry",
      scope: { kind: "all" },
      conditions: { any: [] },
      actions: [{ type: "mark_read" }],
    });
  });
});

describe("open modes", () => {
  it("apply once per entry", () => {
    resetOpenModes();
    expect(takeOpenMode({ id: 1, open_mode: "website" })).toBe("website");
    expect(takeOpenMode({ id: 1, open_mode: "website" })).toBeUndefined();
    expect(takeOpenMode({ id: 2, open_mode: null })).toBeUndefined();
    expect(takeOpenMode({ id: 3, open_mode: "full_text" })).toBe("full_text");
  });
});

describe("list addresses", () => {
  it("are checked as the server checks them", () => {
    expect(addressProblem("my-picks")).toBeUndefined();
    expect(addressProblem(" My-Picks ")).toBeUndefined();
    expect(cleanAddress(" My-Picks ")).toBe("my-picks");
    expect(addressProblem("ab")).toBe("length");
    expect(addressProblem("a".repeat(41))).toBe("length");
    expect(addressProblem("my picks")).toBe("chars");
    expect(addressProblem("café")).toBe("chars");
    expect(addressProblem("-abc")).toBe("hyphens");
    expect(addressProblem("abc-")).toBe("hyphens");
    expect(addressProblem("a--b")).toBe("hyphens");
    expect(addressProblem("admin")).toBe("reserved");
    expect(addressProblem("RSS")).toBe("reserved");
  });

  it("are suggested from the title", () => {
    expect(suggestAddress("Morning Reads!")).toBe("morning-reads");
    expect(suggestAddress("  Café  Crème ")).toBe("cafe-creme");
    expect(suggestAddress("日本語")).toBe("");
    expect(suggestAddress("x".repeat(60))).toHaveLength(40);
    expect(suggestAddress(`${"a".repeat(39)} b`)).toBe("a".repeat(39));
  });

  it("link to the chosen address first", () => {
    const random = { share_slug: "Rand0mRand0mRand0mRand", custom_slug: null };
    expect(listAddress(random)).toBe("Rand0mRand0mRand0mRand");
    expect(shareUrl({ ...random, custom_slug: "picks" }, "https://r.example")).toBe(
      "https://r.example/l/picks",
    );
  });
});
