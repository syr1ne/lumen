// Settings › Rules: what happens to new entries automatically.

import { createQuery, useQueryClient } from "@tanstack/solid-query";
import { createSignal, For, Match, Show, Switch } from "solid-js";
import {
  type Action,
  ApiError,
  api,
  type Condition,
  type Rule,
  type RuleScope,
  unwrap,
} from "../../api/client";
import { fetchRules, keys, refreshReading } from "../../api/queries";
import { t } from "../../i18n";
import { errorText } from "../../lib/errors";
import { useLibrary } from "../layout/state";
import { buildTree, flattenFolders } from "../library/tree";
import { ConditionEditor, cleanConditions, groupsOf } from "./ConditionEditor";

type Simple = "mark_read" | "star" | "read_later" | "hide" | "notify";
const SIMPLE: {
  id: Simple;
  label:
    | "rules.action.mark_read"
    | "rules.action.star"
    | "rules.action.read_later"
    | "rules.action.hide"
    | "rules.action.notify";
}[] = [
  { id: "mark_read", label: "rules.action.mark_read" },
  { id: "star", label: "rules.action.star" },
  { id: "read_later", label: "rules.action.read_later" },
  { id: "hide", label: "rules.action.hide" },
  { id: "notify", label: "rules.action.notify" },
];

type Rewrite = Extract<Action, { from: string }>;

interface Draft {
  id?: number;
  updatedAt?: string;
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
    ...(rule && { id: rule.id, updatedAt: rule.updated_at }),
    name: rule?.name ?? "",
    enabled: rule?.enabled ?? true,
    scope: rule?.scope ?? { kind: "all" },
    groups: groupsOf(rule?.conditions),
    simple: actions
      .filter((a): a is Extract<Action, { type: Simple }> => a.type !== "rewrite")
      .map((a) => a.type),
    rewrites: actions.filter((a): a is Rewrite => a.type === "rewrite").map((a) => ({ ...a })),
  };
}

function ScopePicker(props: { scope: RuleScope; onChange: (s: RuleScope) => void }) {
  const library = useLibrary();
  const value = () => (props.scope.kind === "all" ? "all" : `${props.scope.kind}:${props.scope.id}`);
  return (
    <label>
      {t("rules.scope")}
      <select
        value={value()}
        onChange={(e) => {
          const [kind, id] = e.currentTarget.value.split(":");
          props.onChange(kind === "folder" || kind === "feed" ? { kind, id: Number(id) } : { kind: "all" });
        }}
      >
        <option value="all">{t("rules.scope_all")}</option>
        <optgroup label={t("nav.folder")}>
          <For each={library.data ? flattenFolders(buildTree(library.data)) : []}>
            {(f) => (
              <option value={`folder:${f.folder.id}`}>{`${"  ".repeat(f.depth)}${f.folder.name}`}</option>
            )}
          </For>
        </optgroup>
        <optgroup label={t("nav.feed")}>
          <For each={library.data?.subscriptions ?? []}>
            {(s) => <option value={`feed:${s.feed_id}`}>{s.title}</option>}
          </For>
        </optgroup>
      </select>
    </label>
  );
}

function RuleEditor(props: { rule?: Rule; onDone: () => void }) {
  const qc = useQueryClient();
  const [draft, setDraft] = createSignal<Draft>(draftOf(props.rule));
  const [error, setError] = createSignal<string>();
  const [note, setNote] = createSignal<string>();
  const patch = (p: Partial<Draft>) => setDraft({ ...draft(), ...p });
  const toggle = (id: Simple, on: boolean) =>
    patch({ simple: on ? [...draft().simple, id] : draft().simple.filter((x) => x !== id) });
  const save = async (e: SubmitEvent) => {
    e.preventDefault();
    const d = draft();
    const actions: Action[] = [
      ...d.simple.map((type) => ({ type }) as Action),
      ...d.rewrites.filter((r) => r.from.trim() !== ""),
    ];
    if (actions.length === 0) {
      setError(t("rules.need_action"));
      return;
    }
    const body = {
      name: d.name,
      enabled: d.enabled,
      scope: d.scope,
      conditions: cleanConditions(d.groups),
      actions,
      ...(d.updatedAt && { updated_at: d.updatedAt }),
    };
    try {
      if (d.id === undefined) await unwrap(api.POST("/api/v1/rules", { body }));
      else await unwrap(api.PUT("/api/v1/rules/{id}", { params: { path: { id: d.id } }, body }));
      await qc.invalidateQueries({ queryKey: keys.rules });
      props.onDone();
    } catch (err) {
      setError(err instanceof ApiError && err.status === 409 ? t("rules.stale") : errorText(err));
    }
  };
  const run = async () => {
    const id = draft().id;
    if (id === undefined) return;
    try {
      const r = await unwrap(api.POST("/api/v1/rules/{id}/run", { params: { path: { id } } }));
      setNote(t("rules.ran", { matched: r.matched, checked: r.checked }));
      await refreshReading(qc);
    } catch (err) {
      setError(errorText(err));
    }
  };
  return (
    <form class="stack rule-editor" onSubmit={save}>
      <label>
        {t("rules.name")}
        <input
          value={draft().name}
          required
          maxLength={100}
          onInput={(e) => patch({ name: e.currentTarget.value })}
        />
      </label>
      <label class="check">
        <input
          type="checkbox"
          checked={draft().enabled}
          onChange={(e) => patch({ enabled: e.currentTarget.checked })}
        />
        {t("rules.enabled")}
      </label>
      <ScopePicker scope={draft().scope} onChange={(scope) => patch({ scope })} />
      <ConditionEditor groups={draft().groups} onChange={(groups) => patch({ groups })} />
      <fieldset class="choices">
        <legend>{t("rules.then")}</legend>
        <For each={SIMPLE}>
          {(a) => (
            <label class="check">
              <input
                type="checkbox"
                checked={draft().simple.includes(a.id)}
                onChange={(e) => toggle(a.id, e.currentTarget.checked)}
              />
              {t(a.label)}
            </label>
          )}
        </For>
      </fieldset>
      <fieldset class="stack">
        <legend>{t("rules.rewrites")}</legend>
        <For each={draft().rewrites}>
          {(r, i) => {
            const set = (p: Partial<Rewrite>) =>
              patch({ rewrites: draft().rewrites.map((x, j) => (j === i() ? { ...x, ...p } : x)) });
            return (
              <div class="condition-row">
                <select
                  aria-label={t("rules.rewrite_target")}
                  value={r.target ?? "all"}
                  onChange={(e) => set({ target: e.currentTarget.value as NonNullable<Rewrite["target"]> })}
                >
                  <option value="all">{t("rules.target_all")}</option>
                  <option value="title">{t("rules.field.entry_title")}</option>
                  <option value="content">{t("rules.field.entry_content")}</option>
                </select>
                <input
                  aria-label={t("rules.rewrite_from")}
                  placeholder={t("rules.rewrite_from")}
                  value={r.from}
                  onInput={(e) => set({ from: e.currentTarget.value })}
                />
                <input
                  aria-label={t("rules.rewrite_to")}
                  placeholder={t("rules.rewrite_to")}
                  value={r.to ?? ""}
                  onInput={(e) => set({ to: e.currentTarget.value })}
                />
                <label class="check small">
                  <input
                    type="checkbox"
                    checked={r.regex ?? false}
                    onChange={(e) => set({ regex: e.currentTarget.checked })}
                  />
                  {t("rules.op.regex")}
                </label>
              </div>
            );
          }}
        </For>
        <button
          type="button"
          class="button small"
          onClick={() =>
            patch({
              rewrites: [
                ...draft().rewrites,
                { type: "rewrite", from: "", to: "", regex: false, target: "all" },
              ],
            })
          }
        >
          {t("rules.add_rewrite")}
        </button>
        <p class="muted small">{t("rules.rewrites_hint")}</p>
      </fieldset>
      <Show when={error()}>
        <p class="form-error" role="alert">
          {error()}
        </p>
      </Show>
      <Show when={note()}>
        <p class="form-ok" role="status">
          {note()}
        </p>
      </Show>
      <div class="row">
        <button class="button primary" type="submit">
          {t("action.save")}
        </button>
        <Show when={draft().id !== undefined}>
          <button type="button" class="button" onClick={() => void run()} title={t("rules.run_hint")}>
            {t("rules.run")}
          </button>
          <button
            type="button"
            class="button danger"
            onClick={async () => {
              const id = draft().id;
              if (id === undefined || !confirm(t("rules.delete_confirm", { name: draft().name }))) return;
              await unwrap(api.DELETE("/api/v1/rules/{id}", { params: { path: { id } } })).catch((err) =>
                setError(errorText(err)),
              );
              await qc.invalidateQueries({ queryKey: keys.rules });
              props.onDone();
            }}
          >
            {t("action.delete")}
          </button>
        </Show>
        <button type="button" class="button" onClick={() => props.onDone()}>
          {t("action.cancel")}
        </button>
      </div>
    </form>
  );
}

export function RulesSettings() {
  const rules = createQuery(() => ({ queryKey: keys.rules, queryFn: fetchRules }));
  const [editing, setEditing] = createSignal<Rule | "new">();
  return (
    <section class="settings-section stack">
      <h2>{t("rules.title")}</h2>
      <p class="muted">{t("rules.hint")}</p>
      <Switch>
        <Match when={editing() === "new"}>
          <RuleEditor onDone={() => setEditing(undefined)} />
        </Match>
        <Match when={editing()}>
          {(r) => <RuleEditor rule={r() as Rule} onDone={() => setEditing(undefined)} />}
        </Match>
        <Match when={true}>
          <ul class="list">
            <For each={rules.data}>
              {(r) => (
                <li class="list-row">
                  <div>
                    <strong classList={{ muted: !r.enabled }}>{r.name}</strong>
                    <small class="muted">{r.enabled ? t("rules.on") : t("rules.off")}</small>
                  </div>
                  <button type="button" class="button small" onClick={() => setEditing(r)}>
                    {t("action.edit")}
                  </button>
                </li>
              )}
            </For>
          </ul>
          <Show when={rules.data?.length === 0}>
            <p class="muted">{t("rules.none")}</p>
          </Show>
          <button type="button" class="button primary" onClick={() => setEditing("new")}>
            {t("rules.new")}
          </button>
        </Match>
      </Switch>
    </section>
  );
}
