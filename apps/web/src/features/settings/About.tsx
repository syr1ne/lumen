// Settings › About (legacy about.rs:191-252): versions, licences, links,
// diagnostics for a bug report, tips, and the welcome hints again.

import { useNavigate } from "@solidjs/router";
import { For, Show } from "solid-js";
import { useDesktopState } from "../../api/desktop";
import { useMeta } from "../../api/queries";
import { isDesktop } from "../../api/transport";
import { Icon } from "../../components/Icon";
import { type Key, locale, t } from "../../i18n";
import { diagnostics, NEW_ISSUE, RELEASES, REPO } from "../../lib/about";
import { setWelcomeOpen } from "../layout/ui";
import { copyText } from "../library/actions";

/** What Lumen is built with and their licences (the parts people download). */
const CREDITS: [name: string, licence: string][] = [
  ["SolidJS, Solid Router", "MIT"],
  ["TanStack Query, TanStack Virtual", "MIT"],
  ["openapi-fetch", "MIT"],
  ["Inter, Geist Mono", "SIL OFL 1.1"],
  ["Tauri", "MIT / Apache-2.0"],
  ["axum, tokio, sqlx, reqwest, ammonia, feed-rs", "MIT, Apache-2.0"],
];

const TIPS: Key[] = [
  "about.tip_palette",
  "about.tip_keys",
  "about.tip_rules",
  "about.tip_select",
  "about.tip_lists",
];

export default function About() {
  const navigate = useNavigate();
  const meta = useMeta();
  const shell = useDesktopState();
  const server = () => meta.data?.server_version;
  const desktopVersion = () => (isDesktop() ? shell.data?.version : undefined);
  const open = (url: string) => window.open(url, "_blank", "noopener,noreferrer");
  return (
    <>
      <section class="settings-section stack about">
        <p class="brand">Lumen</p>
        <dl class="about-versions">
          <dt class="label">{t("about.web_version")}</dt>
          <dd>{__APP_VERSION__}</dd>
          <dt class="label">{t("about.server_version")}</dt>
          <dd>{server() ?? "…"}</dd>
          <Show when={desktopVersion()}>
            {(v) => (
              <>
                <dt class="label">{t("about.desktop_version")}</dt>
                <dd>{v()}</dd>
              </>
            )}
          </Show>
        </dl>
        <p class="muted">{t("about.licence")}</p>
        <div class="cells about-links">
          <button type="button" class="cell" onClick={() => open(RELEASES)}>
            <Icon name="external" size={16} />
            {t("about.whats_new")}
          </button>
          <button type="button" class="cell" onClick={() => open(REPO)}>
            <Icon name="external" size={16} />
            {t("about.source")}
          </button>
          <button type="button" class="cell" onClick={() => open(NEW_ISSUE)}>
            <Icon name="external" size={16} />
            {t("about.report")}
          </button>
          <button
            type="button"
            class="cell"
            onClick={() =>
              void copyText(
                diagnostics({
                  web: __APP_VERSION__,
                  server: server(),
                  desktop: desktopVersion(),
                  language: locale(),
                }),
                t("about.diagnostics_copied"),
              )
            }
          >
            <Icon name="copy" size={16} />
            {t("about.copy_diagnostics")}
          </button>
        </div>
      </section>
      <section class="settings-section stack">
        <h2>{t("about.tips")}</h2>
        <ul class="about-tips">
          <For each={TIPS}>{(tip) => <li>{t(tip)}</li>}</For>
        </ul>
        <div class="row">
          <button
            type="button"
            class="button"
            onClick={() => {
              navigate("/");
              setWelcomeOpen(true);
            }}
          >
            {t("about.show_welcome")}
          </button>
        </div>
      </section>
      <section class="settings-section stack">
        <h2>{t("about.credits")}</h2>
        <dl class="about-credits">
          <For each={CREDITS}>
            {([name, licence]) => (
              <>
                <dt>{name}</dt>
                <dd class="muted">{licence}</dd>
              </>
            )}
          </For>
        </dl>
      </section>
    </>
  );
}
