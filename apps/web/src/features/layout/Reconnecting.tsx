// "Reconnecting to the server…" while live updates are down (legacy
// main.rs:166-168). Only after they had worked, and only once the drop
// lasted a moment, so a page load or a quick blip doesn't flash it.

import { createEffect, createSignal, on, onCleanup, Show } from "solid-js";
import { liveConnected } from "../../api/events";
import { t } from "../../i18n";
import { WAVES } from "../../lib/boxyWave";
import { createOverlayWave } from "../../lib/boxyWave/solid";

/** How long the stream must stay down before saying so. */
const GRACE_MS = 3000;

export function Reconnecting() {
  const [shown, setShown] = createSignal(false);
  let timer: ReturnType<typeof setTimeout> | undefined;
  let wasConnected = false;
  createEffect(
    on(liveConnected, (up) => {
      clearTimeout(timer);
      if (up) {
        wasConnected = true;
        setShown(false);
      } else if (wasConnected) {
        timer = setTimeout(() => setShown(true), GRACE_MS);
      }
    }),
  );
  onCleanup(() => clearTimeout(timer));
  // A pill over the panes: captured as it goes, the ash carries on alone.
  const ref = createOverlayWave(shown, "reconnecting", WAVES.quickSmall);
  return (
    <Show when={shown()}>
      <p ref={ref} class="reconnecting label" role="status">
        <span class="spinner" aria-hidden="true" />
        {t("status.reconnecting")}
      </p>
    </Show>
  );
}
