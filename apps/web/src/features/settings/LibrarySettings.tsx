import { useNavigate } from "@solidjs/router";
import { useQueryClient } from "@tanstack/solid-query";
import { createSignal, For, Show } from "solid-js";
import { api, unwrap } from "../../api/client";
import { desktop, shellMessage } from "../../api/desktop";
import { keys } from "../../api/queries";
import { isDesktop } from "../../api/transport";
import { FormStatus, useFormStatus } from "../../components/FormStatus";
import { t } from "../../i18n";
import { setFeedManagerOpen } from "../layout/ui";

export function LibrarySettings() {
  const qc = useQueryClient();
  const status = useFormStatus();
  const [report, setReport] = createSignal<{ added: number; existing: number; failed: { url: string }[] }>();
  const navigate = useNavigate();
  return (
    <section class="settings-section stack">
      <h2>{t("manager.title")}</h2>
      <p class="muted">{t("manager.hint")}</p>
      <div class="row">
        <button
          type="button"
          class="button"
          onClick={() => {
            navigate("/");
            setFeedManagerOpen(true);
          }}
        >
          {t("manager.open")}
        </button>
      </div>
      <h2>{t("settings.opml")}</h2>
      <p class="muted">{t("settings.opml_hint")}</p>
      <label class="button file-button">
        {t("settings.opml_import")}
        <input
          type="file"
          accept=".opml,.xml,text/xml,text/x-opml"
          onChange={async (e) => {
            const file = e.currentTarget.files?.[0];
            e.currentTarget.value = "";
            if (!file) return;
            const text = await file.text();
            await status.run(async () => {
              const r = await unwrap(
                api.POST("/api/v1/opml", {
                  body: text,
                  bodySerializer: (b: string) => b,
                  headers: { "content-type": "text/x-opml" },
                }),
              );
              setReport(r);
              await qc.invalidateQueries({ queryKey: keys.library });
            }, t("settings.opml_imported"));
          }}
        />
      </label>
      <Show when={report()}>
        {(r) => (
          <div>
            <p>
              {t("settings.opml_report", {
                added: r().added,
                existing: r().existing,
                failed: r().failed.length,
              })}
            </p>
            <Show when={r().failed.length > 0}>
              <ul class="small muted">
                <For each={r().failed}>{(f) => <li>{f.url}</li>}</For>
              </ul>
            </Show>
          </div>
        )}
      </Show>
      <Show
        when={isDesktop()}
        fallback={
          // Same origin with the session cookie: a plain download link works.
          <a class="button" href="/api/v1/opml" download="lumen.opml">
            {t("settings.opml_export")}
          </a>
        }
      >
        <button
          type="button"
          class="button"
          onClick={async () => {
            try {
              status.succeed(t("desktop.saved_to", { path: await desktop.exportOpml() }));
            } catch (e) {
              status.fail(t("error.invalid", { detail: shellMessage(e) }));
            }
          }}
        >
          {t("settings.opml_export")}
        </button>
      </Show>
      <FormStatus ok={status.ok()} error={status.error()} />
    </section>
  );
}
