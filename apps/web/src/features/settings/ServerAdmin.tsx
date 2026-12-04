// Settings → Server (admins): who can sign up, invites, and the server's
// fetching and storage settings (`ServerFetch`). Loaded only when opened.

import { createQuery, useQueryClient } from "@tanstack/solid-query";
import { createSignal, For, Show } from "solid-js";
import { api, type Invite, type ServerSettings, unwrap } from "../../api/client";
import { keys } from "../../api/queries";
import { confirmAction } from "../../components/Confirm";
import { FormStatus, useFormStatus } from "../../components/FormStatus";
import { focusAfterRemoval } from "../../components/focus";
import { Icon } from "../../components/Icon";
import { toast, toastError } from "../../components/Toasts";
import { dateTime, t } from "../../i18n";
import { Choice } from "./controls";
import { FieldCell, FormActions, OnceSecret } from "./forms";
import { ServerFetch } from "./ServerFetch";

type Who = ServerSettings["registration"];

function Signups() {
  const qc = useQueryClient();
  const settings = createQuery(() => ({
    queryKey: keys.serverSettings,
    queryFn: () => unwrap(api.GET("/api/v1/admin/settings")),
  }));
  const status = useFormStatus();
  const save = (body: ServerSettings) =>
    status.run(async () => {
      await unwrap(api.PUT("/api/v1/admin/settings", { body }));
      // Exactly: the fetching settings ([admin, settings, fetch]) didn't change.
      await qc.invalidateQueries({ queryKey: keys.serverSettings, exact: true });
      await qc.invalidateQueries({ queryKey: keys.meta });
    }, t("status.saved"));
  return (
    <section class="settings-section" aria-labelledby="registration-h">
      <h2 id="registration-h">{t("server.accounts")}</h2>
      <Show when={settings.data}>
        {(s) => (
          <>
            <Choice<Who>
              label={t("settings.registration")}
              value={s().registration}
              onChange={(registration) => void save({ ...s(), registration })}
              options={[
                { value: "open", label: t("settings.registration_open") },
                { value: "invite_only", label: t("settings.registration_invite") },
                { value: "closed", label: t("settings.registration_closed") },
              ]}
            />
            <form
              class="form-cells"
              onSubmit={(e) => {
                e.preventDefault();
                const cap = Number(new FormData(e.currentTarget).get("cap"));
                void save({ ...s(), max_feeds_per_user: cap });
              }}
            >
              <FieldCell label={t("settings.feed_cap")} hint={t("settings.feed_cap_hint")}>
                <input name="cap" type="number" min="0" max="1000000" value={s().max_feeds_per_user} />
              </FieldCell>
              <FormStatus ok={status.ok()} error={status.error()} />
              <FormActions>
                <button class="cell primary" type="submit">
                  {t("action.save")}
                </button>
              </FormActions>
            </form>
          </>
        )}
      </Show>
    </section>
  );
}

function Invites() {
  const qc = useQueryClient();
  const invites = createQuery(() => ({
    queryKey: keys.invites,
    queryFn: () => unwrap(api.GET("/api/v1/admin/invites")),
  }));
  const status = useFormStatus();
  const [newCode, setNewCode] = createSignal<string>();
  const inviteState = (i: Invite) =>
    i.used_at
      ? t("settings.invite_used")
      : i.expires_at && new Date(i.expires_at) < new Date()
        ? t("settings.invite_expired")
        : t("settings.invite_open");
  const remove = async (i: Invite) => {
    if (!i.used_at && !(await confirmAction(t("server.invite_delete_confirm"), t("action.delete")))) return;
    try {
      await unwrap(api.DELETE("/api/v1/admin/invites/{id}", { params: { path: { id: i.id } } }));
      toast({ title: t("settings.invite_deleted") });
    } catch (e) {
      toastError(e);
    }
    await qc.invalidateQueries({ queryKey: keys.invites });
  };
  return (
    <section class="settings-section" aria-labelledby="invites-h">
      <h2 id="invites-h">
        {t("settings.invites")}
        <span class="count">{invites.data?.length ?? 0}</span>
      </h2>
      <p class="section-hint">{t("server.invites_hint")}</p>
      <Show when={newCode()}>
        {(code) => (
          <OnceSecret
            label={t("settings.invite_code_once")}
            value={code()}
            onDone={() => setNewCode(undefined)}
          />
        )}
      </Show>
      <form
        class="form-cells"
        onSubmit={(e) => {
          e.preventDefault();
          const form = e.currentTarget;
          const note = String(new FormData(form).get("note") ?? "");
          void status.run(async () => {
            const created = await unwrap(
              api.POST("/api/v1/admin/invites", { body: { note, expires_in_days: 14 } }),
            );
            setNewCode(created.code);
            form.reset();
            await qc.invalidateQueries({ queryKey: keys.invites });
          }, t("settings.invite_created"));
        }}
      >
        <FieldCell label={t("server.invite_note")}>
          <input name="note" placeholder={t("settings.invite_note")} maxLength={200} />
        </FieldCell>
        <FormStatus ok={status.ok()} error={status.error()} />
        <FormActions>
          <button class="cell primary" type="submit">
            <Icon name="plus" size={16} /> {t("settings.invite_create")}
          </button>
        </FormActions>
      </form>
      <Show when={(invites.data?.length ?? 0) > 0}>
        <ul class="device-list">
          <For each={invites.data}>
            {(i) => (
              <li class="device-row">
                <span class="device-icon" aria-hidden="true">
                  <Icon name="key" size={18} />
                </span>
                <div class="device-text">
                  <strong>{i.note || t("settings.invite_untitled")}</strong>
                  <small>
                    {inviteState(i)} · {dateTime(i.created_at)}
                  </small>
                </div>
                <button
                  type="button"
                  class="cell danger"
                  onClick={(e) => {
                    focusAfterRemoval(e.currentTarget, "li");
                    void remove(i);
                  }}
                >
                  {t("action.delete")}
                </button>
              </li>
            )}
          </For>
        </ul>
      </Show>
    </section>
  );
}

export default function ServerAdmin() {
  return (
    <div class="settings-grid">
      <Signups />
      <Invites />
      <ServerFetch />
    </div>
  );
}
