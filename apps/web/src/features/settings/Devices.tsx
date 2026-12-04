// Settings → Devices: signed-in browsers and apps (named from their user
// agent), and API tokens for scripts and other readers. A token is shown
// once, when it is made.

import { createQuery, useQueryClient } from "@tanstack/solid-query";
import { createSignal, For, Show } from "solid-js";
import { ApiError, api, type Schemas, unwrap } from "../../api/client";
import { keys } from "../../api/queries";
import { confirmAction } from "../../components/Confirm";
import { FormStatus, useFormStatus } from "../../components/FormStatus";
import { focusAfterRemoval } from "../../components/focus";
import { Icon, type IconName } from "../../components/Icon";
import { toast, toastError } from "../../components/Toasts";
import { dateTime, relativeTime, t } from "../../i18n";
import { deviceLabel, parseUserAgent } from "../../lib/devices";
import { FieldCell, FormActions, OnceSecret } from "./forms";

type SessionView = Schemas["SessionView"];

function icon(s: SessionView): IconName {
  if (s.kind === "token") return "key";
  const os = parseUserAgent(s.user_agent).os;
  return os === "iOS" || os === "Android" ? "phone" : "monitor";
}

function SessionRow(props: { session: SessionView; onRevoke: (s: SessionView) => void }) {
  const s = () => props.session;
  return (
    <li class="device-row" data-testid="device-row">
      <span class="device-icon" aria-hidden="true">
        <Icon name={icon(s())} size={18} />
      </span>
      <div class="device-text">
        <strong>
          {deviceLabel(s())}
          <Show when={s().current}>
            <span class="badge">{t("settings.this_device")}</span>
          </Show>
        </strong>
        <small>
          {t("devices.signed_in", { when: dateTime(s().created_at) })} ·{" "}
          {t("settings.last_used", { when: relativeTime(s().last_used_at) })}
        </small>
      </div>
      <Show when={!s().current}>
        <button
          type="button"
          class="cell danger"
          onClick={(e) => {
            focusAfterRemoval(e.currentTarget, "li");
            props.onRevoke(s());
          }}
        >
          {s().kind === "token" ? t("devices.revoke") : t("settings.sign_out_device")}
        </button>
      </Show>
    </li>
  );
}

function NewToken(props: { onCreated: () => void }) {
  const status = useFormStatus();
  const [token, setToken] = createSignal<string>();
  return (
    <Show
      when={token()}
      fallback={
        <form
          class="form-cells"
          onSubmit={(e) => {
            e.preventDefault();
            const form = e.currentTarget;
            const data = new FormData(form);
            void status.run(async () => {
              try {
                const created = await unwrap(
                  api.POST("/api/v1/account/tokens", {
                    body: { name: String(data.get("name")), password: String(data.get("password")) },
                  }),
                );
                setToken(created.token);
                form.reset();
                props.onCreated();
              } catch (err) {
                throw err instanceof ApiError && err.code === "bad_credentials"
                  ? new ApiError(422, "wrong_password", "")
                  : err;
              }
            }, t("devices.token_created"));
          }}
        >
          <FieldCell label={t("devices.token_name")} hint={t("devices.token_name_hint")}>
            <input name="name" maxLength={100} required autocomplete="off" />
          </FieldCell>
          <FieldCell label={t("settings.current_password")}>
            <input name="password" type="password" autocomplete="current-password" required />
          </FieldCell>
          <FormStatus ok={status.ok()} error={status.error()} />
          <FormActions>
            <button class="cell primary" type="submit">
              <Icon name="plus" size={16} /> {t("devices.token_create")}
            </button>
          </FormActions>
        </form>
      }
    >
      {(value) => (
        <OnceSecret label={t("devices.token_once")} value={value()} onDone={() => setToken(undefined)} />
      )}
    </Show>
  );
}

export function Devices() {
  const qc = useQueryClient();
  const sessions = createQuery(() => ({
    queryKey: keys.sessions,
    queryFn: () => unwrap(api.GET("/api/v1/account/sessions")),
  }));
  const signedIn = () => (sessions.data ?? []).filter((s) => s.kind !== "token");
  const tokens = () => (sessions.data ?? []).filter((s) => s.kind === "token");
  const revoke = async (s: SessionView) => {
    const token = s.kind === "token";
    if (token && !(await confirmAction(t("devices.revoke_confirm", { name: s.name }), t("devices.revoke"))))
      return;
    try {
      await unwrap(api.DELETE("/api/v1/account/sessions/{id}", { params: { path: { id: s.id } } }));
      toast({ title: token ? t("devices.revoked") : t("settings.signed_out_device") });
    } catch (e) {
      toastError(e);
    }
    await qc.invalidateQueries({ queryKey: keys.sessions });
  };
  return (
    <div class="settings-grid">
      <section class="settings-section" aria-labelledby="devices-h">
        <h2 id="devices-h">
          {t("settings.devices")}
          <span class="count">{signedIn().length}</span>
        </h2>
        <p class="section-hint">{t("settings.devices_hint")}</p>
        <ul class="device-list">
          <For each={signedIn()}>{(s) => <SessionRow session={s} onRevoke={(x) => void revoke(x)} />}</For>
        </ul>
      </section>
      <section class="settings-section" aria-labelledby="tokens-h">
        <h2 id="tokens-h">
          {t("devices.tokens")}
          <span class="count">{tokens().length}</span>
        </h2>
        <p class="section-hint">{t("devices.tokens_hint")}</p>
        <Show when={tokens().length > 0}>
          <ul class="device-list" data-testid="token-list">
            <For each={tokens()}>{(s) => <SessionRow session={s} onRevoke={(x) => void revoke(x)} />}</For>
          </ul>
        </Show>
        <NewToken onCreated={() => void qc.invalidateQueries({ queryKey: keys.sessions })} />
      </section>
    </div>
  );
}
