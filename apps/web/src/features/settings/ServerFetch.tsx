// Settings → Server, fetching and storage: refresh intervals, outbound
// requests, RSSHub (with fallbacks), retention and the image cache. Each
// section saves on its own and applies at once; "Use the default" goes back
// to the server's environment. RSSHub keys are never shown: an empty key
// field keeps the saved key for the same address.

import { createQuery, useQueryClient } from "@tanstack/solid-query";
import { createEffect, createMemo, createSignal, For, type JSX, on, Show } from "solid-js";
import { api, type Schemas, unwrap } from "../../api/client";
import { keys } from "../../api/queries";
import { confirmAction } from "../../components/Confirm";
import { FormStatus, useFormStatus } from "../../components/FormStatus";
import { Icon } from "../../components/Icon";
import { toast, toastError } from "../../components/Toasts";
import { t } from "../../i18n";
import { FieldCell, FormActions, megabytes } from "./forms";

type View = Schemas["FetchSettingsView"];
type Update = Schemas["FetchSettingsUpdate"];
type Section = Schemas["FetchSection"];

const fetchKey = ["admin", "settings", "fetch"] as const;

const minutes = (secs: number) => Math.round(secs / 60);

function useSave() {
  const qc = useQueryClient();
  return async (body: Update) => {
    const view = await unwrap(api.PUT("/api/v1/admin/settings/fetch", { body }));
    qc.setQueryData(fetchKey, view);
    // RSSHub on or off shows in the server's features.
    await qc.invalidateQueries({ queryKey: keys.meta });
    return view;
  };
}

/** A form's status line, then Save and (when changed here) Use the default. */
function SaveOrReset(props: {
  status: ReturnType<typeof useFormStatus>;
  customized: boolean;
  onReset: () => Promise<unknown>;
  actions?: JSX.Element;
}) {
  return (
    <>
      <FormStatus ok={props.status.ok()} error={props.status.error()} />
      <FormActions>
        <button class="cell primary" type="submit">
          {t("action.save")}
        </button>
        <Show when={props.customized}>
          <button
            type="button"
            class="cell"
            onClick={() => void props.status.run(props.onReset, t("server.reset_done"))}
          >
            {t("server.use_default")}
          </button>
        </Show>
        {props.actions}
      </FormActions>
    </>
  );
}

/** A section's form: its fields, then Save and (when changed here) Use the default. */
function SectionForm(props: {
  id: string;
  title: string;
  hint: string;
  section: Section;
  view: View;
  build: (data: FormData) => Update;
  children: JSX.Element;
  actions?: JSX.Element;
}) {
  const save = useSave();
  const status = useFormStatus();
  const customized = () => props.view.customized.includes(props.section);
  return (
    <section class="settings-section" aria-labelledby={props.id}>
      <h2 id={props.id}>
        {props.title}
        <span class="section-value">{customized() ? t("server.customized") : t("server.from_env")}</span>
      </h2>
      <p class="section-hint">{props.hint}</p>
      <form
        class="form-cells"
        onSubmit={(e) => {
          e.preventDefault();
          const data = new FormData(e.currentTarget);
          void status.run(() => save(props.build(data)), t("server.applied"));
        }}
      >
        {props.children}
        <SaveOrReset
          status={status}
          customized={customized()}
          onReset={() => save({ reset: [props.section] })}
          actions={props.actions}
        />
      </form>
    </section>
  );
}

const num = (data: FormData, name: string) => Number(data.get(name) ?? 0);

function Refresh(props: { view: View }) {
  const d = () => props.view.defaults.refresh;
  return (
    <SectionForm
      id="refresh-h"
      title={t("server.refresh")}
      hint={t("server.refresh_hint")}
      section="refresh"
      view={props.view}
      build={(data) => ({
        refresh: {
          min_secs: num(data, "min") * 60,
          default_secs: num(data, "default") * 60,
          max_secs: num(data, "max") * 60,
        },
      })}
    >
      <div class="field-row">
        <FieldCell
          label={t("server.refresh_min")}
          hint={t("server.default_value", { value: minutes(d().min_secs) })}
        >
          <input
            name="min"
            type="number"
            min="1"
            max="10080"
            required
            value={minutes(props.view.refresh.min_secs)}
          />
        </FieldCell>
        <FieldCell
          label={t("server.refresh_default")}
          hint={t("server.default_value", { value: minutes(d().default_secs) })}
        >
          <input
            name="default"
            type="number"
            min="1"
            max="10080"
            required
            value={minutes(props.view.refresh.default_secs)}
          />
        </FieldCell>
        <FieldCell
          label={t("server.refresh_max")}
          hint={t("server.default_value", { value: minutes(d().max_secs) })}
        >
          <input
            name="max"
            type="number"
            min="1"
            max="10080"
            required
            value={minutes(props.view.refresh.max_secs)}
          />
        </FieldCell>
      </div>
    </SectionForm>
  );
}

interface InstanceRow {
  url: string;
  hasKey: boolean;
  key: string;
  clearKey: boolean;
}

/** The key to send: typed, cleared (""), or nothing (keep). */
const keyToSend = (r: InstanceRow): string | undefined => (r.key ? r.key : r.clearKey ? "" : undefined);

function KeyField(props: { row: InstanceRow; onChange: (r: InstanceRow) => void; label: string }) {
  return (
    <div class="key-field">
      <input
        type="password"
        // "off" doesn't stop a browser filling in the saved sign-in password
        // here (it would then be sent to RSSHub as the key).
        autocomplete="new-password"
        aria-label={props.label}
        placeholder={
          props.row.hasKey && !props.row.clearKey ? t("server.key_saved") : t("server.key_placeholder")
        }
        value={props.row.key}
        onInput={(e) => props.onChange({ ...props.row, key: e.currentTarget.value })}
      />
      <Show when={props.row.hasKey && !props.row.clearKey && !props.row.key}>
        <button type="button" class="cell" onClick={() => props.onChange({ ...props.row, clearKey: true })}>
          {t("server.key_clear")}
        </button>
      </Show>
    </div>
  );
}

function Rsshub(props: { view: View }) {
  const save = useSave();
  const status = useFormStatus();
  const fromView = (v: View) => ({
    primary: { url: v.rsshub.url ?? "", hasKey: v.rsshub.has_key, key: "", clearKey: false },
    fallbacks: v.rsshub.fallbacks.map((f) => ({ url: f.url, hasKey: f.has_key, key: "", clearKey: false })),
  });
  const [primary, setPrimary] = createSignal<InstanceRow>(fromView(props.view).primary);
  const [fallbacks, setFallbacks] = createSignal<InstanceRow[]>(fromView(props.view).fallbacks);
  // Back to the saved instances when they change (this form saved, or
  // another admin did), not when another section saves: that would wipe
  // what is being typed here.
  const saved = createMemo(() => JSON.stringify(props.view.rsshub));
  const reset = (v: View) => {
    const rows = fromView(v);
    setPrimary(rows.primary);
    setFallbacks(rows.fallbacks);
  };
  createEffect(on(saved, () => reset(props.view), { defer: true }));
  const customized = () => props.view.customized.includes("rsshub");
  const env = () => props.view.defaults.rsshub.url;
  const setFallback = (i: number, r: InstanceRow) =>
    setFallbacks((all) => all.map((x, j) => (j === i ? r : x)));
  return (
    <section class="settings-section" aria-labelledby="rsshub-h">
      <h2 id="rsshub-h">
        {t("server.rsshub")}
        <span class="section-value">{customized() ? t("server.customized") : t("server.from_env")}</span>
      </h2>
      <p class="section-hint">{t("server.rsshub_hint")}</p>
      <form
        class="form-cells"
        onSubmit={(e) => {
          e.preventDefault();
          const p = primary();
          const body: Update = {
            rsshub: {
              url: p.url.trim() || null,
              ...(keyToSend(p) !== undefined ? { key: keyToSend(p) ?? null } : {}),
              fallbacks: fallbacks()
                .filter((f) => f.url.trim())
                .map((f) => ({
                  url: f.url.trim(),
                  ...(keyToSend(f) !== undefined ? { key: keyToSend(f) ?? null } : {}),
                })),
            },
          };
          void status.run(async () => reset(await save(body)), t("server.applied"));
        }}
      >
        <FieldCell
          label={t("server.rsshub_url")}
          hint={env() ? t("server.default_value", { value: env() ?? "" }) : t("server.rsshub_off_hint")}
        >
          <input
            type="url"
            placeholder="https://rsshub.example.com"
            value={primary().url}
            onInput={(e) => setPrimary({ ...primary(), url: e.currentTarget.value })}
          />
        </FieldCell>
        <div class="field-cell">
          <span class="label">{t("server.rsshub_key")}</span>
          <KeyField row={primary()} onChange={setPrimary} label={t("server.rsshub_key")} />
        </div>
        <div class="field-cell">
          <span class="label">{t("server.fallbacks")}</span>
          <small class="field-hint">{t("server.fallbacks_hint")}</small>
          <ol class="fallback-list">
            <For each={fallbacks()}>
              {(f, i) => (
                <li class="fallback-row">
                  <span class="count">{i() + 1}</span>
                  <input
                    type="url"
                    placeholder="https://rsshub.example.org"
                    aria-label={t("server.fallback_url", { n: i() + 1 })}
                    value={f.url}
                    onInput={(e) => setFallback(i(), { ...f, url: e.currentTarget.value })}
                  />
                  <KeyField
                    row={f}
                    onChange={(r) => setFallback(i(), r)}
                    label={t("server.fallback_key", { n: i() + 1 })}
                  />
                  <button
                    type="button"
                    class="icon-button small"
                    aria-label={t("server.fallback_remove", { n: i() + 1 })}
                    onClick={() => setFallbacks((all) => all.filter((_, j) => j !== i()))}
                  >
                    <Icon name="x" size={14} />
                  </button>
                </li>
              )}
            </For>
          </ol>
          <Show when={fallbacks().length < 10}>
            <button
              type="button"
              class="cell add-fallback"
              onClick={() =>
                setFallbacks((all) => [...all, { url: "", hasKey: false, key: "", clearKey: false }])
              }
            >
              <Icon name="plus" size={14} /> {t("server.fallback_add")}
            </button>
          </Show>
        </div>
        <SaveOrReset status={status} customized={customized()} onReset={() => save({ reset: ["rsshub"] })} />
      </form>
    </section>
  );
}

function Outbound(props: { view: View }) {
  const d = () => props.view.defaults.outbound;
  return (
    <SectionForm
      id="outbound-h"
      title={t("server.outbound")}
      hint={t("server.outbound_hint")}
      section="outbound"
      view={props.view}
      build={(data) => ({
        outbound: {
          user_agent: String(data.get("ua") ?? "").trim() || null,
          timeout_secs: num(data, "timeout"),
        },
      })}
    >
      <FieldCell
        label={t("server.user_agent")}
        hint={
          d().user_agent
            ? t("server.default_value", { value: d().user_agent ?? "" })
            : t("server.user_agent_hint")
        }
      >
        <input
          name="ua"
          maxLength={300}
          placeholder={t("server.user_agent_placeholder")}
          value={props.view.outbound.user_agent ?? ""}
        />
      </FieldCell>
      <FieldCell label={t("server.timeout")} hint={t("server.default_value", { value: d().timeout_secs })}>
        <input
          name="timeout"
          type="number"
          min="5"
          max="300"
          required
          value={props.view.outbound.timeout_secs}
        />
      </FieldCell>
      <div class="field-cell readonly">
        <span class="label">{t("server.env_only")}</span>
        <dl class="env-facts">
          <dt>{t("server.proxy")}</dt>
          <dd>{props.view.proxy ?? t("server.none")}</dd>
          <dt>{t("server.workers")}</dt>
          <dd>{props.view.fetch_workers}</dd>
          <dt>{t("server.per_host")}</dt>
          <dd>{props.view.fetch_per_host}</dd>
        </dl>
        <small class="field-hint">{t("server.env_only_hint")}</small>
      </div>
    </SectionForm>
  );
}

function Storage(props: { view: View }) {
  return (
    <SectionForm
      id="retention-h"
      title={t("server.retention")}
      hint={t("server.retention_hint")}
      section="retention"
      view={props.view}
      build={(data) => ({ retention: { days: num(data, "days") } })}
    >
      <FieldCell
        label={t("server.retention_days")}
        hint={t("server.default_value", { value: props.view.defaults.retention.days })}
      >
        <input name="days" type="number" min="0" max="36500" required value={props.view.retention.days} />
      </FieldCell>
    </SectionForm>
  );
}

function ImageCache(props: { view: View }) {
  const qc = useQueryClient();
  const empty = async () => {
    if (!(await confirmAction(t("server.cache_empty_confirm"), t("server.cache_empty")))) return;
    try {
      const r = await unwrap(api.POST("/api/v1/admin/image-cache/clear"));
      toast({ title: t("server.cache_emptied", { mb: megabytes(r.freed_bytes) }) });
    } catch (e) {
      toastError(e);
    }
    await qc.invalidateQueries({ queryKey: fetchKey });
  };
  return (
    <SectionForm
      id="cache-h"
      title={t("server.image_cache")}
      hint={t("server.image_cache_hint")}
      section="image_cache"
      view={props.view}
      build={(data) => ({ image_cache: { max_mb: num(data, "mb") } })}
      actions={
        <button
          type="button"
          class="cell"
          disabled={props.view.image_cache_used_bytes === 0}
          onClick={() => void empty()}
        >
          <Icon name="trash" size={16} /> {t("server.cache_empty")}
        </button>
      }
    >
      <FieldCell
        label={t("server.image_cache_size")}
        hint={t("server.cache_used", { mb: megabytes(props.view.image_cache_used_bytes) })}
      >
        <input name="mb" type="number" min="0" max="1000000" required value={props.view.image_cache.max_mb} />
      </FieldCell>
    </SectionForm>
  );
}

export function ServerFetch() {
  const settings = createQuery(() => ({
    queryKey: fetchKey,
    queryFn: () => unwrap(api.GET("/api/v1/admin/settings/fetch")),
  }));
  return (
    <Show when={settings.data}>
      {(v) => (
        <>
          <Refresh view={v()} />
          <Rsshub view={v()} />
          <Outbound view={v()} />
          <Storage view={v()} />
          <ImageCache view={v()} />
        </>
      )}
    </Show>
  );
}
