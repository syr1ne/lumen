// A shared list's public page (/l/:slug, the random link or the address
// its owner chose): no sign-in needed. Shows the list's picture, feeds and
// recent entries, with ways to follow it from anywhere (RSS, JSON Feed,
// OPML). Loaded only when someone opens a shared list.

import { A, useParams } from "@solidjs/router";
import { createInfiniteQuery, createQuery } from "@tanstack/solid-query";
import { createSignal, For, Match, Show, Switch } from "solid-js";
import { ApiError, api, unwrap } from "../../api/client";
import { fetchSession, keys } from "../../api/queries";
import { Spinner } from "../../components/Spinner";
import { relativeTime, t } from "../../i18n";
import { errorText } from "../../lib/errors";
import { safeUrl } from "../../lib/html";

export function PublicList() {
  const params = useParams<{ slug: string }>();
  const query = createInfiniteQuery(() => ({
    queryKey: keys.publicList(params.slug),
    queryFn: ({ pageParam }) =>
      unwrap(
        api.GET("/api/v1/public/lists/{slug}", {
          params: { path: { slug: params.slug }, query: pageParam ? { cursor: pageParam } : {} },
        }),
      ),
    initialPageParam: undefined as string | undefined,
    getNextPageParam: (last) => last.next_cursor ?? undefined,
    retry: false,
  }));
  // Whether the visitor is signed in here (decides "follow" vs "sign in").
  const session = createQuery(() => ({ queryKey: keys.session, queryFn: fetchSession, retry: false }));
  const [report, setReport] = createSignal<string>();
  const first = () => query.data?.pages[0];
  const entries = () => query.data?.pages.flatMap((p) => p.entries) ?? [];
  // Files by the address the owner chose, when there is one.
  const base = () => `/api/v1/public/lists/${encodeURIComponent(first()?.address ?? params.slug)}`;
  const followAll = async () => {
    try {
      const r = await unwrap(
        api.POST("/api/v1/public/lists/{slug}/subscribe", { params: { path: { slug: params.slug } } }),
      );
      setReport(t("public.followed", { added: r.added, existing: r.existing, failed: r.failed.length }));
    } catch (err) {
      setReport(errorText(err));
    }
  };
  return (
    <main class="public-page">
      <Switch>
        <Match when={query.isPending}>
          <div class="pane-center">
            <Spinner label={t("status.loading")} />
          </div>
        </Match>
        <Match when={query.isError}>
          <div class="pane-center">
            <p>
              {query.error instanceof ApiError && query.error.status === 404
                ? t("public.not_found")
                : errorText(query.error)}
            </p>
          </div>
        </Match>
        <Match when={first()}>
          {(list) => (
            <>
              <header class="public-head" classList={{ "with-image": !!safeUrl(list().image_url) }}>
                <Show when={safeUrl(list().image_url)}>
                  {(src) => <img class="public-image" src={src()} alt="" referrerpolicy="no-referrer" />}
                </Show>
                <p class="muted small">{t("public.title")}</p>
                <h1>{list().title}</h1>
                <Show when={list().description}>
                  <p>{list().description}</p>
                </Show>
                <div class="row">
                  <Show
                    when={session.data}
                    fallback={
                      <A class="button primary" href="/login">
                        {t("public.sign_in_to_follow")}
                      </A>
                    }
                  >
                    <button type="button" class="button primary" onClick={() => void followAll()}>
                      {t("public.follow_all")}
                    </button>
                  </Show>
                  {/* rel="external": the router must not handle these (they're API files). */}
                  <a class="button" href={`${base()}/feed.xml`} rel="noopener external" target="_blank">
                    {t("public.rss")}
                  </a>
                  <a class="button" href={`${base()}/feed.json`} rel="noopener external" target="_blank">
                    {t("public.json_feed")}
                  </a>
                  <a class="button" href={`${base()}/opml`} download="list.opml" rel="external">
                    {t("public.opml")}
                  </a>
                </div>
                <Show when={report()}>
                  <p role="status">{report()}</p>
                </Show>
              </header>
              <section>
                <h2>{t("public.feeds")}</h2>
                <ul class="public-feeds">
                  <For each={list().feeds}>
                    {(f) => (
                      <li>
                        <Show when={safeUrl(f.site_url)} fallback={<span>{f.title}</span>}>
                          {(url) => (
                            <a href={url()} target="_blank" rel="noopener noreferrer">
                              {f.title}
                            </a>
                          )}
                        </Show>
                        <Show when={f.feed_url}>
                          <small class="muted"> · {f.feed_url}</small>
                        </Show>
                      </li>
                    )}
                  </For>
                </ul>
              </section>
              <section>
                <h2>{t("public.recent")}</h2>
                <ul class="public-entries">
                  <For each={entries()}>
                    {(e) => (
                      <li>
                        <Show
                          when={safeUrl(e.url)}
                          fallback={<strong>{e.title || t("entry.untitled")}</strong>}
                        >
                          {(url) => (
                            <a href={url()} target="_blank" rel="noopener noreferrer">
                              <strong>{e.title || t("entry.untitled")}</strong>
                            </a>
                          )}
                        </Show>
                        <small class="muted">
                          {e.feed_title}
                          {e.published_at ? ` · ${relativeTime(e.published_at)}` : ""}
                        </small>
                        <Show when={e.summary}>
                          <p>{e.summary}</p>
                        </Show>
                      </li>
                    )}
                  </For>
                </ul>
                <Show when={query.hasNextPage}>
                  <button
                    type="button"
                    class="button"
                    disabled={query.isFetchingNextPage}
                    onClick={() => void query.fetchNextPage()}
                  >
                    {t("public.more")}
                  </button>
                </Show>
              </section>
              <footer class="muted small">{t("public.made_with")}</footer>
            </>
          )}
        </Match>
      </Switch>
    </main>
  );
}

export default PublicList;
