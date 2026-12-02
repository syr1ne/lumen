// One rule, being edited: name, scope, conditions with a live "matches N of
// the last M entries" preview, actions and rewrites. Unsaved changes are
// confirmed before they're dropped (Cancel, Esc, leaving the page), "run on
// existing" asks first and waits for a save, and an edit made on another
// device offers "load the latest" or "save mine anyway".

import { useBeforeLeave } from "@solidjs/router";
import { useQueryClient } from "@tanstack/solid-query";
import { createEffect, createMemo, createSignal, For, Index, on, onCleanup, Show } from "solid-js";
import {
  type Action,
  ApiError,
  api,
  type Condition,
  type Rule,
  type RuleScope,
  type Schemas,
  unwrap,
} from "../../api/client";
import { keys, refreshReading, useLibrary } from "../../api/queries";
import { confirmAction } from "../../components/Confirm";
import { FormStatus } from "../../components/FormStatus";
import { Icon } from "../../components/Icon";
import { toast } from "../../components/Toasts";
import { type Key, t } from "../../i18n";
import { errorText } from "../../lib/errors";
import { permission, requestPermission } from "../../lib/notify";
import { composing } from "../../lib/shortcuts";
import { folderChoices } from "../library/tree";
import { SwitchRow } from "../settings/controls";
import { FieldCell, FormActions } from "../settings/forms";
import { ConditionEditor } from "./ConditionEditor";
import { cleanConditions, groupsOf, portable, rewriteIsFilled, rowProblem } from "./conditions";

type Simple = Exclude<Action["type"], "rewrite">;
type Rewrite = Extract<Action, { type: "rewrite" }>;

/** What a rule can do besides rewriting, with what each means. */
const SIMPLE: { id: Simple; label: Key; hint?: Key }[] = [
  { id: "mark_read", label: "rules.action.mark_read" },
  { id: "star", label: "rules.action.star" },
  { id: "read_later", label: "rules.action.read_later" },
  { id: "hide", label: "rules.action.hide" },
  { id: "notify", label: "rules.action.notify" },
  { id: "full_text", label: "rules.action.full_text", hint: "rules.action.full_text_hint" },
  { id: "open_website", label: "rules.action.open_website", hint: "rules.action.open_website_hint" },
];
/** The actions "run on existing entries" applies. */
const STATE: Simple[] = ["mark_read", "star", "read_later", "hide"];

interface Draft {
  name: string;
  enabled: boolean;
  scope: RuleScope;
  groups: Condition[][];
  simple: Simple[];
  rewrites: Rewrite[];
}

function draftOf(rule?: Rule): Draft {
  const actions = rule?.actions ?? [];
  return {
    name: rule?.name ?? "",
    enabled: rule?.enabled ?? true,
    scope: rule?.scope ?? { kind: "all" },
    groups: groupsOf(rule?.conditions),
    // A new rule starts as "mark as read", as most rules do.
    simple: rule
      ? actions.filter((a): a is Extract<Action, { type: Simple }> => a.type !== "rewrite").map((a) => a.type)
      : ["mark_read"],
    rewrites: actions.filter((a): a is Rewrite => a.type === "rewrite").map((a) => ({ ...a })),
  };
}

function actionsOf(d: Draft): Action[] {
  return [
    ...SIMPLE.filter((a) => d.simple.includes(a.id)).map((a) => ({ type: a.id }) as Action),
    ...d.rewrites.filter(rewriteIsFilled),
  ];
}

/** The draft as it would be saved: comparing two says whether anything changed. */
function saved(d: Draft) {
  return JSON.stringify({
    name: d.name.trim(),
    enabled: d.enabled,
    scope: d.scope,
    conditions: cleanConditions(d.groups),
    actions: actionsOf(d),
  });
}

function ScopePicker(props: { scope: RuleScope; onChange: (s: RuleScope) => void }) {
  const library = useLibrary();
  const value = () => (props.scope.kind === "all" ? "all" : `${props.scope.kind}:${props.scope.id}`);
  return (
    <FieldCell label={t("rules.scope")}>
      <select
        value={value()}
        onChange={(e) => {
          const [kind, id] = e.currentTarget.value.split(":");
          props.onChange(kind === "folder" || kind === "feed" ? { kind, id: Number(id) } : { kind: "all" });
        }}
      >
        <option value="all">{t("rules.scope_all")}</option>
        <optgroup label={t("nav.folder")}>
          <For each={folderChoices(library.data)}>
            {(f) => (
              <option value={`folder:${f.id}`} selected={value() === `folder:${f.id}`}>
                {f.label}
              </option>
            )}
          </For>
        </optgroup>
        <optgroup label={t("nav.feed")}>
          <For each={library.data?.subscriptions ?? []}>
            {(s) => (
              <option value={`feed:${s.feed_id}`} selected={value() === `feed:${s.feed_id}`}>
                {s.title}
              </option>
            )}
          </For>
        </optgroup>
      </select>
    </FieldCell>
  );
}

type PreviewState =
  | { kind: "idle" }
  | { kind: "busy" }
  | { kind: "done"; result: Schemas["RulePreviewResult"] }
  | { kind: "error"; message: string }
  | { kind: "paused" };

/** How long typing must pause before the preview asks the server. */
const PREVIEW_DELAY = 500;

/**
 * "Matches N of the last M entries", kept up to date while the scope and
 * conditions change (debounced; a late answer for older input is dropped).
 */
function usePreview(input: () => string) {
  const [state, setState] = createSignal<PreviewState>({ kind: "idle" });
  let seq = 0;
  let timer: ReturnType<typeof setTimeout> | undefined;
  createEffect(
    on(input, (body) => {
      clearTimeout(timer);
      const mine = ++seq;
      setState((s) => (s.kind === "done" ? s : { kind: "busy" }));
      timer = setTimeout(async () => {
        try {
          const result = await unwrap(api.POST("/api/v1/rules/preview", { body: JSON.parse(body) }));
          if (mine === seq) setState({ kind: "done", result });
        } catch (err) {
          if (mine !== seq) return;
          setState(
            err instanceof ApiError && err.status === 429
              ? { kind: "paused" }
              : { kind: "error", message: errorText(err) },
          );
        }
      }, PREVIEW_DELAY);
    }),
  );
  onCleanup(() => clearTimeout(timer));
  return state;
}

function PreviewLine(props: { state: PreviewState }) {
  return (
    <div class="rule-preview" aria-live="polite" data-testid="rule-preview">
      <Show when={props.state.kind === "done" && props.state}>
        {(s) => {
          const r = () => (s() as Extract<PreviewState, { kind: "done" }>).result;
          return (
            <>
              <p>
                <Icon name="search" size={14} />{" "}
                {r().checked === 0
                  ? t("rules.preview_none")
                  : t("rules.preview", { matched: r().matched, checked: r().checked })}
              </p>
              <Show when={r().samples.length > 0}>
                <ul class="rule-samples">
                  <For each={r().samples}>
                    {(x) => (
                      <li>
                        <span>{x.title || t("entry.untitled")}</span>
                        <small>{x.feed_title}</small>
                      </li>
                    )}
                  </For>
                </ul>
              </Show>
            </>
          );
        }}
      </Show>
      <Show when={props.state.kind === "busy"}>
        <p class="muted">{t("rules.preview_busy")}</p>
      </Show>
      <Show when={props.state.kind === "paused"}>
        <p class="muted">{t("rules.preview_paused")}</p>
      </Show>
      <Show when={props.state.kind === "error" && props.state}>
        {(s) => <p class="form-error">{(s() as Extract<PreviewState, { kind: "error" }>).message}</p>}
      </Show>
    </div>
  );
}

export function RuleEditor(props: { rule?: Rule; onDone: () => void }) {
  const qc = useQueryClient();
  // The rule as last loaded or saved: what "unsaved changes" compares with.
  const [base, setBase] = createSignal<Rule | undefined>(props.rule);
  const [draft, setDraft] = createSignal<Draft>(draftOf(props.rule));
  const [error, setError] = createSignal<string>();
  const [conflict, setConflict] = createSignal(false);
  const [busy, setBusy] = createSignal(false);
  const patch = (p: Partial<Draft>) => setDraft({ ...draft(), ...p });
  const dirty = createMemo(() => saved(draft()) !== saved(draftOf(base())));
  const toggle = (id: Simple, on: boolean) =>
    patch({ simple: on ? [...draft().simple, id] : draft().simple.filter((x) => x !== id) });

  const previewInput = createMemo(() =>
    JSON.stringify({ scope: draft().scope, conditions: cleanConditions(draft().groups) }),
  );
  const preview = usePreview(previewInput);
  const previewError = () => {
    const s = preview();
    return s.kind === "error" ? s.message : undefined;
  };

  /** Leaves the editor, asking first when there are unsaved changes. */
  const leave = async () => {
    if (dirty() && !(await confirmAction(t("rules.discard_confirm"), t("rules.discard")))) return;
    props.onDone();
  };
  // Leaving the page (another tab, the reader) asks too.
  useBeforeLeave((e) => {
    if (!dirty() || e.defaultPrevented) return;
    e.preventDefault();
    void confirmAction(t("rules.discard_confirm"), t("rules.discard")).then((yes) => yes && e.retry(true));
  });

  const save = async (force = false) => {
    const d = draft();
    const actions = actionsOf(d);
    if (actions.length === 0) {
      setError(t("rules.need_action"));
      return;
    }
    if (d.groups.flat().some((c) => rowProblem(c))) {
      setError(t("rules.fix_conditions"));
      return;
    }
    const current = base();
    const body = {
      name: d.name,
      enabled: d.enabled,
      scope: d.scope,
      conditions: cleanConditions(d.groups),
      actions,
      ...(current && !force && { updated_at: current.updated_at }),
    };
    setBusy(true);
    setError(undefined);
    try {
      const rule = current
        ? await unwrap(api.PUT("/api/v1/rules/{id}", { params: { path: { id: current.id } }, body }))
        : await unwrap(api.POST("/api/v1/rules", { body }));
      setConflict(false);
      setBase(rule);
      setDraft(draftOf(rule));
      await qc.invalidateQueries({ queryKey: keys.rules });
      toast({ title: t("rules.saved", { name: rule.name }) });
      props.onDone();
    } catch (err) {
      if (err instanceof ApiError && err.status === 409) setConflict(true);
      else setError(errorText(err));
    } finally {
      setBusy(false);
    }
  };

  const loadLatest = async () => {
    const id = base()?.id;
    if (id === undefined) return;
    try {
      const rule = await unwrap(api.GET("/api/v1/rules/{id}", { params: { path: { id } } }));
      setBase(rule);
      setDraft(draftOf(rule));
      setConflict(false);
      setError(undefined);
    } catch (err) {
      setError(errorText(err));
    }
  };

  const canRun = () => base() !== undefined && draft().simple.some((a) => STATE.includes(a));
  const run = async () => {
    const id = base()?.id;
    if (id === undefined || dirty()) return;
    if (!(await confirmAction(t("rules.run_confirm"), t("rules.run")))) return;
    setBusy(true);
    try {
      const r = await unwrap(api.POST("/api/v1/rules/{id}/run", { params: { path: { id } } }));
      toast({ title: t("rules.ran", { matched: r.matched, checked: r.checked }) });
      await refreshReading(qc);
    } catch (err) {
      setError(errorText(err));
    } finally {
      setBusy(false);
    }
  };

  const remove = async () => {
    const current = base();
    if (!current) {
      await leave();
      return;
    }
    if (!(await confirmAction(t("rules.delete_confirm", { name: current.name }), t("action.delete")))) return;
    try {
      await unwrap(api.DELETE("/api/v1/rules/{id}", { params: { path: { id: current.id } } }));
    } catch (err) {
      setError(errorText(err));
      return;
    }
    setBase(undefined);
    setDraft(draftOf());
    await qc.invalidateQueries({ queryKey: keys.rules });
    toast({ title: t("rules.deleted", { name: current.name }) });
    props.onDone();
  };

  const copy = async () => {
    const d = draft();
    const json = JSON.stringify(
      portable({
        name: d.name,
        enabled: d.enabled,
        scope: d.scope,
        conditions: cleanConditions(d.groups),
        actions: actionsOf(d),
      }),
      null,
      2,
    );
    try {
      await navigator.clipboard.writeText(json);
      toast({ title: t("rules.copied") });
    } catch (err) {
      setError(errorText(err));
    }
  };

  const setRewrite = (i: number, p: Partial<Rewrite>) =>
    patch({ rewrites: draft().rewrites.map((x, j) => (j === i ? { ...x, ...p } : x)) });

  return (
    <form
      class="form-cells rule-editor"
      aria-label={base() ? t("rules.edit_named", { name: base()?.name ?? "" }) : t("rules.new")}
      onSubmit={(e) => {
        e.preventDefault();
        void save();
      }}
      onKeyDown={(e) => {
        // Esc leaves the editor (after asking about unsaved changes); an
        // open <select> keeps its own Esc.
        if (e.key === "Escape" && !composing(e) && !(e.target instanceof HTMLSelectElement)) {
          e.preventDefault();
          void leave();
        }
      }}
    >
      <FieldCell label={t("rules.name")}>
        <input
          value={draft().name}
          required
          maxLength={200}
          autocomplete="off"
          onInput={(e) => patch({ name: e.currentTarget.value })}
        />
      </FieldCell>
      <SwitchRow
        label={t("rules.enabled")}
        hint={t("rules.enabled_hint")}
        checked={draft().enabled}
        onChange={(enabled) => patch({ enabled })}
      />
      <ScopePicker scope={draft().scope} onChange={(scope) => patch({ scope })} />
      <div class="rule-block">
        <ConditionEditor
          groups={draft().groups}
          onChange={(groups) => patch({ groups })}
          serverError={previewError()}
        />
        <PreviewLine state={preview()} />
      </div>
      <fieldset class="rule-actions">
        <legend class="label">{t("rules.then")}</legend>
        <For each={SIMPLE}>
          {(a) => (
            <label class="action-cell">
              <input
                type="checkbox"
                checked={draft().simple.includes(a.id)}
                onChange={(e) => toggle(a.id, e.currentTarget.checked)}
              />
              <span>
                {t(a.label)}
                <Show when={a.hint}>{(h) => <small>{t(h())}</small>}</Show>
              </span>
            </label>
          )}
        </For>
        <Show when={draft().simple.includes("notify") && permission() === "default"}>
          <div class="notify-rule-hint" role="status">
            <small>{t("notify.rule_hint")}</small>
            <button type="button" class="cell" onClick={() => void requestPermission()}>
              {t("notify.allow")}
            </button>
          </div>
        </Show>
      </fieldset>
      <fieldset class="rule-rewrites">
        <legend class="label">{t("rules.rewrites")}</legend>
        <Index each={draft().rewrites}>
          {(r, i) => (
            <div class="rewrite-row">
              <select
                aria-label={t("rules.rewrite_target")}
                value={r().target ?? "all"}
                onChange={(e) =>
                  setRewrite(i, { target: e.currentTarget.value as NonNullable<Rewrite["target"]> })
                }
              >
                <option value="all">{t("rules.target_all")}</option>
                <option value="title">{t("rules.field.entry_title")}</option>
                <option value="content">{t("rules.field.entry_content")}</option>
              </select>
              <input
                aria-label={t("rules.rewrite_from")}
                placeholder={r().regex ? t("rules.placeholder.regex") : t("rules.rewrite_from")}
                spellcheck={r().regex ? false : undefined}
                value={r().from}
                maxLength={1000}
                onInput={(e) => setRewrite(i, { from: e.currentTarget.value })}
              />
              <input
                aria-label={t("rules.rewrite_to")}
                placeholder={t("rules.rewrite_to_placeholder")}
                value={r().to ?? ""}
                maxLength={1000}
                onInput={(e) => setRewrite(i, { to: e.currentTarget.value })}
              />
              <label class="check rewrite-regex">
                <input
                  type="checkbox"
                  checked={r().regex ?? false}
                  onChange={(e) => setRewrite(i, { regex: e.currentTarget.checked })}
                />
                {t("rules.regex_short")}
              </label>
              <button
                type="button"
                class="icon-button"
                aria-label={t("rules.remove_rewrite")}
                onClick={() => patch({ rewrites: draft().rewrites.filter((_, j) => j !== i) })}
              >
                <Icon name="x" size={16} />
              </button>
            </div>
          )}
        </Index>
        <button
          type="button"
          class="cell condition-add"
          onClick={() =>
            patch({
              rewrites: [
                ...draft().rewrites,
                { type: "rewrite", from: "", to: "", regex: false, target: "all" },
              ],
            })
          }
        >
          <Icon name="plus" size={14} /> {t("rules.add_rewrite")}
        </button>
        <p class="field-hint conditions-hint">{t("rules.rewrites_hint")}</p>
      </fieldset>
      <Show when={conflict()}>
        <div class="rule-conflict" role="alert">
          <p>{t("rules.stale")}</p>
          <div class="cells">
            <button type="button" class="cell" onClick={() => void loadLatest()}>
              {t("rules.load_latest")}
            </button>
            <button type="button" class="cell danger" onClick={() => void save(true)}>
              {t("rules.save_anyway")}
            </button>
          </div>
        </div>
      </Show>
      <FormStatus error={error()} />
      <FormActions>
        <button class="cell primary" type="submit" disabled={busy() || !dirty()}>
          <Icon name="check" size={16} /> {t("action.save")}
        </button>
        <Show when={base()}>
          <button
            type="button"
            class="cell"
            disabled={busy() || dirty() || !canRun()}
            title={dirty() ? t("rules.run_save_first") : t("rules.run_hint")}
            onClick={() => void run()}
          >
            <Icon name="checks" size={16} /> {t("rules.run")}
          </button>
        </Show>
        <button type="button" class="cell" title={t("rules.copy_hint")} onClick={() => void copy()}>
          <Icon name="copy" size={16} /> {t("rules.copy")}
        </button>
        <button type="button" class="cell danger" onClick={() => void remove()}>
          <Icon name="trash" size={16} /> {base() ? t("action.delete") : t("rules.discard")}
        </button>
        <button type="button" class="cell" onClick={() => void leave()}>
          {t("action.cancel")}
        </button>
      </FormActions>
    </form>
  );
}
