// The pixel dissolve for Solid components, in the two shapes the app needs
// besides dialogs:
//
// - presence: something in normal layout flow (a bar, a folder's rows) that
//   comes and goes. It stays mounted, inert, until its blocks are gone, so
//   what follows it doesn't move up under the ash; then it unmounts.
// - swapWave: a box whose content is replaced (a list, a Settings section,
//   a narrow pane). The old look leaves as ash from a capture while the new
//   content settles in the same box.
//
// Both go through waveTrigger (the rapid-switch rule, the setting, reduced
// motion). With motion off they change nothing: same mount and unmount timing.

import { createComputed, createMemo, createSignal, on, untrack } from "solid-js";
import { type BoxyWaveOptions, boxyWave, isWaving, waveTrigger } from ".";

/**
 * Plays 'appear' on a freshly mounted element once it is in the page (before
 * it is painted). Not inside something that is appearing already.
 */
export function appearOnMount(el: HTMLElement, key: string, preset: BoxyWaveOptions): void {
  queueMicrotask(() => {
    if (!el.isConnected || isWaving(el.parentElement)) return;
    const run = waveTrigger(key);
    if (!run.animate) return;
    // Its own entrance (rise, fade) would move it out from under the blocks.
    el.classList.add("waving");
    void boxyWave(el, "appear", { ...preset, signal: run.signal }).then(() => el.classList.remove("waving"));
  });
}

/**
 * For `<Show when={p.shown()}>` around an in-flow element that takes
 * `ref={p.ref}`: shown while `when()` holds, and after it stops, until the
 * element's dissolve is over (inert meanwhile). It appears when `when()`
 * turns true, not when it is first created already shown (a page load, or
 * inside a parent that is itself appearing).
 */
export function createPresence(
  when: () => boolean,
  key: string,
  preset: BoxyWaveOptions,
): { shown: () => boolean; closing: () => boolean; ref: (el: HTMLElement) => void } {
  const [closing, setClosing] = createSignal(false);
  let el: HTMLElement | undefined;
  let session = 0;
  let leaving: (() => void) | undefined;
  // (`on`'s own previous value is unset after a deferred first run.)
  let before = untrack(when);
  createComputed(
    on(
      when,
      (now) => {
        const was = before;
        before = now;
        if (now === was) return;
        if (now) {
          // Back before it had gone: the same element stays, as it is.
          if (untrack(closing)) {
            session++;
            leaving?.();
            if (el) el.inert = false;
            setClosing(false);
            return;
          }
          // Mounted by this update (its ref has run by the time this does).
          queueMicrotask(() => {
            if (el) appearOnMount(el, key, preset);
          });
          return;
        }
        if (!el?.isConnected) return;
        const run = waveTrigger(key);
        if (!run.animate) return;
        const target = el;
        const mine = ++session;
        leaving = run.end;
        target.inert = true;
        setClosing(true);
        void boxyWave(target, "disappear", { ...preset, signal: run.signal }).then(() => {
          if (mine !== session) return;
          target.inert = false;
          setClosing(false);
        });
      },
      { defer: true },
    ),
  );
  const shown = createMemo(() => when() || closing());
  return {
    shown,
    closing,
    ref: (node) => {
      el = node;
    },
  };
}

/**
 * For an overlay (fixed or absolutely placed, so nothing moves when it
 * goes) under `<Show when={when()}>` with `ref={ref}`: captured just before
 * it unmounts, then the canvas carries on alone; appears when `when()`
 * turns true.
 */
export function createOverlayWave(
  when: () => boolean,
  key: string,
  preset: BoxyWaveOptions,
): (el: HTMLElement) => void {
  let el: HTMLElement | undefined;
  let before = untrack(when);
  createComputed(
    on(
      when,
      (now) => {
        const was = before;
        before = now;
        if (now === was) return;
        if (now) {
          queueMicrotask(() => {
            if (el) appearOnMount(el, key, preset);
          });
        } else if (el?.isConnected) {
          const run = waveTrigger(key);
          if (run.animate) void boxyWave(el, "disappear", { ...preset, signal: run.signal });
        }
      },
      { defer: true },
    ),
  );
  return (node) => {
    el = node;
  };
}

/**
 * Call right before `el`'s content is replaced (from a createComputed, which
 * runs before the page is updated): the old look leaves as ash while the
 * new content appears in the same box, once `ready()` (checked each frame
 * for up to `maxWait` ms; it then shows as it is). With `endOnInput`, a
 * scroll, key or tap shows the new content at once. `to` names another
 * element that takes `el`'s place (narrow panes).
 */
export function swapWave(
  el: HTMLElement | undefined,
  key: string,
  preset: BoxyWaveOptions,
  opts: {
    ready?: () => boolean;
    maxWait?: number;
    endOnInput?: boolean;
    to?: () => HTMLElement | undefined;
  } = {},
): void {
  const run = waveTrigger(key);
  if (!run.animate || !el?.isConnected) return;
  void boxyWave(el, "disappear", { ...preset, detached: true, signal: run.signal });
  if (opts.endOnInput) {
    const stop = () => run.end();
    for (const type of ["wheel", "touchstart", "pointerdown", "keydown"])
      addEventListener(type, stop, { capture: true, passive: true, signal: run.signal });
  }
  const started = performance.now();
  const go = () => {
    const target = opts.to ? opts.to() : el;
    if (run.signal.aborted || !target?.isConnected) return;
    if (opts.ready && !opts.ready()) {
      if (performance.now() - started < (opts.maxWait ?? 600)) requestAnimationFrame(go);
      return;
    }
    void boxyWave(target, "appear", { ...preset, signal: run.signal }).then(run.end);
  };
  // After this update has put the new content in.
  queueMicrotask(go);
}
