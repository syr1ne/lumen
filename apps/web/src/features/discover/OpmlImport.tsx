// OPML import with a preview: read a file (or download one from an
// address), show its folders and feeds with checkboxes (feeds you follow,
// repeated and unusable ones can't be chosen), then import only the chosen
// feeds.

import { useQueryClient } from "@tanstack/solid-query";
import { createEffect, createMemo, createSignal, For, onMount, Show } from "solid-js";
import { api, type Schemas, unwrap } from "../../api/client";
import { keys } from "../../api/queries";
import { FormStatus } from "../../components/FormStatus";
import { toast } from "../../components/Toasts";
import { t } from "../../i18n";
import { errorText } from "../../lib/errors";
import {
  choosable,
  feedMatches,
  folderMatches,
  folderState,
  folderUrls,
  type ImportFolder,
  importTree,
  matchingUrls,
  type OpmlPreview,
  type OpmlPreviewFeed,
  withUrls,
} from "./logic";

type Report = Schemas["ImportReport"];

export function OpmlImport(props: {
  /** Download and preview this address at once. */
  url?: string;
  /** Called after an import. */
  onDone?: (report: Report) => void;
}) {
  const qc = useQueryClient();
  const [preview, setPreview] = createSignal<OpmlPreview>();
  const [chosen, setChosen] = createSignal<ReadonlySet<string>>(new Set());
  const [filter, setFilter] = createSignal("");
  const [busy, setBusy] = createSignal(false);
  const [error, setError] = createSignal<string>();
  const [report, setReport] = createSignal<Report>();
  const [address, setAddress] = createSignal("");
  const tree = createMemo(() => {
    const p = preview();
    return p ? importTree(p) : undefined;
  });

  const run = async (work: () => Promise<void>) => {
    if (busy()) return;
    setBusy(true);
    setError(undefined);
    try {
      await work();
    } catch (err) {
      setError(errorText(err));
    } finally {
      setBusy(false);
    }
  };
  const load = (body: { opml: string } | { url: string }) =>
    run(async () => {
      setReport(undefined);
      const p = await unwrap(api.POST("/api/v1/opml/preview", { body }));
      setPreview(p);
      setFilter("");
      // Every new feed is chosen to start with.
      setChosen(new Set(p.feeds.filter(choosable).map((f) => f.url)));
    });
  const doImport = () =>
    run(async () => {
      const p = preview();
      if (!p) return;
      const r = await unwrap(
        api.POST("/api/v1/opml/import", { body: { opml: p.opml, include: [...chosen()] } }),
      );
      setPreview(undefined);
      setReport(r);
      await qc.invalidateQueries({ queryKey: keys.library });
      toast({ title: t("opml.imported", { n: r.added }) });
      props.onDone?.(r);
    });

  onMount(() => {
    if (props.url) void load({ url: props.url });
  });

  const total = () => preview()?.feeds.length ?? 0;
  return (
    <div class="opml-import stack">
      <Show when={!props.url && !preview()}>
        <div class="row">
          <label class="button file-button">
            {busy() ? t("status.loading") : t("settings.opml_import")}
            <input
              type="file"
              accept=".opml,.xml,text/xml,application/xml,text/x-opml"
              disabled={busy()}
              onChange={async (e) => {
                const file = e.currentTarget.files?.[0];
                e.currentTarget.value = "";
                if (file) await load({ opml: await file.text() });
              }}
            />
          </label>
        </div>
        <form
          class="opml-url"
          onSubmit={(e) => {
            e.preventDefault();
            if (address().trim()) void load({ url: address().trim() });
          }}
        >
          <label>
            {t("opml.from_address")}
            <input
              type="url"
              inputmode="url"
              placeholder="https://example.com/subscriptions.opml"
              value={address()}
              onInput={(e) => setAddress(e.currentTarget.value)}
            />
          </label>
          <button type="submit" class="button" disabled={busy() || !address().trim()}>
            {t("opml.load")}
          </button>
        </form>
      </Show>
      <Show when={props.url && busy() && !preview()}>
        <p class="muted">{t("status.loading")}</p>
      </Show>
      <FormStatus error={error()} />
      <Show when={preview()}>
        {(p) => (
          <>
            <div class="opml-head">
              <strong>{p().title || t("opml.file")}</strong>
              <span class="muted small">{t("opml.counts", { count: total(), new: p().new_count })}</span>
            </div>
            <div class="opml-tools">
              <input
                type="search"
                value={filter()}
                placeholder={t("opml.filter")}
                aria-label={t("opml.filter")}
                onInput={(e) => setFilter(e.currentTarget.value)}
              />
              <div class="cells">
                <button
                  type="button"
                  class="cell"
                  onClick={() =>
                    setChosen(
                      new Set(
                        p()
                          .feeds.filter(choosable)
                          .map((f) => f.url),
                      ),
                    )
                  }
                >
                  {t("opml.all")}
                </button>
                <button type="button" class="cell" onClick={() => setChosen(new Set<string>())}>
                  {t("opml.none")}
                </button>
                <button
                  type="button"
                  class="cell"
                  title={t("opml.matching_hint")}
                  disabled={!filter().trim()}
                  onClick={() => setChosen(withUrls(chosen(), matchingUrls(p(), filter()), true))}
                >
                  {t("opml.matching")}
                </button>
              </div>
            </div>
            <Show when={tree()}>
              {(root) => (
                <ul class="opml-tree" aria-label={t("opml.feeds")}>
                  <FolderContents folder={root()} filter={filter()} chosen={chosen()} setChosen={setChosen} />
                </ul>
              )}
            </Show>
            <div class="row">
              <button type="button" class="button" onClick={() => setPreview(undefined)}>
                {t("action.cancel")}
              </button>
              <button
                type="button"
                class="button primary"
                disabled={busy() || chosen().size === 0}
                onClick={() => void doImport()}
              >
                {t("opml.import_n", { n: chosen().size })}
              </button>
            </div>
          </>
        )}
      </Show>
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
    </div>
  );
}

interface TreeProps {
  filter: string;
  chosen: ReadonlySet<string>;
  setChosen: (s: ReadonlySet<string>) => void;
}

/** A folder's subfolders, then its feeds. */
function FolderContents(props: TreeProps & { folder: ImportFolder }) {
  return (
    <>
      <For each={props.folder.folders.filter((f) => folderMatches(f, props.filter))}>
        {(f) => <FolderRow {...props} folder={f} />}
      </For>
      <For each={props.folder.feeds.filter((f) => feedMatches(f, props.filter))}>
        {(f) => <FeedRow {...props} feed={f} />}
      </For>
    </>
  );
}

function FolderRow(props: TreeProps & { folder: ImportFolder }) {
  const state = () => folderState(props.folder, props.chosen);
  const urls = () => folderUrls(props.folder);
  let box: HTMLInputElement | undefined;
  createEffect(() => {
    if (box) box.indeterminate = state() === "some";
  });
  return (
    <li class="opml-folder">
      <label class="check">
        <input
          ref={box}
          type="checkbox"
          checked={state() === "all"}
          disabled={urls().length === 0}
          aria-label={t("opml.choose_folder", { name: props.folder.name })}
          onChange={(e) => props.setChosen(withUrls(props.chosen, urls(), e.currentTarget.checked))}
        />
        <strong>{props.folder.name}</strong>
        <span class="count">{urls().length}</span>
      </label>
      <ul>
        <FolderContents {...props} />
      </ul>
    </li>
  );
}

const STATUS_LABEL = {
  subscribed: "opml.status_subscribed",
  duplicate: "opml.status_duplicate",
  invalid: "opml.status_invalid",
} as const;

function FeedRow(props: TreeProps & { feed: OpmlPreviewFeed }) {
  const name = () => props.feed.title || props.feed.url;
  return (
    <li class="opml-feed" data-status={props.feed.status}>
      <label class="check">
        <input
          type="checkbox"
          checked={props.chosen.has(props.feed.url) && choosable(props.feed)}
          disabled={!choosable(props.feed)}
          aria-label={t("opml.choose_feed", { name: name() })}
          onChange={(e) => props.setChosen(withUrls(props.chosen, [props.feed.url], e.currentTarget.checked))}
        />
        <span>
          {name()}
          <small class="muted">{props.feed.url}</small>
        </span>
        <Show when={props.feed.status !== "new" && props.feed.status}>
          {(s) => (
            <span class="label" title={props.feed.reason ?? undefined}>
              {t(STATUS_LABEL[s() as keyof typeof STATUS_LABEL])}
            </span>
          )}
        </Show>
      </label>
    </li>
  );
}
