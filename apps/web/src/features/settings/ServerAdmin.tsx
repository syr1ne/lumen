import { createQuery, useQueryClient } from "@tanstack/solid-query";
import { createSignal, For, Show } from "solid-js";
import { api, type Invite, type ServerSettings, unwrap } from "../../api/client";
import { keys } from "../../api/queries";
import { FormStatus, useFormStatus } from "../../components/FormStatus";
import { dateTime, t } from "../../i18n";

export function ServerAdmin() {
  const qc = useQueryClient();
  const settings = createQuery(() => ({
    queryKey: keys.serverSettings,
    queryFn: () => unwrap(api.GET("/api/v1/admin/settings")),
  }));
  const invites = createQuery(() => ({
    queryKey: keys.invites,
    queryFn: () => unwrap(api.GET("/api/v1/admin/invites")),
  }));
  const status = useFormStatus();
  const inviteStatus = useFormStatus();
  const [newCode, setNewCode] = createSignal<string>();
  const inviteState = (i: Invite) =>
    i.used_at
      ? t("settings.invite_used")
      : i.expires_at && new Date(i.expires_at) < new Date()
        ? t("settings.invite_expired")
        : t("settings.invite_open");
  return (
    <>
      <section class="settings-section">
        <h2>{t("settings.registration")}</h2>
        <Show when={settings.data}>
          {(s) => (
            <form
              class="stack"
              onSubmit={(e) => {
                e.preventDefault();
                const form = new FormData(e.currentTarget);
                const body: ServerSettings = {
                  registration: String(form.get("registration")) as ServerSettings["registration"],
                  max_feeds_per_user: Number(form.get("cap")),
                };
                void status.run(async () => {
                  await unwrap(api.PUT("/api/v1/admin/settings", { body }));
                  await qc.invalidateQueries({ queryKey: keys.serverSettings });
                  await qc.invalidateQueries({ queryKey: keys.meta });
                }, t("status.saved"));
              }}
            >
              <label>
                {t("settings.registration")}
                <select name="registration">
                  <option value="open" selected={s().registration === "open"}>
                    {t("settings.registration_open")}
                  </option>
                  <option value="invite_only" selected={s().registration === "invite_only"}>
                    {t("settings.registration_invite")}
                  </option>
                  <option value="closed" selected={s().registration === "closed"}>
                    {t("settings.registration_closed")}
                  </option>
                </select>
              </label>
              <div class="field">
                <label>
                  {t("settings.feed_cap")}
                  <input
                    name="cap"
                    type="number"
                    min="0"
                    max="1000000"
                    value={s().max_feeds_per_user}
                    aria-describedby="feed-cap-hint"
                  />
                </label>
                <small class="muted" id="feed-cap-hint">
                  {t("settings.feed_cap_hint")}
                </small>
              </div>
              <FormStatus ok={status.ok()} error={status.error()} />
              <button class="button primary" type="submit">
                {t("action.save")}
              </button>
            </form>
          )}
        </Show>
      </section>
      <section class="settings-section">
        <h2>{t("settings.invites")}</h2>
        <form
          class="row"
          onSubmit={(e) => {
            e.preventDefault();
            const form = e.currentTarget;
            const note = String(new FormData(form).get("note") ?? "");
            void inviteStatus.run(async () => {
              const created = await unwrap(
                api.POST("/api/v1/admin/invites", { body: { note, expires_in_days: 14 } }),
              );
              setNewCode(created.code);
              form.reset();
              await qc.invalidateQueries({ queryKey: keys.invites });
            }, t("settings.invite_created"));
          }}
        >
          <input name="note" placeholder={t("settings.invite_note")} maxLength={200} />
          <button class="button" type="submit">
            {t("settings.invite_create")}
          </button>
        </form>
        <Show when={newCode()}>
          <p class="code-box">
            {t("settings.invite_code_once")} <code>{newCode()}</code>
          </p>
        </Show>
        <FormStatus ok={inviteStatus.ok()} error={inviteStatus.error()} />
        <ul class="list">
          <For each={invites.data}>
            {(i) => (
              <li class="list-row">
                <div>
                  <strong>{i.note || t("settings.invite_untitled")}</strong>
                  <small class="muted">
                    {inviteState(i)} · {dateTime(i.created_at)}
                  </small>
                </div>
                <button
                  type="button"
                  class="button small"
                  onClick={() =>
                    void inviteStatus.run(async () => {
                      await unwrap(
                        api.DELETE("/api/v1/admin/invites/{id}", { params: { path: { id: i.id } } }),
                      );
                      await qc.invalidateQueries({ queryKey: keys.invites });
                    }, t("settings.invite_deleted"))
                  }
                >
                  {t("action.delete")}
                </button>
              </li>
            )}
          </For>
        </ul>
      </section>
    </>
  );
}
