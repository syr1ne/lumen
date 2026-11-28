import { Show } from "solid-js";
import { useMeta } from "../../api/queries";
import { t } from "../../i18n";
import { WAVES } from "../../lib/boxyWave";
import { createPresence } from "../../lib/boxyWave/solid";

/** -1, 0 or 1, comparing dotted numeric versions ("0.10.0" > "0.9.3"). */
export function compareVersions(a: string, b: string): number {
  const pa = a.split(".").map((n) => Number.parseInt(n, 10) || 0);
  const pb = b.split(".").map((n) => Number.parseInt(n, 10) || 0);
  for (let i = 0; i < Math.max(pa.length, pb.length); i++) {
    const d = (pa[i] ?? 0) - (pb[i] ?? 0);
    if (d !== 0) return Math.sign(d);
  }
  return 0;
}

/** Warns when the server says this client is too old for it. */
export function VersionBanner() {
  const meta = useMeta();
  const outdated = () =>
    meta.data !== undefined && compareVersions(__APP_VERSION__, meta.data.min_client_version) < 0;
  // A row above the panes: in place until its ash is gone.
  const banner = createPresence(outdated, "version-banner", WAVES.quick);
  return (
    <Show when={banner.shown()}>
      <p ref={banner.ref} class="banner" role="status">
        {t("app.outdated", { version: meta.data?.min_client_version ?? "" })}
      </p>
    </Show>
  );
}
