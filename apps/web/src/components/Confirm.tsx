// An in-app confirmation, because `confirm()` does nothing in the macOS
// desktop app (its web view has no dialog support).

import { createSignal, Show } from "solid-js";
import { t } from "../i18n";
import { Dialog } from "./Dialog";

interface Ask {
  message: string;
  action: string;
  resolve: (yes: boolean) => void;
}

const [ask, setAsk] = createSignal<Ask>();

/** Asks before a destructive action; resolves to whether it was confirmed. */
export function confirmAction(message: string, action = t("action.confirm")): Promise<boolean> {
  ask()?.resolve(false);
  return new Promise((resolve) => setAsk({ message, action, resolve }));
}

function answer(yes: boolean) {
  const current = ask();
  setAsk(undefined);
  current?.resolve(yes);
}

/** Mounted once, at the app's root. */
export function ConfirmHost() {
  return (
    <Dialog open={!!ask()} onClose={() => answer(false)} title={t("confirm.title")} class="confirm-dialog">
      <Show when={ask()}>
        {(a) => (
          <form
            class="stack"
            method="dialog"
            onSubmit={(e) => {
              e.preventDefault();
              answer(true);
            }}
          >
            <p>{a().message}</p>
            <div class="row">
              <button type="button" class="button" onClick={() => answer(false)}>
                {t("action.cancel")}
              </button>
              <button type="submit" class="button danger" autofocus>
                {a().action}
              </button>
            </div>
          </form>
        )}
      </Show>
    </Dialog>
  );
}
