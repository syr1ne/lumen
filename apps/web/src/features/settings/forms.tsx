// Form parts in the grid design for the account and admin settings: a field
// is a full-width row (its name above the input), actions are a row of
// cells, and a secret the server shows once sits in its own row with Copy.

import { type JSX, Show } from "solid-js";
import { ApiError } from "../../api/client";
import { Icon } from "../../components/Icon";
import { t } from "../../i18n";
import { copyLink } from "../media/share";

/** A wrong current password reads as such, not as "wrong username or password". */
export function wrongPassword(e: unknown): unknown {
  return e instanceof ApiError && e.code === "bad_credentials"
    ? new ApiError(422, "wrong_password", t("account.wrong_password"))
    : e;
}

/** One input with its name (and an optional hint) above it. */
export function FieldCell(props: { label: string; hint?: string; children: JSX.Element }) {
  return (
    // biome-ignore lint/a11y/noLabelWithoutControl: the input comes in as `children`.
    <label class="field-cell">
      <span class="label">{props.label}</span>
      {props.children}
      <Show when={props.hint}>
        <small class="field-hint">{props.hint}</small>
      </Show>
    </label>
  );
}

/** A form's buttons, as a row of cells along its bottom rule. */
export function FormActions(props: { children: JSX.Element }) {
  return <div class="form-actions">{props.children}</div>;
}

/** A secret shown once (a token, a new password), with Copy. */
export function OnceSecret(props: { label: string; value: string; onDone?: () => void }) {
  return (
    <div class="once-secret" role="status">
      <p class="label">{props.label}</p>
      <div class="once-secret-row">
        <code data-testid="once-secret">{props.value}</code>
        <button type="button" class="cell" onClick={() => void copyLink(props.value, t("secret.copied"))}>
          <Icon name="copy" size={16} /> {t("secret.copy")}
        </button>
        <Show when={props.onDone}>
          <button type="button" class="cell" onClick={() => props.onDone?.()}>
            {t("secret.done")}
          </button>
        </Show>
      </div>
    </div>
  );
}

/** MB with one decimal, from bytes. */
export function megabytes(bytes: number): string {
  return (bytes / (1024 * 1024)).toFixed(bytes < 10 * 1024 * 1024 ? 1 : 0);
}
