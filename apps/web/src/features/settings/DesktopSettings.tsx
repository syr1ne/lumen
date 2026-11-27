import { A, useNavigate } from "@solidjs/router";
import { useQueryClient } from "@tanstack/solid-query";
import { createSignal, Show } from "solid-js";
import { desktop, shellMessage, useDesktopState } from "../../api/desktop";
import { keys } from "../../api/queries";
import { confirmAction } from "../../components/Confirm";
import { FormStatus, useFormStatus } from "../../components/FormStatus";
import { t } from "../../i18n";

export function DesktopSettings() {
  const qc = useQueryClient();
  const navigate = useNavigate();
  const state = useDesktopState();
  const status = useFormStatus();
  const [update, setUpdate] = createSignal<{ version: string } | null>();
  const refresh = () => qc.invalidateQueries({ queryKey: keys.desktop });
  const save = async (change: () => Promise<void>) => {
    try {
      await change();
      await refresh();
      status.succeed(t("status.saved"));
    } catch (err) {
      status.fail(t("error.invalid", { detail: shellMessage(err) }));
    }
  };
  return (
    <Show when={state.data}>
      {(s) => (
        <>
          <section class="settings-section stack">
            <h2>{t("desktop.server")}</h2>
            <p>
              <code>{s().server_url}</code>
            </p>
            <div class="row">
              <A class="button" href="/connect">
                {t("desktop.change_server")}
              </A>
              <button
                type="button"
                class="button danger"
                onClick={async () => {
                  if (!(await confirmAction(t("desktop.disconnect_confirm"), t("desktop.disconnect"))))
                    return;
                  await desktop.disconnect().catch(() => {});
                  qc.clear();
                  navigate("/connect", { replace: true });
                }}
              >
                {t("desktop.disconnect")}
              </button>
            </div>
          </section>
          <section class="settings-section stack">
            <h2>{t("desktop.app")}</h2>
            <label class="check">
              <input
                type="checkbox"
                checked={s().start_at_login}
                onChange={async (e) => {
                  try {
                    await desktop.setStartAtLogin(e.currentTarget.checked);
                    await refresh();
                    status.succeed(t("status.saved"));
                  } catch (err) {
                    status.fail(t("error.invalid", { detail: shellMessage(err) }));
                  }
                }}
              />
              {t("desktop.start_at_login")}
            </label>
            <label class="check">
              <input
                type="checkbox"
                checked={s().close_to_tray}
                onChange={async (e) => {
                  try {
                    await desktop.setCloseToTray(e.currentTarget.checked);
                    await refresh();
                    status.succeed(t("status.saved"));
                  } catch (err) {
                    status.fail(t("error.invalid", { detail: shellMessage(err) }));
                  }
                }}
              />
              {t("desktop.close_to_tray")}
            </label>
            <label class="check">
              <input
                type="checkbox"
                checked={s().dock_badge}
                onChange={(e) => void save(() => desktop.setDockBadge(e.currentTarget.checked))}
              />
              {t("desktop.dock_badge")}
            </label>
            <label class="check">
              <input
                type="checkbox"
                checked={s().notifications}
                onChange={(e) => void save(() => desktop.setNotifications(e.currentTarget.checked))}
              />
              {t("desktop.notifications")}
            </label>
          </section>
          <section class="settings-section stack">
            <h2>{t("desktop.updates")}</h2>
            <p class="muted">{t("desktop.version", { version: s().version })}</p>
            <Show when={s().can_update} fallback={<p class="muted">{t("desktop.no_updater")}</p>}>
              <div class="row">
                <button
                  type="button"
                  class="button"
                  onClick={async () => {
                    try {
                      const found = await desktop.checkUpdate();
                      setUpdate(found);
                      status.succeed(
                        found
                          ? t("desktop.update_found", { version: found.version })
                          : t("desktop.up_to_date"),
                      );
                    } catch (e) {
                      status.fail(t("error.invalid", { detail: shellMessage(e) }));
                    }
                  }}
                >
                  {t("desktop.check_updates")}
                </button>
                <Show when={update()}>
                  {(u) => (
                    <button
                      type="button"
                      class="button primary"
                      onClick={() =>
                        desktop
                          .installUpdate()
                          .catch((e) => status.fail(t("error.invalid", { detail: shellMessage(e) })))
                      }
                    >
                      {t("desktop.install_update", { version: u().version })}
                    </button>
                  )}
                </Show>
              </div>
            </Show>
          </section>
          <FormStatus ok={status.ok()} error={status.error()} />
        </>
      )}
    </Show>
  );
}
