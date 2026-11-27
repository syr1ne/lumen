import { useNavigate } from "@solidjs/router";
import { useQueryClient } from "@tanstack/solid-query";
import { api, unwrap } from "../../api/client";
import { keys } from "../../api/queries";
import { FormStatus, useFormStatus } from "../../components/FormStatus";
import { Icon } from "../../components/Icon";
import { t } from "../../i18n";
import { useUser } from "../auth/AuthGate";

export function Account() {
  const user = useUser();
  const qc = useQueryClient();
  const navigate = useNavigate();
  const profile = useFormStatus();
  const password = useFormStatus();
  return (
    <>
      <section class="settings-section">
        <h2>{t("settings.profile")}</h2>
        <form
          class="stack"
          onSubmit={(e) => {
            e.preventDefault();
            const name = String(new FormData(e.currentTarget).get("name") ?? "");
            void profile.run(async () => {
              await unwrap(api.PATCH("/api/v1/account", { body: { name } }));
              await qc.invalidateQueries({ queryKey: keys.session });
            }, t("status.saved"));
          }}
        >
          <label>
            {t("auth.email")}
            <input value={user().email} disabled />
          </label>
          <label>
            {t("auth.name")}
            <input name="name" value={user().name} maxLength={100} />
          </label>
          <FormStatus ok={profile.ok()} error={profile.error()} />
          <button class="button primary" type="submit">
            {t("action.save")}
          </button>
        </form>
      </section>
      <section class="settings-section">
        <h2>{t("settings.change_password")}</h2>
        <form
          class="stack"
          onSubmit={(e) => {
            e.preventDefault();
            const form = e.currentTarget;
            const data = new FormData(form);
            if (data.get("new") !== data.get("confirm")) {
              password.fail(t("auth.passwords_differ"));
              return;
            }
            void password
              .run(
                () =>
                  unwrap(
                    api.POST("/api/v1/account/password", {
                      body: { current: String(data.get("current")), new: String(data.get("new")) },
                    }),
                  ),
                t("settings.password_changed"),
              )
              .then((ok) => ok && form.reset());
          }}
        >
          <label>
            {t("settings.current_password")}
            <input name="current" type="password" autocomplete="current-password" required />
          </label>
          <div class="field">
            <label>
              {t("settings.new_password")}
              <input
                name="new"
                type="password"
                autocomplete="new-password"
                minLength={10}
                required
                aria-describedby="new-password-rule"
              />
            </label>
            <small class="muted" id="new-password-rule">
              {t("auth.password_rule")}
            </small>
          </div>
          <label>
            {t("auth.password_again")}
            <input name="confirm" type="password" autocomplete="new-password" required />
          </label>
          <FormStatus ok={password.ok()} error={password.error()} />
          <button class="button primary" type="submit">
            {t("settings.change_password")}
          </button>
        </form>
      </section>
      <section class="settings-section">
        <button
          type="button"
          class="button"
          onClick={async () => {
            await unwrap(api.POST("/api/v1/auth/logout")).catch(() => {});
            qc.clear();
            navigate("/login", { replace: true });
          }}
        >
          <Icon name="logout" /> {t("auth.sign_out")}
        </button>
      </section>
    </>
  );
}
