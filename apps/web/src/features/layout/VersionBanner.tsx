import { createQuery } from "@tanstack/solid-query";
import { Show } from "solid-js";
import { fetchMeta, keys } from "../../api/queries";
import { t } from "../../i18n";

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
  const meta = createQuery(() => ({ queryKey: keys.meta, queryFn: fetchMeta, staleTime: 300_000 }));
  const outdated = () =>
    meta.data !== undefined && compareVersions(__APP_VERSION__, meta.data.min_client_version) < 0;
  return (
    <Show when={outdated()}>
      <p class="banner" role="status">
        {t("app.outdated", { version: meta.data?.min_client_version ?? "" })}
      </p>
    </Show>
  );
}
