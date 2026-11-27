import { createQuery, useQueryClient } from "@tanstack/solid-query";
import { For, Show } from "solid-js";
import { api, unwrap } from "../../api/client";
import { keys } from "../../api/queries";
import { FormStatus, useFormStatus } from "../../components/FormStatus";
import { relativeTime, t } from "../../i18n";

export function Devices() {
  const qc = useQueryClient();
  const sessions = createQuery(() => ({
    queryKey: keys.sessions,
    queryFn: () => unwrap(api.GET("/api/v1/account/sessions")),
  }));
  const status = useFormStatus();
  return (
    <section class="settings-section">
      <h2>{t("settings.devices")}</h2>
      <p class="muted">{t("settings.devices_hint")}</p>
      <ul class="list">
        <For each={sessions.data}>
          {(s) => (
            <li class="list-row">
              <div>
                <strong>
                  {s.kind === "device" ? s.name || t("settings.device") : t("settings.browser")}
                  <Show when={s.current}>
                    {" "}
                    <span class="badge">{t("settings.this_device")}</span>
                  </Show>
                </strong>
                <small class="muted">
                  {s.user_agent ?? ""} · {t("settings.last_used", { when: relativeTime(s.last_used_at) })}
                </small>
              </div>
              <Show when={!s.current}>
                <button
                  type="button"
                  class="button danger small"
                  onClick={() =>
                    void status.run(async () => {
                      await unwrap(
                        api.DELETE("/api/v1/account/sessions/{id}", { params: { path: { id: s.id } } }),
                      );
                      await qc.invalidateQueries({ queryKey: keys.sessions });
                    }, t("settings.signed_out_device"))
                  }
                >
                  {t("settings.sign_out_device")}
                </button>
              </Show>
            </li>
          )}
        </For>
      </ul>
      <FormStatus ok={status.ok()} error={status.error()} />
    </section>
  );
}
