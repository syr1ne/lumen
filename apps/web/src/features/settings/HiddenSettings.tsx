// Settings › Account › Hidden feeds: unlock or lock them, and choose what
// unlocks them: the account password (the default) or a separate one (set,
// changed or removed with the current one). The password choice shows only
// while unlocked, so a locked screen says no more than that hidden feeds
// can be unlocked.

import { createSignal, Show } from "solid-js";
import { ApiError } from "../../api/client";
import { FormStatus, useFormStatus } from "../../components/FormStatus";
import { Icon } from "../../components/Icon";
import { t } from "../../i18n";
import { hiddenUnlocked } from "../hidden/lock";
import { lockHidden, separatePassword, setHiddenPassword, setUnlockDialog } from "../hidden/state";
import { HiddenPasswordUser } from "../hidden/UnlockHost";
import { FieldCell, FormActions } from "./forms";

/** A wrong current password reads as such. */
function wrongPassword(e: unknown): unknown {
  return e instanceof ApiError && e.code === "bad_credentials"
    ? new ApiError(422, "wrong_password", t("account.wrong_password"))
    : e;
}

function PasswordChoice() {
  const status = useFormStatus();
  // Which form shows: the separate password's, or the account's.
  const [separate, setSeparate] = createSignal(separatePassword());
  const save = (form: HTMLFormElement, next: string | null) =>
    status
      .run(
        async () => {
          try {
            await setHiddenPassword(String(new FormData(form).get("current") ?? ""), next);
          } catch (e) {
            throw wrongPassword(e);
          }
        },
        next === null ? t("hidden.password_removed") : t("hidden.password_saved"),
      )
      .then((ok) => {
        if (!ok) return;
        form.reset();
        setSeparate(next !== null);
      });
  return (
    <form
      class="form-cells"
      aria-label={t("hidden.password_choice")}
      onSubmit={(e) => {
        e.preventDefault();
        const form = e.currentTarget;
        const data = new FormData(form);
        if (!separate()) {
          if (separatePassword()) void save(form, null);
          return;
        }
        if (data.get("new") !== data.get("confirm")) {
          status.fail(t("auth.passwords_differ"));
          return;
        }
        void save(form, String(data.get("new") ?? ""));
      }}
    >
      <fieldset class="field-cell">
        <legend class="label">{t("hidden.password_choice")}</legend>
        <label class="choice">
          <input type="radio" name="kind" checked={!separate()} onChange={() => setSeparate(false)} />
          {t("hidden.use_account_password")}
        </label>
        <label class="choice">
          <input type="radio" name="kind" checked={separate()} onChange={() => setSeparate(true)} />
          {t("hidden.use_separate_password")}
        </label>
      </fieldset>
      <Show when={separate()}>
        <HiddenPasswordUser />
      </Show>
      <Show when={separate() || separatePassword()}>
        <FieldCell
          label={separatePassword() ? t("hidden.current_hidden_password") : t("settings.current_password")}
        >
          <input name="current" type="password" autocomplete="current-password" required />
        </FieldCell>
      </Show>
      <Show when={separate()}>
        <FieldCell label={t("hidden.new_password")} hint={t("auth.password_rule")}>
          <input name="new" type="password" autocomplete="new-password" minLength={10} required />
        </FieldCell>
        <FieldCell label={t("auth.password_again")}>
          <input name="confirm" type="password" autocomplete="new-password" required />
        </FieldCell>
      </Show>
      <FormStatus ok={status.ok()} error={status.error()} />
      <Show when={separate() || separatePassword()}>
        <FormActions>
          <button class="cell primary" type="submit">
            {separate()
              ? separatePassword()
                ? t("hidden.change_password")
                : t("hidden.set_password")
              : t("hidden.remove_password")}
          </button>
        </FormActions>
      </Show>
    </form>
  );
}

export function HiddenFeedsSettings() {
  return (
    <section class="settings-section" aria-labelledby="hidden-h">
      <h2 id="hidden-h">
        {t("hidden.settings")}
        <span class="section-value" data-testid="hidden-state">
          {hiddenUnlocked() ? t("hidden.state_unlocked") : t("hidden.state_locked")}
        </span>
      </h2>
      <p class="section-hint">
        {hiddenUnlocked() ? t("hidden.settings_hint_unlocked") : t("hidden.settings_hint")}
      </p>
      <FormActions>
        <Show
          when={hiddenUnlocked()}
          fallback={
            <button type="button" class="cell primary" onClick={() => setUnlockDialog({ go: false })}>
              <Icon name="lock" size={16} /> {t("hidden.unlock_title")}
            </button>
          }
        >
          <button type="button" class="cell" onClick={() => void lockHidden()}>
            <Icon name="lock" size={16} /> {t("hidden.lock")}
          </button>
        </Show>
      </FormActions>
      <Show when={hiddenUnlocked()}>
        <PasswordChoice />
      </Show>
    </section>
  );
}
