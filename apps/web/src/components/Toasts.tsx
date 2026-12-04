// Small in-app notifications (rules with "Notify me" send them live).
// Each stays 8 seconds (errors 12, and they look different); a click runs
// its action. They come and go with the pixel dissolve (lib/boxyWave).
// While a modal dialog is open they show inside it (components/modal.ts):
// anywhere else the dialog would cover them and make them inert.

import { createSignal, For, onCleanup, onMount, Show } from "solid-js";
import { Portal } from "solid-js/web";
import { t } from "../i18n";
import { boxyWave, WAVES, waveTrigger } from "../lib/boxyWave";
import { errorText } from "../lib/errors";
import { Icon } from "./Icon";
import { modalHost } from "./modal";

interface Toast {
  id: number;
  title: string;
  body?: string | undefined;
  action?: (() => void) | undefined;
  /** What the action does ("Undo"), shown as the toast's button text. */
  actionLabel?: string | undefined;
  /** Something failed: marked as an error and kept longer. */
  error?: boolean | undefined;
}

const [toasts, setToasts] = createSignal<Toast[]>([]);
let next = 1;
/** Each toast's element, for the dissolve when it goes. */
const elements = new Map<number, HTMLElement>();
/** Toasts already on screen: moved into or out of a dialog, they don't come in again. */
const shown = new Set<number>();

export function toast(t: Omit<Toast, "id">): void {
  const id = next++;
  setToasts((all) => [...all.slice(-4), { ...t, id }]);
  setTimeout(() => dismiss(id), t.error ? 12_000 : 8000);
}

/** Shows why an action failed (instead of `alert()`, which the macOS app lacks). */
export function toastError(err: unknown): void {
  toast({ title: errorText(err), error: true });
}

function remove(id: number) {
  elements.delete(id);
  shown.delete(id);
  setToasts((all) => all.filter((x) => x.id !== id));
}

function dismiss(id: number) {
  const el = elements.get(id);
  // Already on its way out.
  if (el?.inert) return;
  if (!el?.isConnected) return remove(id);
  const run = waveTrigger("toast");
  if (!run.animate) return remove(id);
  // It stays (inert) until its blocks are gone, so the parts the wave
  // hasn't reached yet are still the toast itself.
  el.inert = true;
  void boxyWave(el, "disappear", { ...WAVES.toast, signal: run.signal }).then(() => remove(id));
}

function ToastView(props: { item: Toast }) {
  let el: HTMLDivElement | undefined;
  onMount(() => {
    if (!el) return;
    elements.set(props.item.id, el);
    if (shown.has(props.item.id)) {
      // Moved: no entrance (the class turns its animation off).
      el.classList.add("waving");
      return;
    }
    shown.add(props.item.id);
    const run = waveTrigger("toast");
    if (!run.animate) return;
    // Its own rise would move it under the blocks.
    el.classList.add("waving");
    void boxyWave(el, "appear", { ...WAVES.toast, signal: run.signal });
  });
  // Also when pushed out by newer toasts.
  onCleanup(() => elements.delete(props.item.id));
  const item = props.item;
  return (
    <div ref={el} class="toast" classList={{ error: !!item.error }} role={item.error ? "alert" : undefined}>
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
  );
}

export function Toasts() {
  const list = () => (
    <div class="toasts" role="status" aria-live="polite">
      <For each={toasts()}>{(item) => <ToastView item={item} />}</For>
    </div>
  );
  return (
    <Show when={modalHost()} keyed fallback={list()}>
      {(host) => <Portal mount={host}>{list()}</Portal>}
    </Show>
  );
}
