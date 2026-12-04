import { useNavigate } from "@solidjs/router";
import { createSignal, For, Show, Suspense } from "solid-js";
import { useLibrary } from "../../api/queries";
import { dateTime, t } from "../../i18n";
import { lazyPart } from "../../lib/lazyPart";
import { downloadOpml } from "../discover/download";
import type { ExportLayout, ExportRsshub } from "../discover/exportLink";
import { hiddenUnlocked } from "../hidden/lock";
import { type DiscoverTab, setDiscover, setEditing, setFeedManagerOpen } from "../layout/ui";
import { refetchSubscription } from "../library/actions";
import { folderChoices } from "../library/tree";

// The import preview is only needed once a file is chosen.
const OpmlImport = lazyPart(() => import("../discover/OpmlImport").then((m) => ({ default: m.OpmlImport })));

/** How to export from other readers (reader names stay as they are). */
const GUIDES = [
  ["Feedly", "opml.guide_feedly"],
  ["Inoreader", "opml.guide_inoreader"],
  ["NetNewsWire", "opml.guide_netnewswire"],
  ["Miniflux", "opml.guide_miniflux"],
  ["FreshRSS", "opml.guide_freshrss"],
] as const;

const LAYOUTS: { id: ExportLayout; label: Parameters<typeof t>[0] }[] = [
  { id: "folders", label: "opml.layout_folders" },
  { id: "views", label: "opml.layout_views" },
  { id: "flat", label: "opml.layout_flat" },
];

export function LibrarySettings() {
  const navigate = useNavigate();
  const library = useLibrary();
  const [layout, setLayout] = createSignal<ExportLayout>("folders");
  const [rsshub, setRsshub] = createSignal<ExportRsshub>("url");
  const [folder, setFolder] = createSignal<number>();
  const [withHidden, setWithHidden] = createSignal(false);
  const openDiscover = (tab: DiscoverTab) => {
    navigate("/");
    setDiscover({ tab });
  };
  // Feeds whose last fetches failed (legacy settings.rs:819-841).
  const failing = () =>
    (library.data?.subscriptions ?? [])
      .filter((s) => s.error_count > 0)
      .sort((a, b) => (a.error_since ?? "").localeCompare(b.error_since ?? ""));
  return (
    <div class="settings-column">
      <section class="settings-section stack" aria-labelledby="health-h">
        <h2 id="health-h">{t("health.title")}</h2>
        <Show when={failing().length > 0} fallback={<p class="muted">{t("health.all_good")}</p>}>
          <ul class="feed-health">
            <For each={failing()}>
              {(s) => (
                <li>
                  <div class="feed-health-text">
                    <strong>{s.title}</strong>
                    <span class="muted small">
                      {s.error_since
                        ? t("feed.failing_since", {
                            date: dateTime(s.error_since),
                            error: s.last_error ?? "",
                          })
                        : t("feed.error", { error: s.last_error ?? "" })}
                    </span>
                  </div>
                  <div class="cells">
                    <button type="button" class="cell" onClick={() => void refetchSubscription(s)}>
                      {t("health.refetch")}
                    </button>
                    <button
                      type="button"
                      class="cell"
                      onClick={() => {
                        navigate("/");
                        setEditing({ kind: "subscription", id: s.id });
                      }}
                    >
                      {t("action.edit")}
                    </button>
                  </div>
                </li>
              )}
            </For>
          </ul>
        </Show>
      </section>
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
      </section>
      <section class="settings-section stack">
        <h2>{t("discover.title")}</h2>
        <p class="muted">{t("discover.settings_hint")}</p>
        <div class="row">
          <button type="button" class="button" onClick={() => openDiscover("rsshub")}>
            {t("discover.browse_rsshub")}
          </button>
          <button type="button" class="button" onClick={() => openDiscover("scrape")}>
            {t("discover.page_to_feed")}
          </button>
        </div>
      </section>
      <section class="settings-section stack">
        <h2>{t("settings.opml")}</h2>
        <p class="muted">{t("settings.opml_hint")}</p>
        <Suspense fallback={<p class="muted">{t("status.loading")}</p>}>
          <OpmlImport />
        </Suspense>
        <details class="opml-guides">
          <summary>{t("opml.guides")}</summary>
          <dl>
            <For each={GUIDES}>
              {([reader, key]) => (
                <>
                  <dt>{reader}</dt>
                  <dd>{t(key)}</dd>
                </>
              )}
            </For>
          </dl>
        </details>
      </section>
      <section class="settings-section stack">
        <h2>{t("settings.opml_export")}</h2>
        <fieldset>
          <legend>{t("opml.structure")}</legend>
          <For each={LAYOUTS}>
            {(l) => (
              <label class="choice">
                <input
                  type="radio"
                  name="opml-layout"
                  value={l.id}
                  checked={layout() === l.id}
                  onChange={() => setLayout(l.id)}
                />
                {t(l.label)}
              </label>
            )}
          </For>
        </fieldset>
        <label>
          {t("opml.export_folder")}
          <select
            onChange={(e) => setFolder(e.currentTarget.value ? Number(e.currentTarget.value) : undefined)}
          >
            <option value="">{t("opml.export_everything")}</option>
            <For each={folderChoices(library.data)}>{(o) => <option value={o.id}>{o.label}</option>}</For>
          </select>
        </label>
        <label class="check">
          <input
            type="checkbox"
            checked={rsshub() === "url"}
            onChange={(e) => setRsshub(e.currentTarget.checked ? "url" : "route")}
          />
          <span>
            {t("opml.rsshub_urls")}
            <small class="muted"> · {t("opml.rsshub_urls_hint")}</small>
          </span>
        </label>
        <Show when={hiddenUnlocked()}>
          <label class="check">
            <input
              type="checkbox"
              checked={withHidden()}
              onChange={(e) => setWithHidden(e.currentTarget.checked)}
            />
            <span>{t("hidden.include_in_export")}</span>
          </label>
        </Show>
        <div class="row">
          <button
            type="button"
            class="button"
            onClick={() =>
              void downloadOpml({
                folder: folder(),
                layout: layout(),
                rsshub: rsshub(),
                includeHidden: hiddenUnlocked() && withHidden(),
              })
            }
          >
            {t("settings.opml_export")}
          </button>
        </div>
        <Show when={library.data?.folders.length}>
          <p class="muted small">{t("opml.folder_menu_hint")}</p>
        </Show>
      </section>
    </div>
  );
}
