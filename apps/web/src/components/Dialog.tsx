import { createEffect, createMemo, createSignal, type JSX, on, onCleanup, untrack } from "solid-js";
import { t } from "../i18n";
import { boxyWave, waveEnabled } from "../lib/boxyWave";
import { Icon } from "./Icon";

/** Short: a dialog is in the way while it comes and goes. */
const WAVE_IN = { duration: 360 };
const WAVE_OUT = { duration: 320 };

/**
 * A modal built on <dialog>: focus is trapped and Escape closes it, by the
 * browser. It comes and goes with the pixel dissolve (lib/boxyWave) unless
 * `wave` is false or the setting is off.
 */
export function Dialog(props: {
  open: boolean;
  onClose: () => void;
  title: string;
  class?: string;
  /** False for dialogs opened to type into at once (the palette). */
  wave?: boolean;
  children: JSX.Element;
}) {
  let ref: HTMLDialogElement | undefined;
  const isOpen = createMemo(() => !!props.open);
  const wave = () => props.wave !== false;
  // The content exists while the dialog is open, fresh for each opening.
  // When it closes, the last content stays in place (its reactivity already
  // disposed) until the dissolve has captured it: a parent's own <Show>
  // inside usually empties in the same update, and nothing touches the page
  // before memos like this one have run.
  const [released, setReleased] = createSignal(0);
  let shown = false;
  const content = createMemo<JSX.Element>((prev) => {
    released();
    if (!isOpen()) {
      const hold = shown;
      shown = false;
      return hold ? prev : undefined;
    }
    shown = true;
    return untrack(() => (
      <>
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
      </>
    ));
  });

  /** Closes with the dissolve: captured first, then the real dialog goes at once. */
  const closeNow = () => {
    if (!ref?.open) return;
    if (wave()) void boxyWave(ref, "disappear", WAVE_OUT);
    ref.close();
  };
  createEffect(
    on(isOpen, (open) => {
      if (!ref) return;
      if (open) {
        const waving = wave() && waveEnabled();
        // Its own rise would move it under the blocks.
        ref.classList.toggle("waving", waving);
        if (!ref.open) ref.showModal();
        if (waving) void boxyWave(ref, "appear", WAVE_IN);
      } else {
        closeNow();
        setReleased((n) => n + 1);
      }
    }),
  );
  // Removed while open (dialogs mounted only while shown): the page is still intact here.
  onCleanup(closeNow);
  return (
    // biome-ignore lint/a11y/useKeyWithClickEvents: backdrop clicks only; the browser closes <dialog> on Escape.
    <dialog
      ref={ref}
      class={`dialog ${props.class ?? ""}`}
      aria-label={props.title}
      onClose={() => props.onClose()}
      onCancel={(e) => {
        // Escape: closed through the parent, so it goes with the dissolve.
        e.preventDefault();
        props.onClose();
        if (isOpen()) ref?.close();
      }}
      onClick={(e) => {
        // A click on the backdrop (the dialog element itself) closes it.
        if (e.target === ref) props.onClose();
      }}
    >
      {content()}
    </dialog>
  );
}
