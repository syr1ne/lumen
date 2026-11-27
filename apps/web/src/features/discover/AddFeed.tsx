// Add a feed: address → the feeds found there → a preview (title, site,
// entry count, posting rate, latest entries) → name, folder, view and "hide
// from All" → follow. A plain word searches RSSHub routes instead. Loaded on
// first use.

import { useNavigate, useParams } from "@solidjs/router";
import { useQueryClient } from "@tanstack/solid-query";
import { createSignal, For, onMount, Show } from "solid-js";
import { api, type Schemas, unwrap } from "../../api/client";
import { keys, rememberFeedTitle, useLibrary, useMeta } from "../../api/queries";
import { Dialog } from "../../components/Dialog";
import { FormStatus } from "../../components/FormStatus";
import { toast } from "../../components/Toasts";
import { relativeTime, t } from "../../i18n";
import { errorText } from "../../lib/errors";
import { safeUrl } from "../../lib/html";
import { VIEW_KEYS } from "../layout/state";
import { addFeedInput, setAddFeedInput, setAddFeedOpen, setDiscover } from "../layout/ui";
import { FolderSelect } from "../library/LibraryDialogs";
import { perWeekLabel } from "../library/manager";
import { inherited } from "../library/tree";
import { imageSrc } from "../media/media";
import { isSearchWord } from "./logic";

type Preview = Schemas["FeedPreview"];

/** The host of an address, for display. */
export function hostOf(url: string | null | undefined): string {
  try {
    return url ? new URL(url).host || url : "";
  } catch {
    return url ?? "";
  }
}

export default function AddFeed() {
  const qc = useQueryClient();
  const navigate = useNavigate();
  const library = useLibrary();
  const meta = useMeta();
  const params = useParams<{ folderId?: string; feedId?: string }>();
  const rsshub = () => meta.data?.features.includes("rsshub") === true;
  const [input, setInput] = createSignal(addFeedInput());
  const [candidates, setCandidates] = createSignal<Schemas["FeedCandidate"][]>();
  const [preview, setPreview] = createSignal<Preview>();
  const [error, setError] = createSignal<string>();
  const [busy, setBusy] = createSignal(false);
  // The folder open in the sidebar (or the open feed's folder) is preselected.
  const openFolder = (): number | null => {
    if (params.folderId) return Number(params.folderId);
    const feedId = Number(params.feedId);
    return library.data?.subscriptions.find((s) => s.feed_id === feedId)?.folder_id ?? null;
  };
  const [folder, setFolder] = createSignal<number | null>(openFolder());
  const [view, setView] = createSignal(0);
  const [viewTouched, setViewTouched] = createSignal(false);
  const [name, setName] = createSignal("");
  const [hide, setHide] = createSignal(false);

  const close = () => {
    setAddFeedOpen(false);
    setAddFeedInput("");
  };
  /** The view for a folder: its default, else what the feed suggests. */
  const viewFor = (id: number | null) =>
    (library.data && inherited(library.data, id, "default_view")) ?? preview()?.suggested_view ?? 0;
  const folderChanged = (id: number | null) => {
    setFolder(id);
    if (!viewTouched()) setView(viewFor(id));
  };

  const run = async (work: () => Promise<void>) => {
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
  const loadPreview = (url: string) =>
    run(async () => {
      const p = await unwrap(api.POST("/api/v1/discover/preview", { body: { url } }));
      setName("");
      setPreview(p);
      if (!viewTouched()) setView(viewFor(folder()));
    });
  const find = async () => {
    const value = input().trim();
    if (!value) return;
    setPreview(undefined);
    setCandidates(undefined);
    // A word is a search among RSSHub routes.
    if (rsshub() && isSearchWord(value)) {
      close();
      setDiscover({ tab: "rsshub", query: value });
      return;
    }
    let found: Schemas["FeedCandidate"][] = [];
    await run(async () => {
      found = await unwrap(api.POST("/api/v1/discover", { body: { input: value } }));
      if (found.length === 0) setError(t("feed.none_found"));
    });
    const first = found[0];
    if (found.length === 1 && first) await loadPreview(first.url);
    else if (found.length > 1) setCandidates(found);
  };
  const follow = (p: Preview) =>
    run(async () => {
      const sub = await unwrap(
        api.POST("/api/v1/subscriptions", {
          body: {
            url: p.url,
            folder_id: folder(),
            view_type: view(),
            title: name().trim() || null,
            hide_from_all: hide() ? true : null,
          },
        }),
      );
      // The preview's title until the first fetch names the feed (lu-chd).
      rememberFeedTitle(sub.feed_id, p.title);
      await qc.invalidateQueries({ queryKey: keys.library });
      close();
      navigate(`/feed/${sub.feed_id}`);
      toast({
        title: t("feed.following", { name: sub.title === sub.url ? p.title || sub.title : sub.title }),
      });
    });

  // Opened with an address (Discover, a `feed:` link): look it up at once.
  onMount(() => {
    if (input().trim()) void find();
  });

  return (
    <Dialog open onClose={close} title={t("feed.add")} class="add-feed-dialog">
      <form
        class="stack"
        onSubmit={(e) => {
          e.preventDefault();
          void find();
        }}
      >
        <div class="field">
          <label>
            {t("feed.address")}
            <input
              name="input"
              type="text"
              inputmode="url"
              autocomplete="off"
              spellcheck={false}
              placeholder="https://example.com"
              value={input()}
              onInput={(e) => setInput(e.currentTarget.value)}
              required
              autofocus
              aria-describedby="feed-address-hint"
            />
          </label>
          <small class="muted" id="feed-address-hint">
            {rsshub() ? t("feed.address_hint_rsshub") : t("feed.address_hint")}
          </small>
        </div>
        <button class="button" type="submit" disabled={busy()}>
          {busy() && !preview() ? t("status.loading") : t("feed.find")}
        </button>
      </form>
      <Show when={!candidates() && !preview()}>
        <p class="muted small">
          {t("discover.no_feed")}{" "}
          <button
            type="button"
            class="link-button"
            onClick={() => {
              close();
              setDiscover({ tab: rsshub() ? "rsshub" : "scrape" });
            }}
          >
            {t("discover.open")}
          </button>
        </p>
      </Show>
      <Show when={!preview() && candidates()?.length}>
        <fieldset class="candidates">
          <legend>{t("feed.choose")}</legend>
          <For each={candidates()}>
            {(c) => (
              <button
                type="button"
                class="choice cell"
                disabled={busy()}
                onClick={() => void loadPreview(c.url)}
              >
                <span>
                  <strong>{c.title || hostOf(c.url)}</strong>
                  <small class="muted">{c.url}</small>
                </span>
              </button>
            )}
          </For>
        </fieldset>
      </Show>
      <Show when={preview()}>
        {(p) => (
          <div class="feed-preview">
            <div class="feed-preview-head">
              <Show when={p().image && safeUrl(p().image)}>
                {(src) => (
                  <img
                    src={imageSrc(src())}
                    alt=""
                    loading="lazy"
                    onError={(e) => {
                      e.currentTarget.hidden = true;
                    }}
                  />
                )}
              </Show>
              <div>
                <h3>{p().title || hostOf(p().url)}</h3>
                <p class="muted small">
                  {[
                    hostOf(p().site_url ?? p().url),
                    t("feed.preview_entries", { n: p().entry_count }),
                    p().updates_per_week != null
                      ? t("feed.preview_rate", { n: perWeekLabel(p().updates_per_week ?? 0) })
                      : undefined,
                  ]
                    .filter(Boolean)
                    .join(" · ")}
                </p>
              </div>
            </div>
            <Show when={p().description}>
              <p class="feed-preview-desc">{p().description}</p>
            </Show>
            <Show when={p().recent.length > 0}>
              <ul class="feed-preview-recent" aria-label={t("feed.recent")}>
                <For each={p().recent}>
                  {(r) => (
                    <li>
                      <span>{r.title || t("entry.untitled")}</span>
                      <Show when={r.published_at}>
                        {(at) => <time class="muted small">{relativeTime(at())}</time>}
                      </Show>
                    </li>
                  )}
                </For>
              </ul>
            </Show>
            <Show
              when={p().subscribed_feed_id == null}
              fallback={
                <div class="row">
                  <p class="muted">{t("feed.already_following")}</p>
                  <button
                    type="button"
                    class="button primary"
                    onClick={() => {
                      close();
                      navigate(`/feed/${p().subscribed_feed_id}`);
                    }}
                  >
                    {t("feed.open_it")}
                  </button>
                </div>
              }
            >
              <form
                class="stack"
                onSubmit={(e) => {
                  e.preventDefault();
                  void follow(p());
                }}
              >
                <label>
                  {t("feed.title")}
                  <input
                    name="title"
                    type="text"
                    maxLength={300}
                    placeholder={p().title ?? ""}
                    value={name()}
                    onInput={(e) => setName(e.currentTarget.value)}
                  />
                </label>
                <label>
                  {t("folder.label")}
                  <FolderSelect name="folder" value={folder()} onChange={folderChanged} />
                </label>
                <label>
                  {t("view.label")}
                  <select
                    name="view"
                    onChange={(e) => {
                      setViewTouched(true);
                      setView(Number(e.currentTarget.value));
                    }}
                  >
                    <For each={VIEW_KEYS}>
                      {(key, i) => (
                        <option value={i()} selected={i() === view()}>
                          {t(key)}
                          {i() === p().suggested_view ? ` · ${t("feed.suggested")}` : ""}
                        </option>
                      )}
                    </For>
                  </select>
                </label>
                <label class="check">
                  <input
                    type="checkbox"
                    checked={hide()}
                    onChange={(e) => setHide(e.currentTarget.checked)}
                  />
                  <span>
                    {t("setting.hide_from_all")}
                    <small class="muted"> · {t("setting.hide_from_all_feed_hint")}</small>
                  </span>
                </label>
                <button class="button primary" type="submit" disabled={busy()}>
                  {t("feed.subscribe")}
                </button>
              </form>
            </Show>
          </div>
        )}
      </Show>
      <FormStatus error={error()} />
    </Dialog>
  );
}
