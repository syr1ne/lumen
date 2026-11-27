// Undo: an action that can be taken back shows a toast with an Undo button
// and goes on a stack that ⌘Z (the `app.undo` command) pops. Each undo runs
// at most once, whichever way it is triggered.

import { toast, toastError } from "../components/Toasts";
import { t } from "../i18n";

/** How many undos are kept. */
const DEPTH = 20;

export interface UndoStack {
  /** Adds an undo; returns the function that runs it (once). */
  push: (run: () => unknown) => () => void;
  /** Runs the most recent undo still pending; false when there is none. */
  pop: () => boolean;
  size: () => number;
}

export function createUndoStack(depth = DEPTH): UndoStack {
  const stack: (() => void)[] = [];
  return {
    push(run) {
      let done = false;
      const once = () => {
        if (done) return;
        done = true;
        const at = stack.indexOf(once);
        if (at >= 0) stack.splice(at, 1);
        void Promise.resolve().then(run).catch(toastError);
      };
      stack.push(once);
      if (stack.length > depth) stack.shift();
      return once;
    },
    pop() {
      const last = stack.pop();
      last?.();
      return last !== undefined;
    },
    size: () => stack.length,
  };
}

const undos = createUndoStack();

/** Shows `title` with an Undo button; ⌘Z runs the same undo. */
export function offerUndo(title: string, run: () => unknown): void {
  const once = undos.push(run);
  toast({ title, action: once, actionLabel: t("undo.action") });
}

/** ⌘Z: takes back the most recent action that can be undone. */
export function undoLast(): void {
  if (!undos.pop()) toast({ title: t("undo.nothing") });
}
