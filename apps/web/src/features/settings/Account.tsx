// Settings → Account: profile, username and password, your data, and
// leaving (sign out, delete the account). Changing the username or deleting the
// account asks for the password again.

import { useNavigate } from "@solidjs/router";
import { useQueryClient } from "@tanstack/solid-query";
import { createSignal, Show } from "solid-js";
import { ApiError, api, unwrap } from "../../api/client";
import { keys } from "../../api/queries";
import { isDesktop } from "../../api/transport";
import { confirmAction } from "../../components/Confirm";
import { FormStatus, useFormStatus } from "../../components/FormStatus";
import { Icon } from "../../components/Icon";
import { t } from "../../i18n";
import { saveAccountExport, saveBlob } from "../../lib/save";
import { useUser } from "../auth/AuthGate";
import { leaveDeletedAccount, signOut } from "../auth/signOut";
import { hiddenUnlocked } from "../hidden/lock";
import { FieldCell, FormActions, wrongPassword } from "./forms";
import { HiddenFeedsSettings } from "./HiddenSettings";

async function checked<T>(call: Promise<T>): Promise<T> {
  try {
    return await call;
  } catch (e) {
    throw wrongPassword(e);
  }
}

function Profile() {
  const user = useUser();
  const qc = useQueryClient();
  const status = useFormStatus();
  return (
    <section class="settings-section" aria-labelledby="profile-h">
      <h2 id="profile-h">{t("settings.profile")}</h2>
      <form
        class="form-cells"
        onSubmit={(e) => {
          e.preventDefault();
          const name = String(new FormData(e.currentTarget).get("name") ?? "");
          void status.run(async () => {
            await unwrap(api.PATCH("/api/v1/account", { body: { name } }));
            await qc.invalidateQueries({ queryKey: keys.session });
          }, t("status.saved"));
        }}
      >
        <FieldCell label={t("auth.name")}>
          <input name="name" value={user().name} maxLength={100} autocomplete="name" />
        </FieldCell>
        <FormStatus ok={status.ok()} error={status.error()} />
        <FormActions>
          <button class="cell primary" type="submit">
            {t("action.save")}
          </button>
        </FormActions>
      </form>
    </section>
  );
}

function Username() {
  const user = useUser();
  const qc = useQueryClient();
  const status = useFormStatus();
  return (
    <section class="settings-section" aria-labelledby="username-h">
      <h2 id="username-h">
        {t("account.username")}
        <span class="section-value" data-testid="current-username">
          {user().username}
        </span>
      </h2>
      <form
        class="form-cells"
        onSubmit={(e) => {
          e.preventDefault();
          const form = e.currentTarget;
          const data = new FormData(form);
          void status
            .run(async () => {
              await checked(
                unwrap(
                  api.POST("/api/v1/account/username", {
                    body: {
                      username: String(data.get("username")).trim(),
                      password: String(data.get("password")),
                    },
                  }),
                ),
              );
              await qc.invalidateQueries({ queryKey: keys.session });
            }, t("account.username_changed"))
            .then((ok) => ok && form.reset());
        }}
      >
        <FieldCell label={t("account.new_username")}>
          <input
            name="username"
            autocomplete="username"
            autocapitalize="none"
            spellcheck={false}
            minLength={3}
            maxLength={32}
            pattern="[A-Za-z0-9._\-]{3,32}"
            title={t("auth.username_rule")}
            required
          />
        </FieldCell>
        <FieldCell label={t("settings.current_password")}>
          <input name="password" type="password" autocomplete="current-password" required />
        </FieldCell>
        <FormStatus ok={status.ok()} error={status.error()} />
        <FormActions>
          <button class="cell primary" type="submit">
            {t("account.change_username")}
          </button>
        </FormActions>
      </form>
    </section>
  );
}

function Password() {
  const qc = useQueryClient();
  const status = useFormStatus();
  return (
    <section class="settings-section" aria-labelledby="password-h">
      <h2 id="password-h">{t("settings.change_password")}</h2>
      <form
        class="form-cells"
        onSubmit={(e) => {
          e.preventDefault();
          const form = e.currentTarget;
          const data = new FormData(form);
          if (data.get("new") !== data.get("confirm")) {
            status.fail(t("auth.passwords_differ"));
            return;
          }
          void status
            .run(async () => {
              await checked(
                unwrap(
                  api.POST("/api/v1/account/password", {
                    body: { current: String(data.get("current")), new: String(data.get("new")) },
                  }),
                ),
              );
              // The other devices were signed out: the list changed.
              await qc.invalidateQueries({ queryKey: keys.sessions });
            }, t("settings.password_changed"))
            .then((ok) => ok && form.reset());
        }}
      >
        <FieldCell label={t("settings.current_password")}>
          <input name="current" type="password" autocomplete="current-password" required />
        </FieldCell>
        <FieldCell label={t("settings.new_password")} hint={t("auth.password_rule")}>
          <input name="new" type="password" autocomplete="new-password" minLength={10} required />
        </FieldCell>
        <FieldCell label={t("auth.password_again")}>
          <input name="confirm" type="password" autocomplete="new-password" required />
        </FieldCell>
        <FormStatus ok={status.ok()} error={status.error()} />
        <FormActions>
          <button class="cell primary" type="submit">
            {t("settings.change_password")}
          </button>
        </FormActions>
      </form>
    </section>
  );
}

function YourData() {
  const status = useFormStatus();
  const [busy, setBusy] = createSignal(false);
  const [withHidden, setWithHidden] = createSignal(false);
  const download = async () => {
    setBusy(true);
    await status.run(async () => {
      const includeHidden = hiddenUnlocked() && withHidden();
      // The shell saves it itself: an export can outgrow what the page gets.
      if (isDesktop()) return saveAccountExport(includeHidden);
      const { data, error, response } = await api.GET("/api/v1/account/export", {
        params: { query: includeHidden ? { include_hidden: true } : {} },
        parseAs: "blob",
      });
      if (!response.ok || !data) {
        const body = (error ?? {}) as { error?: string; message?: string };
        throw new ApiError(response.status, body.error ?? "http", body.message ?? response.statusText);
      }
      const name =
        /filename="([^"]+)"/.exec(response.headers.get("content-disposition") ?? "")?.[1] ??
        "lumen-export.json";
      await saveBlob(data as Blob, name);
    }, t("account.export_done"));
    setBusy(false);
  };
  return (
    <section class="settings-section" aria-labelledby="data-h">
      <h2 id="data-h">{t("account.your_data")}</h2>
      <p class="section-hint">{t("account.export_hint")}</p>
      <Show when={hiddenUnlocked()}>
        <label class="check section-hint">
          <input
            type="checkbox"
            checked={withHidden()}
            onChange={(e) => setWithHidden(e.currentTarget.checked)}
          />
          <span>{t("hidden.include_in_export")}</span>
        </label>
      </Show>
      <FormStatus ok={status.ok()} error={status.error()} />
      <FormActions>
        <button type="button" class="cell" disabled={busy()} onClick={() => void download()}>
          <Icon name="download" size={16} /> {t("account.export")}
        </button>
      </FormActions>
    </section>
  );
}

function Leave() {
  const qc = useQueryClient();
  const navigate = useNavigate();
  const user = useUser();
  const status = useFormStatus();
  return (
    <>
      <section class="settings-section" aria-labelledby="signout-h">
        <h2 id="signout-h">{t("auth.sign_out")}</h2>
        <p class="section-hint">{t("account.sign_out_hint")}</p>
        <FormActions>
          <button type="button" class="cell" onClick={() => void signOut(qc, navigate)}>
            <Icon name="logout" size={16} /> {t("auth.sign_out")}
          </button>
        </FormActions>
      </section>
      <section class="settings-section danger-zone" aria-labelledby="delete-h">
        <h2 id="delete-h">{t("account.delete")}</h2>
        <p class="section-hint">{t("account.delete_hint")}</p>
        <form
          class="form-cells"
          onSubmit={async (e) => {
            e.preventDefault();
            const password = String(new FormData(e.currentTarget).get("password") ?? "");
            if (!(await confirmAction(t("account.delete_confirm"), t("account.delete")))) return;
            const ok = await status.run(
              () => checked(unwrap(api.POST("/api/v1/account/delete", { body: { password } }))),
              t("account.deleted"),
            );
            if (ok) await leaveDeletedAccount(qc, navigate, user().id);
          }}
        >
          <FieldCell label={t("settings.current_password")}>
            <input name="password" type="password" autocomplete="current-password" required />
          </FieldCell>
          <FormStatus ok={status.ok()} error={status.error()} />
          <FormActions>
            <button class="cell danger" type="submit">
              <Icon name="trash" size={16} /> {t("account.delete")}
            </button>
          </FormActions>
        </form>
      </section>
    </>
  );
}

export function Account() {
  return (
    <div class="settings-grid">
      <Profile />
      <Username />
      <Password />
      <HiddenFeedsSettings />
      <YourData />
      <Leave />
    </div>
  );
}
