import { createQuery, useQueryClient } from "@tanstack/solid-query";
import { createEffect, on, Show } from "solid-js";
import type { Entry } from "../../api/client";
import { fetchEntry, keys, setEntryState } from "../../api/queries";
import { Icon } from "../../components/Icon";
import { Spinner } from "../../components/Spinner";
import { dateTime, t } from "../../i18n";
import { errorText } from "../../lib/errors";
import { markReadOnOpen } from "../../lib/prefs";
import type { ReaderState } from "../layout/state";

/** Opens article links in a new tab (the desktop shell sends them to the system browser). */
function externalLinks(e: MouseEvent) {
  const a = (e.target as HTMLElement).closest("a");
  if (!a?.href || a.href.startsWith("javascript:")) return;
  e.preventDefault();
  window.open(a.href, "_blank", "noopener,noreferrer");
}

export function toggleState(
  qc: ReturnType<typeof useQueryClient>,
  entry: Entry,
  flag: "read" | "starred" | "read_later",
) {
  const current =
    flag === "read" ? entry.read_at : flag === "starred" ? entry.starred_at : entry.read_later_at;
  return setEntryState(qc, [entry.id], { [flag]: !current }).catch((err) => alert(errorText(err)));
}

export function Reader(props: { state: ReaderState }) {
  const qc = useQueryClient();
  const query = createQuery(() => ({
    queryKey: keys.entry(props.state.selectedId() ?? 0),
    queryFn: () => fetchEntry(props.state.selectedId() ?? 0),
    enabled: props.state.selectedId() !== undefined,
  }));
  let scroller: HTMLDivElement | undefined;

  // Opening an unread entry marks it read (a setting), once per opening.
  createEffect(
    on(
      () => query.data?.id,
      (id) => {
        scroller?.scrollTo({ top: 0 });
        const entry = query.data;
        if (id !== undefined && entry && !entry.read_at && markReadOnOpen()) {
          void setEntryState(qc, [id], { read: true }).catch(() => {});
        }
      },
    ),
  );

  return (
    <section class="reader" aria-label={t("reader.label")}>
      <Show
        when={props.state.selectedId() !== undefined}
        fallback={
          <div class="pane-center muted">
            <p>{t("reader.nothing_open")}</p>
          </div>
        }
      >
        <header class="pane-head reader-tools">
          <button
            type="button"
            class="icon-button only-narrow-reader"
            aria-label={t("action.back")}
            onClick={() => props.state.close()}
          >
            <Icon name="back" />
          </button>
          <Show when={query.data}>
            {(e) => (
              <div class="tool-group">
                <button
                  type="button"
                  class="icon-button"
                  aria-pressed={!!e().read_at}
                  aria-label={e().read_at ? t("entry.mark_unread") : t("entry.mark_read")}
                  title={e().read_at ? t("entry.mark_unread") : t("entry.mark_read")}
                  onClick={() => void toggleState(qc, e(), "read")}
                >
                  <Icon name={e().read_at ? "circle" : "check"} />
                </button>
                <button
                  type="button"
                  class="icon-button"
                  aria-pressed={!!e().starred_at}
                  aria-label={e().starred_at ? t("entry.unstar") : t("entry.star")}
                  title={e().starred_at ? t("entry.unstar") : t("entry.star")}
                  onClick={() => void toggleState(qc, e(), "starred")}
                >
                  <Icon name="star" filled={!!e().starred_at} />
                </button>
                <button
                  type="button"
                  class="icon-button"
                  aria-pressed={!!e().read_later_at}
                  aria-label={e().read_later_at ? t("entry.remove_later") : t("entry.read_later")}
                  title={e().read_later_at ? t("entry.remove_later") : t("entry.read_later")}
                  onClick={() => void toggleState(qc, e(), "read_later")}
                >
                  <Icon name="bookmark" filled={!!e().read_later_at} />
                </button>
                <Show when={e().url}>
                  <a
                    class="icon-button"
                    href={e().url ?? ""}
                    target="_blank"
                    rel="noopener noreferrer"
                    aria-label={t("entry.open_original")}
                    title={t("entry.open_original")}
                  >
                    <Icon name="external" />
                  </a>
                </Show>
              </div>
            )}
          </Show>
        </header>
        <div class="reader-scroll" ref={scroller}>
          <Show when={query.isPending}>
            <div class="pane-center">
              <Spinner label={t("status.loading")} />
            </div>
          </Show>
          <Show when={query.isError}>
            <div class="pane-center">
              <p role="alert">{errorText(query.error)}</p>
            </div>
          </Show>
          <Show when={query.data}>
            {(e) => (
              <article class="article">
                <p class="article-feed">{e().feed_title}</p>
                <h1 class="article-title">
                  <Show when={e().url} fallback={e().title || t("entry.untitled")}>
                    <a href={e().url ?? ""} target="_blank" rel="noopener noreferrer">
                      {e().title || t("entry.untitled")}
                    </a>
                  </Show>
                </h1>
                <p class="article-byline muted">
                  <Show when={e().author}>
                    <span>{e().author}</span>
                    {" · "}
                  </Show>
                  <time dateTime={e().published_at ?? e().sort_at}>
                    {dateTime(e().published_at ?? e().sort_at)}
                  </time>
                </p>
                {/* Feed HTML is sanitised on the server before storage, and the CSP blocks scripts. */}
                {/* biome-ignore lint/a11y/noStaticElementInteractions: delegates clicks on the article's own links (keyboard activation fires click too). */}
                {/* biome-ignore lint/a11y/useKeyWithClickEvents: as above. */}
                <div
                  class="article-body"
                  onClick={externalLinks}
                  innerHTML={
                    e().content_html ?? (e().summary ? `<p>${escapeHtml(e().summary ?? "")}</p>` : "")
                  }
                />
              </article>
            )}
          </Show>
        </div>
      </Show>
    </section>
  );
}

function escapeHtml(s: string): string {
  return s.replace(/[&<>"']/g, (c) => `&#${c.charCodeAt(0)};`);
}
