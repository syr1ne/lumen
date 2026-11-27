// Editing rule conditions: an OR of AND groups. Shared by rules and smart
// folders. The server validates (regexes, numbers) and answers 422 with
// the reason.

import { For, Index, Show } from "solid-js";
import type { Condition, Conditions } from "../../api/client";
import { Icon } from "../../components/Icon";
import { type Key, t } from "../../i18n";

const FIELDS: { id: Condition["field"]; label: Key }[] = [
  { id: "entry_title", label: "rules.field.entry_title" },
  { id: "entry_content", label: "rules.field.entry_content" },
  { id: "entry_author", label: "rules.field.entry_author" },
  { id: "entry_url", label: "rules.field.entry_url" },
  { id: "entry_category", label: "rules.field.entry_category" },
  { id: "feed_title", label: "rules.field.feed_title" },
  { id: "feed_url", label: "rules.field.feed_url" },
  { id: "site_url", label: "rules.field.site_url" },
  { id: "folder", label: "rules.field.folder" },
  { id: "view", label: "rules.field.view" },
  { id: "status", label: "rules.field.status" },
  { id: "media_count", label: "rules.field.media_count" },
  { id: "attachment_duration", label: "rules.field.attachment_duration" },
];

const OPS: { id: Condition["op"]; label: Key }[] = [
  { id: "contains", label: "rules.op.contains" },
  { id: "not_contains", label: "rules.op.not_contains" },
  { id: "eq", label: "rules.op.eq" },
  { id: "not_eq", label: "rules.op.not_eq" },
  { id: "regex", label: "rules.op.regex" },
  { id: "gt", label: "rules.op.gt" },
  { id: "lt", label: "rules.op.lt" },
];

const blank = (): Condition => ({ field: "entry_title", op: "contains", value: "" });

/** Groups of conditions, normalised so there is always one group to edit. */
export function groupsOf(c: Conditions | undefined): Condition[][] {
  const any = c?.any ?? [];
  return any.length > 0 ? any.map((g) => g.map((x) => ({ ...x }))) : [[blank()]];
}

/** Drops empty rows and groups before saving. */
export function cleanConditions(groups: Condition[][]): Conditions {
  return {
    any: groups.map((g) => g.filter((c) => (c.value ?? "").trim() !== "")).filter((g) => g.length > 0),
  };
}

// Rows are keyed by position (<Index>): every edit replaces the arrays, and
// keying by object would rebuild the input being typed in.
export function ConditionEditor(props: { groups: Condition[][]; onChange: (groups: Condition[][]) => void }) {
  const update = (gi: number, ci: number, patch: Partial<Condition>) =>
    props.onChange(
      props.groups.map((g, i) => (i === gi ? g.map((c, j) => (j === ci ? { ...c, ...patch } : c)) : g)),
    );
  const removeRow = (gi: number, ci: number) =>
    props.onChange(
      props.groups.map((g, i) => (i === gi ? g.filter((_, j) => j !== ci) : g)).filter((g) => g.length > 0),
    );
  return (
    <div class="conditions">
      <Index each={props.groups}>
        {(group, gi) => (
          <fieldset class="condition-group">
            <legend>{gi === 0 ? t("rules.when_all") : t("rules.or_when_all")}</legend>
            <Index each={group()}>
              {(c, ci) => (
                <div class="condition-row">
                  <select
                    aria-label={t("rules.field")}
                    value={c().field}
                    onChange={(e) => update(gi, ci, { field: e.currentTarget.value as Condition["field"] })}
                  >
                    <For each={FIELDS}>{(f) => <option value={f.id}>{t(f.label)}</option>}</For>
                  </select>
                  <select
                    aria-label={t("rules.operator")}
                    value={c().op}
                    onChange={(e) => update(gi, ci, { op: e.currentTarget.value as Condition["op"] })}
                  >
                    <For each={OPS}>{(o) => <option value={o.id}>{t(o.label)}</option>}</For>
                  </select>
                  <input
                    aria-label={t("rules.value")}
                    value={c().value ?? ""}
                    maxLength={500}
                    onInput={(e) => update(gi, ci, { value: e.currentTarget.value })}
                  />
                  <button
                    type="button"
                    class="icon-button small"
                    aria-label={t("rules.remove_condition")}
                    onClick={() => removeRow(gi, ci)}
                  >
                    <Icon name="x" size={14} />
                  </button>
                </div>
              )}
            </Index>
            <button
              type="button"
              class="button small"
              onClick={() => props.onChange(props.groups.map((g, i) => (i === gi ? [...g, blank()] : g)))}
            >
              {t("rules.add_condition")}
            </button>
          </fieldset>
        )}
      </Index>
      <Show when={props.groups.length < 10}>
        <button
          type="button"
          class="button small"
          onClick={() => props.onChange([...props.groups, [blank()]])}
        >
          {t("rules.add_group")}
        </button>
      </Show>
      <p class="muted small">{t("rules.conditions_hint")}</p>
    </div>
  );
}
