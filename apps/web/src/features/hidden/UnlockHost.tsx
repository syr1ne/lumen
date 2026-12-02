// The unlock window for hidden feeds, mounted once at the root (the lock
// cell at the end of the tab strip and Settings › Account open it). The
// password is the account's, unless hidden feeds have their own.

import { useNavigate } from "@solidjs/router";
import { createSignal, Show } from "solid-js";
import { ApiError } from "../../api/client";
import { Dialog } from "../../components/Dialog";
import { FormStatus } from "../../components/FormStatus";
import { t } from "../../i18n";
import { errorText } from "../../lib/errors";
import { separatePassword, setUnlockDialog, unlockDialog, unlockHidden } from "./state";

export function UnlockHost() {
  const navigate = useNavigate();
  const [error, setError] = createSignal<string>();
  const [busy, setBusy] = createSignal(false);
  const close = () => {
    setUnlockDialog(undefined);
    setError(undefined);
  };
  const submit = async (e: SubmitEvent) => {
    e.preventDefault();
    const form = e.currentTarget as HTMLFormElement;
    const password = String(new FormData(form).get("password") ?? "");
    if (!password || busy()) return;
    setBusy(true);
    setError(undefined);
    try {
      await unlockHidden(password);
      const go = unlockDialog()?.go;
      close();
      if (go) navigate("/hidden");
    } catch (err) {
      // A wrong password reads as such (not "wrong username or password").
      setError(
        err instanceof ApiError && err.code === "bad_credentials"
          ? t("account.wrong_password")
          : errorText(err),
      );
      form.reset();
    } finally {
      setBusy(false);
    }
  };
  return (
    <Dialog
      open={unlockDialog() !== undefined}
      onClose={close}
      title={t("hidden.unlock_title")}
      class="unlock-dialog"
    >
      <Show when={unlockDialog()}>
        <form class="stack" onSubmit={submit}>
          <p class="muted">
            {separatePassword() ? t("hidden.unlock_hint_separate") : t("hidden.unlock_hint")}
          </p>
          <Show when={separatePassword()}>
            <HiddenPasswordUser />
          </Show>
          <label>
            {separatePassword() ? t("hidden.password") : t("auth.password")}
            <input name="password" type="password" autocomplete="current-password" required autofocus />
          </label>
          <FormStatus error={error()} />
          <button class="button primary" type="submit" disabled={busy()}>
            {t("hidden.unlock")}
          </button>
        </form>
      </Show>
    </Dialog>
  );
}

/**
 * The hidden feeds' own password is filed under a name of its own, so a
 * password manager doesn't take it for the sign-in password (and offer to
 * replace that with it).
 */
export function HiddenPasswordUser() {
  return (
    <input
      type="text"
      name="username"
      autocomplete="username"
      value="lumen-hidden-feeds"
      class="visually-hidden"
      tabIndex={-1}
      aria-hidden="true"
      readOnly
    />
  );
}
