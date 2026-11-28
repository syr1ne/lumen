// Editing rule conditions: an OR of AND groups. Each field offers only its
// own operators and the right input:
// lists for views and statuses, numbers for counts and lengths, and
// suggestions from your library for folders and feeds. The server checks
// again (patterns with Rust's regex engine) and its reason is shown next to
// the row it is about.

import { createMemo, createUniqueId, For, Index, Show } from "solid-js";
import type { Condition, Library } from "../../api/client";
import { useLibrary } from "../../api/queries";
import { Icon } from "../../components/Icon";
import { t } from "../../i18n";
import { CATEGORY_KEYS } from "../layout/categories";
import {
  blankCondition,
  FIELDS,
  type Field,
  fieldInfo,
  KIND_OPS,
  kindOf,
  OP_LABELS,
  type Op,
  placeholderFor,
  regexErrorFor,
  rowProblem,
  STATUS_VALUES,
  type Suggest,
  VIEW_VALUES,
  withField,
} from "./conditions";

/** Most "or" groups the editor offers (the server allows 20). */
const MAX_GROUPS = 10;

function suggestions(library: Library | undefined, kind: Suggest): string[] {
  if (!library) return [];
  const all =
    kind === "folders"
      ? library.folders.map((f) => f.name)
      : library.subscriptions.map((s) =>
          kind === "feed_titles" ? s.title : kind === "feed_urls" ? s.url : (s.site_url ?? ""),
        );
  return [...new Set(all.filter((x) => x.trim() !== ""))].sort((a, b) => a.localeCompare(b));
}

function ValueInput(props: {
  condition: Condition;
  list?: string | undefined;
  invalid: boolean;
  describedBy?: string | undefined;
  onChange: (value: string) => void;
}) {
  const c = () => props.condition;
  const kind = () => kindOf(c().field);
  return (
    <Show
      when={kind() === "view" || kind() === "status"}
      fallback={
        <input
          class="condition-value"
          aria-label={t("rules.value")}
          aria-invalid={props.invalid}
          aria-describedby={props.describedBy}
          // Numbers in a text field: a number field reads "10s" or "1,5" back
          // as empty, so the row was dropped as blank (and a rule left with no
          // condition applies to every entry) instead of being flagged.
          type="text"
          inputMode={kind() === "number" ? "decimal" : undefined}
          list={kind() === "text" ? props.list : undefined}
          placeholder={placeholderFor(c()) ? t(placeholderFor(c()) as never) : undefined}
          spellcheck={c().op === "regex" ? false : undefined}
          value={c().value ?? ""}
          maxLength={1000}
          onInput={(e) => props.onChange(e.currentTarget.value)}
        />
      }
    >
      <select
        class="condition-value"
        aria-label={t("rules.value")}
        value={c().value ?? ""}
        onChange={(e) => props.onChange(e.currentTarget.value)}
      >
        <Show
          when={kind() === "view"}
          fallback={
            <For each={STATUS_VALUES}>
              {(s) => (
                <option value={s.id} selected={s.id === c().value}>
                  {t(s.label)}
                </option>
              )}
            </For>
          }
        >
          <For each={VIEW_VALUES}>
            {(v, i) => (
              <option value={v} selected={v === c().value}>
                {t(CATEGORY_KEYS[i()] ?? "category.articles")}
              </option>
            )}
          </For>
        </Show>
      </select>
    </Show>
  );
}

// Rows are keyed by position (<Index>): every edit replaces the arrays, and
// keying by object would rebuild the input being typed in (it would lose
// focus after each key). The comparison and value controls are made afresh
// when the kind of field changes: swapping a select's options in place can
// leave it showing a choice other than its value. Options also carry
// `selected`, for the same reason.
export function ConditionEditor(props: {
  groups: Condition[][];
  onChange: (groups: Condition[][]) => void;
  /** The server's reason the conditions don't work, if any. */
  serverError?: string | undefined;
}) {
  const library = useLibrary();
  const ids = {
    folders: createUniqueId(),
    feed_titles: createUniqueId(),
    feed_urls: createUniqueId(),
    site_urls: createUniqueId(),
  } satisfies Record<Suggest, string>;
  const lists = createMemo(() => ({
    folders: suggestions(library.data, "folders"),
    feed_titles: suggestions(library.data, "feed_titles"),
    feed_urls: suggestions(library.data, "feed_urls"),
    site_urls: suggestions(library.data, "site_urls"),
  }));
  const replace = (gi: number, ci: number, next: Condition) =>
    props.onChange(props.groups.map((g, i) => (i === gi ? g.map((c, j) => (j === ci ? next : c)) : g)));
  const removeRow = (gi: number, ci: number) => {
    const next = props.groups
      .map((g, i) => (i === gi ? g.filter((_, j) => j !== ci) : g))
      .filter((g) => g.length > 0);
    props.onChange(next.length > 0 ? next : [[blankCondition()]]);
  };
  return (
    <div class="conditions">
      <For each={Object.keys(ids) as Suggest[]}>
        {(kind) => (
          <datalist id={ids[kind]}>
            <For each={lists()[kind]}>{(v) => <option value={v} />}</For>
          </datalist>
        )}
      </For>
      <Index each={props.groups}>
        {(group, gi) => (
          <fieldset class="condition-group">
            <legend class="label">{gi === 0 ? t("rules.when_all") : t("rules.or_when_all")}</legend>
            <Index each={group()}>
              {(c, ci) => {
                const problemId = createUniqueId();
                const local = () => rowProblem(c());
                const fromServer = () => regexErrorFor(c(), props.serverError);
                const suggest = () => fieldInfo(c().field).suggest;
                return (
                  <div class="condition-row" classList={{ invalid: !!local() || fromServer() }}>
                    <select
                      aria-label={t("rules.field")}
                      value={c().field}
                      onChange={(e) => replace(gi, ci, withField(c(), e.currentTarget.value as Field))}
                    >
                      <For each={FIELDS}>
                        {(f) => (
                          <option value={f.id} selected={f.id === c().field}>
                            {t(f.label)}
                          </option>
                        )}
                      </For>
                    </select>
                    {/* Made afresh when the kind of field changes (see above). */}
                    <Show when={kindOf(c().field)} keyed>
                      {(kind) => (
                        <select
                          aria-label={t("rules.operator")}
                          value={c().op}
                          disabled={KIND_OPS[kind].length === 1}
                          onChange={(e) => replace(gi, ci, { ...c(), op: e.currentTarget.value as Op })}
                        >
                          <For each={KIND_OPS[kind]}>
                            {(o) => (
                              <option value={o} selected={o === c().op}>
                                {t(OP_LABELS[o])}
                              </option>
                            )}
                          </For>
                        </select>
                      )}
                    </Show>
                    <Show when={kindOf(c().field)} keyed>
                      <ValueInput
                        condition={c()}
                        list={suggest() ? ids[suggest() as Suggest] : undefined}
                        invalid={!!local() || fromServer()}
                        describedBy={local() || fromServer() ? problemId : undefined}
                        onChange={(value) => replace(gi, ci, { ...c(), value })}
                      />
                    </Show>
                    <button
                      type="button"
                      class="icon-button"
                      aria-label={t("rules.remove_condition")}
                      onClick={() => removeRow(gi, ci)}
                    >
                      <Icon name="x" size={16} />
                    </button>
                    <Show when={local() || (fromServer() && props.serverError)}>
                      {(why) => (
                        <p class="condition-problem" id={problemId} role="alert">
                          {local() ? t(why() as never) : why()}
                        </p>
                      )}
                    </Show>
                  </div>
                );
              }}
            </Index>
            <button
              type="button"
              class="cell condition-add"
              onClick={() =>
                props.onChange(props.groups.map((g, i) => (i === gi ? [...g, blankCondition()] : g)))
              }
            >
              <Icon name="plus" size={14} /> {t("rules.add_condition")}
            </button>
          </fieldset>
        )}
      </Index>
      <Show when={props.groups.length < MAX_GROUPS}>
        <button
          type="button"
          class="cell condition-add"
          onClick={() => props.onChange([...props.groups, [blankCondition()]])}
        >
          <Icon name="plus" size={14} /> {t("rules.add_group")}
        </button>
      </Show>
      <p class="field-hint conditions-hint">{t("rules.conditions_hint")}</p>
    </div>
  );
}
