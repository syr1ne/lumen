// Small in-app notifications (rules with "Notify me" send them live).
// Each stays 8 seconds; a click runs its action.

import { createSignal, For, Show } from "solid-js";
import { t } from "../i18n";
import { errorText } from "../lib/errors";
import { Icon } from "./Icon";

export interface Toast {
  id: number;
  title: string;
  body?: string | undefined;
  action?: (() => void) | undefined;
  /** What the action does ("Undo"), shown as the toast's button text. */
  actionLabel?: string | undefined;
}

const [toasts, setToasts] = createSignal<Toast[]>([]);
let next = 1;

export function toast(t: Omit<Toast, "id">): void {
  const id = next++;
  setToasts((all) => [...all.slice(-4), { ...t, id }]);
  setTimeout(() => dismiss(id), 8000);
}

/** Shows why an action failed (instead of `alert()`, which the macOS app lacks). */
export function toastError(err: unknown): void {
  toast({ title: errorText(err) });
}

function dismiss(id: number) {
  setToasts((all) => all.filter((x) => x.id !== id));
}

export function Toasts() {
  return (
    <div class="toasts" role="status" aria-live="polite">
      <For each={toasts()}>
        {(item) => (
          <div class="toast">
            <button
              type="button"
              class="toast-body"
              onClick={() => {
                item.action?.();
                dismiss(item.id);
              }}
            >
              <strong>{item.title}</strong>
              <Show when={item.body}>
                <span class="muted small">{item.body}</span>
              </Show>
              <Show when={item.action && item.actionLabel}>
                <span class="toast-action">{item.actionLabel}</span>
              </Show>
            </button>
            <button
              type="button"
              class="icon-button small"
              aria-label={t("action.close")}
              onClick={() => dismiss(item.id)}
            >
              <Icon name="x" size={14} />
            </button>
          </div>
        )}
      </For>
    </div>
  );
}
