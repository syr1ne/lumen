// Discover: browse the RSSHub route catalogue (search, language, categories,
// a form for a route's parameters), follow a shared list, or turn a web
// page without a feed into one (page to feed). Loaded on first use.

import { useNavigate } from "@solidjs/router";
import { createQuery, keepPreviousData, useQueryClient } from "@tanstack/solid-query";
import { createEffect, createMemo, createSignal, For, Match, onCleanup, Show, Switch } from "solid-js";
import { api, type Schemas, unwrap } from "../../api/client";
import { keys, useMeta } from "../../api/queries";
import { Dialog } from "../../components/Dialog";
import { FormStatus } from "../../components/FormStatus";
import { toast } from "../../components/Toasts";
import { type Key, relativeTime, t } from "../../i18n";
import { errorText } from "../../lib/errors";
import { safeUrl } from "../../lib/html";
import { discoverLang, setDiscoverLang } from "../../lib/prefs";
import { VIEW_KEYS } from "../layout/state";
import { type DiscoverTab, discover, setAddFeedInput, setAddFeedOpen, setDiscover } from "../layout/ui";
import { FolderSelect } from "../library/LibraryDialogs";
import { hostOf } from "./AddFeed";
import { fillRoute, listFeedAddress, type Route, routeDocsUrl } from "./logic";
import { OpmlImport } from "./OpmlImport";

const TABS: { id: DiscoverTab; label: Key }[] = [
  { id: "rsshub", label: "discover.tab_rsshub" },
  { id: "list", label: "discover.tab_list" },
  { id: "scrape", label: "discover.tab_scrape" },
];

const LANGS: { id: string; label: Key }[] = [
  { id: "all", label: "discover.lang_all" },
  { id: "en", label: "discover.lang_en" },
  { id: "zh", label: "discover.lang_zh" },
  { id: "ja", label: "discover.lang_ja" },
  { id: "fr", label: "discover.lang_fr" },
  { id: "de", label: "discover.lang_de" },
];

/** Opens the add-feed dialog on an address (it previews it at once). */
function previewAndFollow(url: string) {
  setDiscover(undefined);
  setAddFeedInput(url);
  setAddFeedOpen(true);
}

export default function Discover() {
  const tab = () => discover()?.tab ?? "rsshub";
  return (
    <Dialog open onClose={() => setDiscover(undefined)} title={t("discover.title")} class="discover-dialog">
      <div class="cells discover-tabs" role="tablist" aria-label={t("discover.title")}>
        <For each={TABS}>
          {(x) => (
            <button
              type="button"
              role="tab"
              class="cell"
              aria-selected={tab() === x.id}
              onClick={() => setDiscover({ tab: x.id })}
            >
              {t(x.label)}
            </button>
          )}
        </For>
      </div>
      <div role="tabpanel" class="discover-pane">
        <Switch>
          <Match when={tab() === "rsshub"}>
            <RsshubBrowser initial={discover()?.query ?? ""} />
          </Match>
          <Match when={tab() === "list"}>
            <FollowList />
          </Match>
          <Match when={tab() === "scrape"}>
            <PageToFeed />
          </Match>
        </Switch>
      </div>
    </Dialog>
  );
}

function RsshubBrowser(props: { initial: string }) {
  const meta = useMeta();
  const enabled = () => meta.data?.features.includes("rsshub") === true;
  const [q, setQ] = createSignal(props.initial);
  // Typing doesn't send a request per key.
  const [query, setQuery] = createSignal(props.initial);
  createEffect(() => {
    const value = q();
    const timer = setTimeout(() => setQuery(value), 250);
    onCleanup(() => clearTimeout(timer));
  });
  const [category, setCategory] = createSignal("");
  const [picked, setPicked] = createSignal<Route>();
  const routes = createQuery(() => ({
    queryKey: ["rsshub-routes", query().trim(), category(), discoverLang()],
    queryFn: () =>
      unwrap(
        api.GET("/api/v1/rsshub/routes", {
          params: {
            query: {
              q: query().trim(),
              lang: discoverLang(),
              limit: 100,
              ...(category() ? { category: category() } : {}),
            },
          },
        }),
      ),
    enabled: enabled(),
    staleTime: 300_000,
    placeholderData: keepPreviousData,
  }));
  return (
    <Show when={enabled()} fallback={<p class="muted">{t("discover.rsshub_off")}</p>}>
      <div class="discover-tools">
        <input
          type="search"
          value={q()}
          placeholder={t("discover.search_routes")}
          aria-label={t("discover.search_routes")}
          onInput={(e) => {
            setQ(e.currentTarget.value);
            setPicked(undefined);
          }}
        />
        <select
          aria-label={t("discover.language")}
          onChange={(e) => {
            setDiscoverLang(e.currentTarget.value);
            setPicked(undefined);
          }}
        >
          <For each={LANGS}>
            {(l) => (
              <option value={l.id} selected={discoverLang() === l.id}>
                {t(l.label)}
              </option>
            )}
          </For>
        </select>
      </div>
      <Switch>
        <Match when={routes.isError}>
          <FormStatus error={errorText(routes.error)} />
          <p class="muted small">{t("discover.rsshub_failed_hint")}</p>
        </Match>
        <Match when={!routes.data}>
          <p class="muted">{t("discover.loading_routes")}</p>
        </Match>
        <Match when={routes.data}>
          {(r) => (
            <>
              <fieldset class="discover-chips">
                <legend>{t("discover.categories")}</legend>
                <button
                  type="button"
                  class="toggle"
                  aria-pressed={category() === ""}
                  onClick={() => setCategory("")}
                >
                  {t("discover.all_categories")}
                </button>
                <For each={r().categories.slice(0, 24)}>
                  {(c) => (
                    <button
                      type="button"
                      class="toggle"
                      aria-pressed={category() === c.name}
                      onClick={() => {
                        setCategory(category() === c.name ? "" : c.name);
                        setPicked(undefined);
                      }}
                    >
                      {c.name} <span class="count">{c.count}</span>
                    </button>
                  )}
                </For>
              </fieldset>
              <p class="label" aria-live="polite">
                {r().total > r().routes.length
                  ? t("discover.routes_shown", { n: r().total, shown: r().routes.length })
                  : t("discover.routes", { n: r().total })}
              </p>
              <div class="route-browser">
                <ul class="route-list">
                  <For each={r().routes}>
                    {(route) => (
                      <li>
                        <button
                          type="button"
                          class="route-item"
                          aria-pressed={picked()?.path === route.path}
                          onClick={() => setPicked(route)}
                        >
                          <span>
                            {route.namespace_name} · {route.name}
                          </span>
                          <code>{route.path}</code>
                        </button>
                      </li>
                    )}
                  </For>
                </ul>
                <Show when={picked()} keyed>
                  {(route) => <RouteForm route={route} />}
                </Show>
              </div>
            </>
          )}
        </Match>
      </Switch>
    </Show>
  );
}

function RouteForm(props: { route: Route }) {
  const params = () => props.route.params ?? [];
  const [values, setValues] = createSignal<Record<string, string>>(
    Object.fromEntries(params().map((p) => [p.name, p.default ?? ""])),
  );
  const built = createMemo(() => fillRoute(props.route.path, values()));
  const set = (name: string, v: string) => setValues({ ...values(), [name]: v });
  return (
    <form
      class="route-form stack"
      aria-label={props.route.name}
      onSubmit={(e) => {
        e.preventDefault();
        const url = built();
        if (url) previewAndFollow(url);
      }}
    >
      <h3>
        {props.route.namespace_name} · {props.route.name}
      </h3>
      <Show when={props.route.description}>
        <p class="muted small">{props.route.description}</p>
      </Show>
      <For each={params()}>
        {(p) => (
          <label>
            <span>
              {p.name}
              {p.required ? " *" : ""}
            </span>
            <Show
              when={(p.options ?? []).length > 0}
              fallback={
                <input
                  type="text"
                  required={p.required}
                  placeholder={p.default ?? ""}
                  value={values()[p.name] ?? ""}
                  onInput={(e) => set(p.name, e.currentTarget.value)}
                />
              }
            >
              <select onChange={(e) => set(p.name, e.currentTarget.value)}>
                <option value="">{t("discover.param_default")}</option>
                <For each={p.options}>
                  {(o) => (
                    <option value={o.value} selected={values()[p.name] === o.value}>
                      {o.label}
                    </option>
                  )}
                </For>
              </select>
            </Show>
            <Show when={p.description}>
              <small class="muted">{p.description}</small>
            </Show>
          </label>
        )}
      </For>
      <Show when={props.route.example}>
        <p class="muted small">
          {t("discover.example")} <code>{props.route.example}</code>
        </p>
      </Show>
      <p class="route-preview">
        <code>{built() ?? t("discover.fill_required")}</code>
      </p>
      <p class="muted small">
        <Show when={(props.route.maintainers ?? []).length > 0}>
          {t("discover.maintainers", { names: (props.route.maintainers ?? []).join(", ") })}{" "}
        </Show>
        <a href={routeDocsUrl(props.route)} target="_blank" rel="noopener noreferrer">
          {t("discover.docs")}
        </a>
      </p>
      <button type="submit" class="button primary" disabled={!built()}>
        {t("discover.preview_follow")}
      </button>
    </form>
  );
}

function FollowList() {
  const [url, setUrl] = createSignal("");
  const [importing, setImporting] = createSignal<string>();
  const feed = () => listFeedAddress(url());
  return (
    <div class="stack">
      <p class="muted">{t("discover.list_hint")}</p>
      <form
        class="stack"
        onSubmit={(e) => {
          e.preventDefault();
          if (url().trim()) setImporting(url().trim());
        }}
      >
        <label>
          {t("discover.list_address")}
          <input
            type="url"
            inputmode="url"
            placeholder="https://reader.example.com/l/…"
            value={url()}
            onInput={(e) => {
              setUrl(e.currentTarget.value);
              setImporting(undefined);
            }}
          />
        </label>
        <div class="row">
          <button
            type="button"
            class="button"
            disabled={!feed()}
            title={t("discover.follow_one_hint")}
            onClick={() => {
              const f = feed();
              if (f) previewAndFollow(f);
            }}
          >
            {t("discover.follow_one")}
          </button>
          <button
            type="submit"
            class="button primary"
            disabled={!url().trim()}
            title={t("discover.import_all_hint")}
          >
            {t("discover.import_all")}
          </button>
        </div>
      </form>
      <Show when={importing()} keyed>
        {(u) => <OpmlImport url={u} onDone={() => setDiscover(undefined)} />}
      </Show>
    </div>
  );
}

type ScrapeConfig = Schemas["ScrapeConfig"];

const SCRAPE_FIELDS: { key: keyof ScrapeConfig; label: Key; placeholder: string | Key }[] = [
  { key: "item", label: "scrape.item", placeholder: "article, li.post, .card" },
  { key: "title", label: "scrape.title", placeholder: "scrape.title_placeholder" },
  { key: "title_attr", label: "scrape.title_attr", placeholder: "title" },
  { key: "link", label: "scrape.link", placeholder: "scrape.link_placeholder" },
  { key: "link_attr", label: "scrape.link_attr", placeholder: "href" },
  { key: "description", label: "scrape.description", placeholder: "p.summary" },
  { key: "date", label: "scrape.date", placeholder: "time" },
  { key: "date_attr", label: "scrape.date_attr", placeholder: "datetime" },
  { key: "content", label: "scrape.content", placeholder: ".content" },
  { key: "encoding", label: "scrape.encoding", placeholder: "scrape.encoding_placeholder" },
];

function PageToFeed() {
  const qc = useQueryClient();
  const navigate = useNavigate();
  const [url, setUrl] = createSignal("");
  const [config, setConfig] = createSignal<ScrapeConfig>({
    item: "article",
    title: "h2",
    title_attr: "",
    link: "a",
    link_attr: "",
    description: "",
    description_attr: "",
    date: "",
    date_attr: "",
    content: "",
    encoding: "",
  });
  const [preview, setPreview] = createSignal<Schemas["ScrapePreview"]>();
  const [error, setError] = createSignal<string>();
  const [busy, setBusy] = createSignal(false);
  const [name, setName] = createSignal("");
  const [folder, setFolder] = createSignal<number | null>(null);
  const [view, setView] = createSignal(0);
  const edit = (key: keyof ScrapeConfig, v: string) => {
    setConfig({ ...config(), [key]: v });
    setPreview(undefined);
  };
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
  const runPreview = () =>
    run(async () => {
      setPreview(undefined);
      setPreview(
        await unwrap(api.POST("/api/v1/scrape/preview", { body: { url: url().trim(), config: config() } })),
      );
    });
  const follow = () =>
    run(async () => {
      const sub = await unwrap(
        api.POST("/api/v1/scrape/subscribe", {
          body: {
            url: url().trim(),
            config: config(),
            folder_id: folder(),
            view_type: view(),
            title: name().trim() || null,
          },
        }),
      );
      await qc.invalidateQueries({ queryKey: keys.library });
      setDiscover(undefined);
      navigate(`/feed/${sub.feed_id}`);
      toast({ title: t("feed.following", { name: sub.title }) });
    });
  const placeholder = (p: string) => (p.startsWith("scrape.") ? t(p as Key) : p);
  return (
    <div class="stack">
      <form
        class="stack"
        onSubmit={(e) => {
          e.preventDefault();
          void runPreview();
        }}
      >
        <p class="muted">{t("scrape.hint")}</p>
        <label>
          {t("scrape.page")}
          <input
            type="url"
            inputmode="url"
            required
            placeholder="https://example.com/news"
            value={url()}
            onInput={(e) => {
              setUrl(e.currentTarget.value);
              setPreview(undefined);
            }}
          />
        </label>
        <div class="scrape-grid">
          <For each={SCRAPE_FIELDS}>
            {(f) => (
              <label>
                {t(f.label)}
                <input
                  type="text"
                  spellcheck={false}
                  autocomplete="off"
                  required={f.key === "item"}
                  placeholder={placeholder(f.placeholder)}
                  value={config()[f.key]}
                  onInput={(e) => edit(f.key, e.currentTarget.value)}
                />
              </label>
            )}
          </For>
        </div>
        <button type="submit" class="button" disabled={busy() || !url().trim()}>
          {t("scrape.preview")}
        </button>
      </form>
      <FormStatus error={error()} />
      <Show when={preview()}>
        {(p) => (
          <form
            class="stack"
            aria-label={t("scrape.follow")}
            onSubmit={(e) => {
              e.preventDefault();
              void follow();
            }}
          >
            <p class="label" aria-live="polite">
              {p().title
                ? t("scrape.found_on", { n: p().total, page: p().title ?? "" })
                : t("scrape.found", { n: p().total })}
            </p>
            <ul class="feed-preview-recent scrape-items">
              <For each={p().items}>
                {(i) => (
                  <li>
                    <span>
                      {i.title || t("entry.untitled")}
                      <Show when={i.url && safeUrl(i.url)}>
                        <small class="muted"> · {hostOf(i.url)}</small>
                      </Show>
                    </span>
                    <Show when={i.published_at}>
                      {(at) => <time class="muted small">{relativeTime(at())}</time>}
                    </Show>
                  </li>
                )}
              </For>
            </ul>
            <label>
              {t("feed.title")}
              <input
                type="text"
                maxLength={300}
                placeholder={p().title ?? ""}
                value={name()}
                onInput={(e) => setName(e.currentTarget.value)}
              />
            </label>
            <label>
              {t("folder.label")}
              <FolderSelect name="folder" value={folder()} onChange={setFolder} />
            </label>
            <label>
              {t("view.label")}
              <select onChange={(e) => setView(Number(e.currentTarget.value))}>
                <For each={VIEW_KEYS}>
                  {(key, i) => (
                    <option value={i()} selected={i() === view()}>
                      {t(key)}
                    </option>
                  )}
                </For>
              </select>
            </label>
            <button type="submit" class="button primary" disabled={busy()}>
              {t("scrape.follow")}
            </button>
          </form>
        )}
      </Show>
    </div>
  );
}
