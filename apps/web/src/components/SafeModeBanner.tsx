import { A } from "@solidjs/router";
import { Show } from "solid-js";
import { t } from "../i18n";
import { safeMode, setSafeMode } from "../lib/appearance";

/** Shown while safe mode keeps custom CSS off (the app was opened with `?safe`). */
export function SafeModeBanner() {
  return (
    <Show when={safeMode()}>
      <div class="safe-banner" role="status">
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
