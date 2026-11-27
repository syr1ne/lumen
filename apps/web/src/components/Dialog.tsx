import { createEffect, type JSX, onCleanup, Show } from "solid-js";
import { t } from "../i18n";
import { Icon } from "./Icon";

/**
 * A modal built on <dialog>: focus is trapped and Escape closes it, by the
 * browser.
 */
export function Dialog(props: {
  open: boolean;
  onClose: () => void;
  title: string;
  class?: string;
  children: JSX.Element;
}) {
  let ref: HTMLDialogElement | undefined;
  createEffect(() => {
    if (!ref) return;
    if (props.open && !ref.open) ref.showModal();
    if (!props.open && ref.open) ref.close();
  });
  onCleanup(() => ref?.open && ref.close());
  return (
    // biome-ignore lint/a11y/useKeyWithClickEvents: backdrop clicks only; the browser closes <dialog> on Escape.
    <dialog
      ref={ref}
      class={`dialog ${props.class ?? ""}`}
      aria-label={props.title}
      onClose={() => props.onClose()}
      onClick={(e) => {
        // A click on the backdrop (the dialog element itself) closes it.
        if (e.target === ref) props.onClose();
      }}
    >
      <Show when={props.open}>
        <header class="dialog-head">
          <h2>{props.title}</h2>
          <button
            type="button"
            class="icon-button"
            aria-label={t("action.close")}
            onClick={() => props.onClose()}
          >
            <Icon name="x" />
          </button>
        </header>
        <div class="dialog-body">{props.children}</div>
      </Show>
    </dialog>
  );
}
