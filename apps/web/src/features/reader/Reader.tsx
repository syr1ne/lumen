import { createQuery, useQueryClient } from "@tanstack/solid-query";
import { createEffect, createSignal, on, Show } from "solid-js";
import { api, type Entry, unwrap } from "../../api/client";
import { fetchEntry, keys, setEntryState } from "../../api/queries";
import { Icon } from "../../components/Icon";
import { Spinner } from "../../components/Spinner";
import { dateTime, t } from "../../i18n";
import { errorText } from "../../lib/errors";
import { markReadOnOpen } from "../../lib/prefs";
import type { ReaderState } from "../layout/state";
import { openLightbox } from "../media/Lightbox";
import { audioOf, hasTranscript, imageSrc, videoOf } from "../media/media";
import { episode, play, playing } from "../media/player";
import { TranscriptView } from "../media/Transcript";

/**
 * Clicks inside the article: an image opens the lightbox with all of the
 * article's images; a link opens in a new tab (the desktop shell sends it
 * to the system browser).
 */
function articleClick(e: MouseEvent) {
  const target = e.target as HTMLElement;
  const img = target.closest("img");
  if (img && !target.closest("a")) {
    const body = img.closest(".article-body");
    const all = [...(body?.querySelectorAll("img") ?? [])].map((i) => i.dataset.src ?? i.src);
    openLightbox(all, all.indexOf(img.dataset.src ?? img.src));
    return;
  }
  const a = target.closest("a");
  if (!a?.href || a.href.startsWith("javascript:")) return;
  e.preventDefault();
  window.open(a.href, "_blank", "noopener,noreferrer");
}

/**
 * Article images load through the server when people ask for it (and for
 * `http:` images on `https:`); the original address stays in `data-src`
 * for the lightbox.
 */
function routeImages(body: HTMLElement) {
  for (const img of body.querySelectorAll("img")) {
    const original = img.getAttribute("src");
    if (!original) continue;
    const src = imageSrc(original);
    if (src !== original) {
      img.dataset.src = original;
      img.removeAttribute("srcset");
      img.src = src;
    }
    img.loading = "lazy";
    img.referrerPolicy = "no-referrer";
  }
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
  let body: HTMLDivElement | undefined;
  // Full text: shown instead of the feed's text once fetched; per opening.
  const [showFull, setShowFull] = createSignal(false);
  const [fullBusy, setFullBusy] = createSignal(false);
  const [fullError, setFullError] = createSignal<string>();
  createEffect(
    on(
      () => props.state.selectedId(),
      () => {
        setShowFull(false);
        setFullError(undefined);
      },
    ),
  );
  // Route images after each render of the article (entry, or full text).
  createEffect(
    on(
      () => [query.data?.id, query.data?.content_html, query.data?.content_full, showFull()],
      () => queueMicrotask(() => body && routeImages(body)),
    ),
  );
  const loadFull = async (id: number) => {
    if (query.data?.content_full) {
      setShowFull(true);
      return;
    }
    setFullBusy(true);
    setFullError(undefined);
    try {
      const entry = await unwrap(api.POST("/api/v1/entries/{id}/fulltext", { params: { path: { id } } }));
      qc.setQueryData(keys.entry(id), entry);
      setShowFull(true);
    } catch (err) {
      setFullError(t("reader.full_text_failed", { detail: errorText(err) }));
    } finally {
      setFullBusy(false);
    }
  };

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
                <Show when={e().hidden_at}>
                  <p class="hidden-note">
                    {t("reader.hidden")}{" "}
                    <button
                      type="button"
                      class="button small"
                      onClick={() =>
                        void setEntryState(qc, [e().id], { hidden: false })
                          .then(() => qc.invalidateQueries({ queryKey: keys.entry(e().id) }))
                          .catch((err) => alert(errorText(err)))
                      }
                    >
                      {t("reader.unhide")}
                    </button>
                  </p>
                </Show>
                <EntryMedia entry={e()} />
                <p class="article-byline muted">
                  <Show when={e().author}>
                    <span>{e().author}</span>
                    {" · "}
                  </Show>
                  <time dateTime={e().published_at ?? e().sort_at}>
                    {dateTime(e().published_at ?? e().sort_at)}
                  </time>
                </p>
                <Show when={e().url}>
                  <div class="article-tools">
                    <button
                      type="button"
                      class="toggle"
                      aria-pressed={showFull()}
                      disabled={fullBusy()}
                      onClick={() => (showFull() ? setShowFull(false) : void loadFull(e().id))}
                    >
                      <Icon name="text" size={14} />{" "}
                      {showFull() ? t("reader.show_feed_text") : t("reader.show_full_text")}
                    </button>
                    <Show when={fullBusy()}>
                      <Spinner label={t("status.loading")} />
                    </Show>
                  </div>
                </Show>
                <Show when={fullError()}>
                  <p class="form-error" role="alert">
                    {fullError()}
                  </p>
                </Show>
                {/* Feed HTML is sanitised on the server before storage, and the CSP blocks scripts. */}
                {/* biome-ignore lint/a11y/noStaticElementInteractions: delegates clicks on the article's own links (keyboard activation fires click too). */}
                {/* biome-ignore lint/a11y/useKeyWithClickEvents: as above. */}
                <div
                  class="article-body"
                  onClick={articleClick}
                  ref={body}
                  innerHTML={
                    (showFull() ? e().content_full : null) ??
                    e().content_html ??
                    (e().summary ? `<p>${escapeHtml(e().summary ?? "")}</p>` : "")
                  }
                />
                <Show when={hasTranscript(e())}>
                  <TranscriptView entryId={e().id} onPlay={() => playEntry(e())} />
                </Show>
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

function playEntry(e: Entry) {
  const audio = audioOf(e);
  if (audio) play({ entryId: e.id, title: e.title ?? "", feedTitle: e.feed_title, src: audio.url });
}

/** A video player or the episode's play button, above the text. */
function EntryMedia(props: { entry: Entry }) {
  const video = () => videoOf(props.entry);
  const audio = () => audioOf(props.entry);
  const isPlaying = () => playing() && episode()?.entryId === props.entry.id;
  return (
    <>
      <Show when={video()}>
        {(v) => {
          const current = v();
          return "embed" in current ? (
            <div class="video-frame">
              <iframe
                src={current.embed}
                title={props.entry.title ?? ""}
                allow="autoplay; encrypted-media; picture-in-picture; fullscreen"
                referrerpolicy="strict-origin-when-cross-origin"
                allowfullscreen
              />
            </div>
          ) : (
            // biome-ignore lint/a11y/useMediaCaption: feeds don't provide caption tracks for their videos.
            <video
              class="video-file"
              controls
              preload="metadata"
              src={current.src}
              poster={current.poster ? imageSrc(current.poster) : undefined}
            />
          );
        }}
      </Show>
      <Show when={!video() && audio()}>
        <button type="button" class="button primary episode-play" onClick={() => playEntry(props.entry)}>
          <Icon name={isPlaying() ? "pause" : "play"} filled />{" "}
          {isPlaying() ? t("player.pause") : t("player.play_episode")}
        </button>
      </Show>
    </>
  );
}
