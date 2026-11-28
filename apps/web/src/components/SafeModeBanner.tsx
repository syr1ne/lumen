import { A } from "@solidjs/router";
import { Show } from "solid-js";
import { t } from "../i18n";
import { safeMode, setSafeMode } from "../lib/appearance";
import { WAVES } from "../lib/boxyWave";
import { createOverlayWave } from "../lib/boxyWave/solid";

/** Shown while safe mode keeps custom CSS off (the app was opened with `?safe`). */
export function SafeModeBanner() {
  // It floats in a corner: captured as it goes, the ash carries on alone.
  const ref = createOverlayWave(safeMode, "safe-banner", WAVES.quickSmall);
  return (
    <Show when={safeMode()}>
      <div ref={ref} class="safe-banner" role="status">
        <p>{t("appearance.safe_mode")}</p>
        <A href="/settings/appearance" class="cell">
          {t("settings.appearance")}
        </A>
        <button type="button" class="cell" onClick={() => setSafeMode(false)}>
          {t("appearance.safe_leave")}
        </button>
      </div>
    </Show>
  );
}
