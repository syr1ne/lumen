// What a rule condition can say, per field: the operators that apply, the
// kind of value (text, a number, a view, a status) and how an edited row
// stays valid. Mirrors `lumen_core::rules::Field::ops`; the server checks
// again on save and in the preview.

import type { Action, Condition, Conditions, Rule } from "../../api/client";
import type { Key } from "../../i18n";

export type Field = Condition["field"];
export type Op = Condition["op"];
type Kind = "text" | "number" | "view" | "status";

/** Where a text field's suggestions come from (the reader's own library). */
export type Suggest = "folders" | "feed_titles" | "feed_urls" | "site_urls";

interface FieldInfo {
  id: Field;
  label: Key;
  kind: Kind;
  suggest?: Suggest;
}

export const FIELDS: FieldInfo[] = [
  { id: "entry_title", label: "rules.field.entry_title", kind: "text" },
  { id: "entry_content", label: "rules.field.entry_content", kind: "text" },
  { id: "entry_author", label: "rules.field.entry_author", kind: "text" },
  { id: "entry_url", label: "rules.field.entry_url", kind: "text" },
  { id: "entry_category", label: "rules.field.entry_category", kind: "text" },
  { id: "feed_title", label: "rules.field.feed_title", kind: "text", suggest: "feed_titles" },
  { id: "feed_url", label: "rules.field.feed_url", kind: "text", suggest: "feed_urls" },
  { id: "site_url", label: "rules.field.site_url", kind: "text", suggest: "site_urls" },
  { id: "folder", label: "rules.field.folder", kind: "text", suggest: "folders" },
  { id: "view", label: "rules.field.view", kind: "view" },
  { id: "status", label: "rules.field.status", kind: "status" },
  { id: "media_count", label: "rules.field.media_count", kind: "number" },
  { id: "attachment_duration", label: "rules.field.attachment_duration", kind: "number" },
];

export const OP_LABELS: Record<Op, Key> = {
  contains: "rules.op.contains",
  not_contains: "rules.op.not_contains",
  eq: "rules.op.eq",
  not_eq: "rules.op.not_eq",
  regex: "rules.op.regex",
  gt: "rules.op.gt",
  lt: "rules.op.lt",
};

/** The operators each kind of field takes, in the order they're offered. */
export const KIND_OPS: Record<Kind, Op[]> = {
  text: ["contains", "not_contains", "eq", "not_eq", "regex"],
  number: ["eq", "not_eq", "gt", "lt"],
  view: ["eq", "not_eq"],
  status: ["eq"],
};

/** The views by their stored name, in the view tabs' order (0 to 5). */
export const VIEW_VALUES = ["articles", "social", "pictures", "videos", "audio", "notifications"] as const;

export const STATUS_VALUES: { id: string; label: Key }[] = [
  { id: "unread", label: "rules.status.unread" },
  { id: "read", label: "rules.status.read" },
  { id: "starred", label: "rules.status.starred" },
  { id: "unstarred", label: "rules.status.unstarred" },
];

export function fieldInfo(field: Field): FieldInfo {
  return FIELDS.find((f) => f.id === field) ?? (FIELDS[0] as FieldInfo);
}

export function kindOf(field: Field): Kind {
  return fieldInfo(field).kind;
}

export function opsFor(field: Field): Op[] {
  return KIND_OPS[kindOf(field)];
}

/** A value a field starts with: the first choice of a list, else nothing. */
function startValue(kind: Kind): string {
  if (kind === "view") return VIEW_VALUES[0];
  if (kind === "status") return "unread";
  return "";
}

export const blankCondition = (): Condition => ({ field: "entry_title", op: "contains", value: "" });

/**
 * A row after its field changes: the operator stays if the new field takes
 * it (else the field's first one), and the value stays only within the same
 * kind of field (text stays text; a view or status starts at its first
 * choice).
 */
export function withField(c: Condition, field: Field): Condition {
  const from = kindOf(c.field);
  const to = kindOf(field);
  const ops = KIND_OPS[to];
  const op = ops.includes(c.op) ? c.op : (ops[0] as Op);
  const value = from === to ? (c.value ?? "") : startValue(to);
  return { field, op, value };
}

/**
 * Brings a stored or imported row to what the editor offers: an operator
 * the field takes, a view or status from its list (views may be stored as
 * `0` to `5` or in any case).
 */
export function normalise(c: Condition): Condition {
  const kind = kindOf(c.field);
  const ops = KIND_OPS[kind];
  const op = ops.includes(c.op) ? c.op : (ops[0] as Op);
  let value = (c.value ?? "").trim();
  if (kind === "view") {
    const n = Number(value);
    const named = VIEW_VALUES.find((v) => v === value.toLowerCase());
    value =
      named ??
      (value !== "" && Number.isInteger(n) && n >= 0 && n <= 5 ? VIEW_VALUES[n] : undefined) ??
      VIEW_VALUES[0];
  } else if (kind === "status") {
    value = STATUS_VALUES.some((s) => s.id === value) ? value : "unread";
  } else if (kind === "text") {
    value = c.value ?? "";
  }
  return { field: c.field, op, value };
}

/** Groups of conditions, normalised, so there is always one group to edit. */
export function groupsOf(c: Conditions | undefined): Condition[][] {
  const any = c?.any ?? [];
  return any.length > 0 ? any.map((g) => g.map(normalise)) : [[blankCondition()]];
}

/** Whether a row says something (blank text and number rows are left out). */
function isFilled(c: Condition): boolean {
  const kind = kindOf(c.field);
  return kind === "view" || kind === "status" || (c.value ?? "").trim() !== "";
}

/** Drops blank rows and empty groups before saving or previewing. */
export function cleanConditions(groups: Condition[][]): Conditions {
  return {
    any: groups
      .map((g) =>
        g
          .filter(isFilled)
          .map((c) => (kindOf(c.field) === "number" ? { ...c, value: (c.value ?? "").trim() } : c)),
      )
      .filter((g) => g.length > 0),
  };
}

/**
 * Whether a rewrite has text to find, so it is saved. Only an empty one is
 * left out: spaces are text too (two spaces to one, a no-break space to a
 * space), as the server takes them.
 */
export function rewriteIsFilled(r: { from: string }): boolean {
  return r.from !== "";
}

/** What is wrong with a row, as a message key, before the server is asked. */
export function rowProblem(c: Condition): Key | undefined {
  if (kindOf(c.field) === "number") {
    const v = (c.value ?? "").trim();
    if (v !== "" && !Number.isFinite(Number(v))) return "rules.problem.number";
    if (v !== "" && Number(v) < 0) return "rules.problem.negative";
  }
  return undefined;
}

/**
 * Whether the server's message about a pattern is about this row: Rust
 * names the pattern in “…” (`invalid regex “(”: …`), so the editor can put
 * the reason next to the row it belongs to.
 */
export function regexErrorFor(c: Condition, message: string | undefined): boolean {
  return !!message && c.op === "regex" && message.includes(`“${c.value ?? ""}”`);
}

/** The value's placeholder: a pattern, text, or a number's unit. */
export function placeholderFor(c: Condition): Key | undefined {
  if (c.op === "regex") return "rules.placeholder.regex";
  if (c.field === "attachment_duration") return "rules.placeholder.seconds";
  if (c.field === "media_count") return "rules.placeholder.count";
  if (kindOf(c.field) === "text") return "rules.placeholder.text";
  return undefined;
}

// ── Rules as files: export, import, copy ──────────────────────────────────

/** A rule as exported (`PortableRule` on the server): no id or version. */
type PortableRule = {
  name: string;
  enabled: boolean;
  trigger: Rule["trigger"];
  scope: Rule["scope"];
  conditions: Conditions;
  actions: Action[];
};

export function portable(
  rule: Pick<Rule, "name" | "enabled" | "scope" | "conditions" | "actions">,
): PortableRule {
  return {
    name: rule.name,
    enabled: rule.enabled,
    trigger: "new_entry",
    scope: rule.scope,
    conditions: rule.conditions,
    actions: rule.actions,
  };
}

/**
 * The rules in a pasted or opened file: one rule or a list of them (as
 * exported by Lumen, legacy builds included). `undefined` when it isn't
 * JSON of that shape; the server checks each rule.
 */
export function parseRulesFile(text: string): unknown[] | undefined {
  let data: unknown;
  try {
    data = JSON.parse(text);
  } catch {
    return undefined;
  }
  const isObject = (x: unknown) => typeof x === "object" && x !== null && !Array.isArray(x);
  if (Array.isArray(data)) return data.length > 0 ? data : undefined;
  if (isObject(data)) {
    const rules = (data as { rules?: unknown }).rules;
    if (Array.isArray(rules)) return rules.length > 0 ? rules : undefined;
    return [data];
  }
  return undefined;
}
