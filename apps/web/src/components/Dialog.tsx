import { createEffect, createMemo, createSignal, type JSX, on, onCleanup, untrack } from "solid-js";
import { t } from "../i18n";
import { boxyWave, WAVES, waveTrigger } from "../lib/boxyWave";
import { Icon } from "./Icon";
import { modalOpened } from "./modal";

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
  /** False: no dissolve. "quick": the short one of frequent areas (the palette). */
  wave?: boolean | "quick";
  /** The rapid-switch rule's area (lib/boxyWave/calm.ts); dialogs share one by default. */
  area?: string;
  children: JSX.Element;
}) {
  let ref: HTMLDialogElement | undefined;
  /** Where toasts go while this is the topmost modal. */
  let toastHost: HTMLDivElement | undefined;
  let closed: (() => void) | undefined;
  const isOpen = createMemo(() => !!props.open);
  const wave = () => props.wave !== false;
  const area = () => props.area ?? "dialog";
  const waveIn = () => (props.wave === "quick" ? WAVES.quick : WAVES.dialogIn);
  const waveOut = () => (props.wave === "quick" ? WAVES.quick : WAVES.dialogOut);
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
    if (wave()) {
      const run = waveTrigger(area());
      if (run.animate) void boxyWave(ref, "disappear", { ...waveOut(), signal: run.signal });
    }
    ref.close();
  };
  createEffect(
    on(isOpen, (open) => {
      if (!ref) return;
      if (open) {
        const run = wave() ? waveTrigger(area()) : undefined;
        // Its own rise would move it under the blocks.
        ref.classList.toggle("waving", !!run?.animate);
        if (!ref.open) ref.showModal();
        if (toastHost) closed ??= modalOpened(toastHost);
        if (run?.animate) void boxyWave(ref, "appear", { ...waveIn(), signal: run.signal });
      } else {
        closeNow();
        closed?.();
        closed = undefined;
        setReleased((n) => n + 1);
      }
    }),
  );
  let pressedBackdrop = false;
  // Removed while open (dialogs mounted only while shown): the page is still intact here.
  onCleanup(() => {
    closeNow();
    closed?.();
  });
  return (
    // biome-ignore lint/a11y/useKeyWithClickEvents: backdrop clicks only; the browser closes <dialog> on Escape.
    <dialog
      ref={ref}
      class={`dialog ${props.class ?? ""}`}
      aria-label={props.title}
      // The close event comes a task later: a dialog opened again meanwhile stays.
      onClose={() => {
        if (!ref?.open) props.onClose();
      }}
      onCancel={(e) => {
        // Escape: closed through the parent, so it goes with the dissolve.
        e.preventDefault();
        props.onClose();
        if (isOpen()) ref?.close();
      }}
      onPointerDown={(e) => {
        pressedBackdrop = e.target === ref;
      }}
      onClick={(e) => {
        // A click on the backdrop (the dialog element itself) closes it; not
        // a drag that started inside (selecting text in a field) and ended there.
        if (e.target === ref && pressedBackdrop) props.onClose();
        pressedBackdrop = false;
      }}
    >
      {content()}
      <div ref={toastHost} class="toast-host" />
    </dialog>
  );
}
