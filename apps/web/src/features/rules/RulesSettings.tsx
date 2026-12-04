// Settings › Rules: what happens to new entries automatically. The list of
// rules with what each does, the editor, and rules as files: import (a file
// or the clipboard, each rule checked and reported) and export.

import { createQuery, useQueryClient } from "@tanstack/solid-query";
import { createSignal, For, Match, Show, Switch } from "solid-js";
import { api, type Rule, unwrap } from "../../api/client";
import { fetchRules, keys } from "../../api/queries";
import { FormStatus, useFormStatus } from "../../components/FormStatus";
import { Icon } from "../../components/Icon";
import { toast } from "../../components/Toasts";
import { t } from "../../i18n";
import { saveBlob } from "../../lib/save";
import { FormActions } from "../settings/forms";
import { parseRulesFile } from "./conditions";
import { RuleEditor } from "./RuleEditor";

type ImportReport = { rules: unknown[]; errors: { index: number; name?: string | null; message: string }[] };

/** "3 actions · new entries", "Off · 1 action · new entries". */
function ruleSummary(rule: Pick<Rule, "enabled" | "actions">): string {
  const what = t("rules.summary", { n: rule.actions.length });
  return rule.enabled ? what : t("rules.summary_off", { summary: what });
}

function RuleRow(props: { rule: Rule; onEdit: () => void }) {
  return (
    <li class="device-row rule-row" classList={{ off: !props.rule.enabled }}>
      <span class="device-icon" aria-hidden="true">
        <Icon name={props.rule.enabled ? "spark" : "circle"} size={18} />
      </span>
      <div class="device-text">
        <strong>{props.rule.name}</strong>
        <small>{ruleSummary(props.rule)}</small>
      </div>
      <button
        type="button"
        class="cell"
        aria-label={t("rules.edit_named", { name: props.rule.name })}
        onClick={() => props.onEdit()}
      >
        <Icon name="edit" size={16} /> {t("action.edit")}
      </button>
    </li>
  );
}

function RulesSettings() {
  const qc = useQueryClient();
  const rules = createQuery(() => ({ queryKey: keys.rules, queryFn: fetchRules }));
  const [editing, setEditing] = createSignal<Rule | "new">();
  const [report, setReport] = createSignal<ImportReport>();
  const status = useFormStatus();

  const send = async (list: unknown[], skipInvalid: boolean) => {
    const r = await unwrap(
      api.POST("/api/v1/rules/import", {
        body: { rules: list as Record<string, never>[], skip_invalid: skipInvalid },
      }),
    );
    await qc.invalidateQueries({ queryKey: keys.rules });
    if (r.created.length > 0) toast({ title: t("rules.imported", { n: r.created.length }) });
    // Once the valid rules are in (skipInvalid), the server still lists the
    // invalid ones; offering "Import the valid rules" again would import
    // them a second time.
    if (r.errors.length > 0 && !skipInvalid) {
      setReport({ rules: list, errors: r.errors });
    } else {
      setReport(undefined);
      status.succeed(t("rules.imported", { n: r.created.length }));
    }
  };
  const importText = async (text: string) => {
    setReport(undefined);
    const list = parseRulesFile(text);
    if (!list) {
      status.fail(t("rules.import_not_rules"));
      return;
    }
    await status.run(() => send(list, false), "");
  };
  const fromFile = async (input: HTMLInputElement) => {
    const file = input.files?.[0];
    input.value = "";
    if (!file) return;
    try {
      await importText(await file.text());
    } catch {
      status.fail(t("rules.import_unreadable"));
    }
  };
  const fromClipboard = async () => {
    let text: string;
    try {
      text = await navigator.clipboard.readText();
    } catch {
      status.fail(t("rules.paste_failed"));
      return;
    }
    await importText(text);
  };
  const exportAll = async () => {
    await status.run(async () => {
      const list = await unwrap(api.GET("/api/v1/rules/export"));
      await saveBlob(
        new Blob([`${JSON.stringify(list, null, 2)}\n`], { type: "application/json" }),
        "lumen-rules.json",
      );
    }, t("rules.exported"));
  };
  const valid = () => {
    const r = report();
    return r ? r.rules.length - r.errors.length : 0;
  };

  return (
    <div class="settings-grid rules-settings">
      <Switch>
        <Match when={editing()}>
          {(current) => (
            <section class="settings-section" aria-labelledby="rule-editor-h">
              <h2 id="rule-editor-h">{current() === "new" ? t("rules.new") : (current() as Rule).name}</h2>
              <RuleEditor
                {...(current() !== "new" && { rule: current() as Rule })}
                onDone={() => setEditing(undefined)}
              />
            </section>
          )}
        </Match>
        <Match when={true}>
          <section class="settings-section" aria-labelledby="rules-h">
            <h2 id="rules-h">
              {t("rules.title")}
              <span class="count">{rules.data?.length ?? 0}</span>
            </h2>
            <p class="section-hint">{t("rules.hint")}</p>
            <Show
              when={(rules.data?.length ?? 0) > 0}
              fallback={
                <Show when={rules.data}>
                  <p class="section-hint">{t("rules.none")}</p>
                </Show>
              }
            >
              <ul class="device-list" data-testid="rule-list">
                <For each={rules.data}>{(r) => <RuleRow rule={r} onEdit={() => setEditing(r)} />}</For>
              </ul>
            </Show>
            <FormActions>
              <button type="button" class="cell primary" onClick={() => setEditing("new")}>
                <Icon name="plus" size={16} /> {t("rules.new")}
              </button>
            </FormActions>
          </section>
          <section class="settings-section" aria-labelledby="rules-files-h">
            <h2 id="rules-files-h">{t("rules.files")}</h2>
            <p class="section-hint">{t("rules.files_hint")}</p>
            <Show when={report()}>
              {(r) => (
                <div class="import-report" role="alert">
                  <p>{t("rules.import_problems", { n: r().errors.length, total: r().rules.length })}</p>
                  <ul>
                    <For each={r().errors}>
                      {(e) => (
                        <li>
                          <strong>{e.name || t("rules.import_rule_n", { n: e.index + 1 })}</strong>
                          <small>{e.message}</small>
                        </li>
                      )}
                    </For>
                  </ul>
                  <Show when={valid() > 0}>
                    <div class="cells">
                      <button
                        type="button"
                        class="cell primary"
                        onClick={() => void status.run(() => send(r().rules, true), "")}
                      >
                        {t("rules.import_valid", { n: valid() })}
                      </button>
                      <button type="button" class="cell" onClick={() => setReport(undefined)}>
                        {t("action.cancel")}
                      </button>
                    </div>
                  </Show>
                </div>
              )}
            </Show>
            <FormStatus ok={status.ok() || undefined} error={status.error()} />
            <FormActions>
              <label class="cell file-button">
                <Icon name="download" size={16} /> {t("rules.import_file")}
                <input
                  type="file"
                  accept=".json,application/json"
                  onChange={(e) => void fromFile(e.currentTarget)}
                />
              </label>
              <button type="button" class="cell" onClick={() => void fromClipboard()}>
                <Icon name="copy" size={16} /> {t("rules.import_paste")}
              </button>
              <button
                type="button"
                class="cell"
                disabled={(rules.data?.length ?? 0) === 0}
                onClick={() => void exportAll()}
              >
                <Icon name="share" size={16} /> {t("rules.export")}
              </button>
            </FormActions>
          </section>
        </Match>
      </Switch>
    </div>
  );
}

export default RulesSettings;
