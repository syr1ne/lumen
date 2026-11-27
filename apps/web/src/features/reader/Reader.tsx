import { createQuery, useQueryClient } from "@tanstack/solid-query";
import { createEffect, createMemo, createSignal, For, lazy, Match, on, Show, Switch } from "solid-js";
import { api, type Entry, unwrap } from "../../api/client";
import { fetchEntry, keys, setEntryState, toggleEntryFlag } from "../../api/queries";
import { FormStatus } from "../../components/FormStatus";
import { Icon } from "../../components/Icon";
import { Spinner } from "../../components/Spinner";
import { Spot } from "../../components/Spot";
import { toastError } from "../../components/Toasts";
import { dateTime, t } from "../../i18n";
import { errorText } from "../../lib/errors";
import { safeUrl, textParagraph } from "../../lib/html";
import { autoplayVideo, markReadOnOpen } from "../../lib/prefs";
import { currentRules, highlightDom } from "../../lib/spotlight";
import { provideCommand } from "../commands/handlers";
import { AskAi } from "../layout/Chrome";
import type { ReaderState } from "../layout/state";
import { feedHtmlClick, prepareHtml } from "../media/article";
import { audioOf, bodyHasVideo, clock, hasTranscript, imageSrc, thumbnailOf, videoOf } from "../media/media";
import { ensurePlayback, playbackOf, resumeAt } from "../media/playback";
import { episode, playEntry, playing } from "../media/player";
import { takeOpenMode, WebsiteNotice } from "../rules/openMode";
import { READER_TOOLS, shownTools } from "./tools";

const WIDE = new Set(READER_TOOLS.filter((x) => x.wide).map((x) => x.id));

// Loaded with the first transcript shown.
const TranscriptView = lazy(() => import("../media/Transcript"));

export function Reader(props: { state: ReaderState }) {
  const qc = useQueryClient();
  const query = createQuery(() => ({
    queryKey: keys.entry(props.state.selectedId() ?? 0),
    queryFn: () => fetchEntry(props.state.selectedId() ?? 0),
    enabled: props.state.selectedId() !== undefined,
  }));
  let scroller: HTMLDivElement | undefined;
  const leadTools = createMemo(() => shownTools().filter((id) => WIDE.has(id)));
  const iconTools = createMemo(() => shownTools().filter((id) => !WIDE.has(id)));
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
  // The article's HTML as a string, so the body is only replaced when the
  // text itself changes (not when the entry is starred or refetched):
  // embedded videos keep playing and selections survive.
  const html = createMemo(() => {
    const e = query.data;
    if (!e) return "";
    return prepareHtml(
      (showFull() ? e.content_full : null) ?? e.content_html ?? (e.summary ? textParagraph(e.summary) : ""),
    );
  });
  // The body is set by hand so Spotlight can mark it; it is only replaced
  // when the text or the Spotlight rules change.
  const [body, setBody] = createSignal<HTMLDivElement>();
  createEffect(() => {
    const el = body();
    const content = html();
    const rules = currentRules();
    if (!el) return;
    el.innerHTML = content;
    highlightDom(rules, el);
  });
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

  // The `f` key: the same toggle as the full-text button.
  provideCommand("entry.full_text", () => {
    const e = query.data;
    if (!e?.url || fullBusy()) return;
    if (showFull()) setShowFull(false);
    else void loadFull(e.id);
  });

  // A rule can ask to open an entry in full text or on its website.
  const [website, setWebsite] = createSignal(false);
  createEffect(
    on(
      () => query.data?.id,
      () => {
        setWebsite(false);
        const entry = query.data;
        if (!entry) return;
        const mode = takeOpenMode(entry);
        if (mode === "full_text") void loadFull(entry.id);
        else if (mode === "website") setWebsite(true);
      },
    ),
  );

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
          <Show when={leadTools().length > 0}>
            <div class="tool-group lead not-narrow">
              <For each={leadTools()}>
                {(id) => (
                  <Switch>
                    <Match when={id === "ai"}>
                      <AskAi />
                    </Match>
                    <Match when={id === "full_text" && query.data?.url}>
                      <button
                        type="button"
                        class="cell"
                        aria-pressed={showFull()}
                        aria-busy={fullBusy()}
                        disabled={fullBusy()}
                        onClick={() => {
                          const e = query.data;
                          if (!e) return;
                          if (showFull()) setShowFull(false);
                          else void loadFull(e.id);
                        }}
                      >
                        <Show when={fullBusy()} fallback={<Icon name="text" size={16} />}>
                          <Spinner label={t("status.loading")} />
                        </Show>
                        {showFull() ? t("reader.show_feed_text") : t("reader.show_full_text")}
                      </button>
                    </Match>
                  </Switch>
                )}
              </For>
            </div>
          </Show>
          <Show when={query.data}>
            {(e) => (
              <div class="tool-group">
                <For each={iconTools()}>
                  {(id) => (
                    <Switch>
                      <Match when={id === "read"}>
                        <button
                          type="button"
                          class="icon-button"
                          aria-pressed={!!e().read_at}
                          aria-label={e().read_at ? t("entry.mark_unread") : t("entry.mark_read")}
                          title={e().read_at ? t("entry.mark_unread") : t("entry.mark_read")}
                          onClick={() => void toggleEntryFlag(qc, e(), "read").catch(toastError)}
                        >
                          <Icon name={e().read_at ? "circle" : "check"} />
                        </button>
                      </Match>
                      <Match when={id === "star"}>
                        <button
                          type="button"
                          class="icon-button"
                          aria-pressed={!!e().starred_at}
                          aria-label={e().starred_at ? t("entry.unstar") : t("entry.star")}
                          title={e().starred_at ? t("entry.unstar") : t("entry.star")}
                          onClick={() => void toggleEntryFlag(qc, e(), "starred").catch(toastError)}
                        >
                          <Icon name="star" filled={!!e().starred_at} />
                        </button>
                      </Match>
                      <Match when={id === "later"}>
                        <button
                          type="button"
                          class="icon-button"
                          aria-pressed={!!e().read_later_at}
                          aria-label={e().read_later_at ? t("entry.remove_later") : t("entry.read_later")}
                          title={e().read_later_at ? t("entry.remove_later") : t("entry.read_later")}
                          onClick={() => void toggleEntryFlag(qc, e(), "read_later").catch(toastError)}
                        >
                          <Icon name="bookmark" filled={!!e().read_later_at} />
                        </button>
                      </Match>
                      <Match when={id === "open" && safeUrl(e().url)}>
                        {(url) => (
                          <a
                            class="icon-button"
                            href={url()}
                            target="_blank"
                            rel="noopener noreferrer"
                            aria-label={t("entry.open_original")}
                            title={t("entry.open_original")}
                          >
                            <Icon name="external" />
                          </a>
                        )}
                      </Match>
                    </Switch>
                  )}
                </For>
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
                <p class="article-feed label">{e().feed_title}</p>
                <h1 class="article-title">
                  <Show when={safeUrl(e().url)} fallback={<Spot text={e().title || t("entry.untitled")} />}>
                    {(url) => (
                      <a href={url()} target="_blank" rel="noopener noreferrer">
                        <Spot text={e().title || t("entry.untitled")} />
                      </a>
                    )}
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
                          .catch(toastError)
                      }
                    >
                      {t("reader.unhide")}
                    </button>
                  </p>
                </Show>
                <Show when={website()}>
                  <WebsiteNotice url={e().url} onDismiss={() => setWebsite(false)} />
                </Show>
                <EntryMedia entry={e()} bodyHtml={html()} />
                <p class="article-byline label">
                  <Show when={e().author}>
                    <span>{e().author}</span>
                  </Show>
                  <time dateTime={e().published_at ?? e().sort_at}>
                    {dateTime(e().published_at ?? e().sort_at)}
                  </time>
                </p>
                <Show when={e().url}>
                  <button
                    type="button"
                    class="toggle only-narrow-reader"
                    aria-pressed={showFull()}
                    disabled={fullBusy()}
                    onClick={() => (showFull() ? setShowFull(false) : void loadFull(e().id))}
                  >
                    <Icon name="text" size={14} />
                    {showFull() ? t("reader.show_feed_text") : t("reader.show_full_text")}
                  </button>
                </Show>
                <FormStatus error={fullError()} />
                {/* Feed HTML is sanitised on the server before storage, and the CSP blocks scripts. */}
                {/* biome-ignore lint/a11y/noStaticElementInteractions: delegates clicks on the article's own links (keyboard activation fires click too). */}
                {/* biome-ignore lint/a11y/useKeyWithClickEvents: as above. */}
                <div
                  class="article-body"
                  data-entry-id={e().id}
                  data-title={e().title ?? ""}
                  onClick={feedHtmlClick}
                  ref={setBody}
                />
                <Show when={hasTranscript(e())}>
                  <TranscriptView entryId={e().id} onPlay={(at) => playEntry(qc, e(), at)} />
                </Show>
              </article>
            )}
          </Show>
        </div>
      </Show>
    </section>
  );
}

/**
 * A video player above the text (unless the article already has one), or
 * the episode's header: artwork, facts, and Play / Resume.
 */
function EntryMedia(props: { entry: Entry; bodyHtml: string }) {
  const qc = useQueryClient();
  const video = () => (bodyHasVideo(props.bodyHtml) ? undefined : videoOf(props.entry, autoplayVideo()));
  const audio = () => audioOf(props.entry);
  return (
    <>
      <Show when={video()}>
        {(v) => {
          const current = v();
          return "embed" in current ? (
            <div class="video-frame">
              <iframe
                src={current.embed}
                title={props.entry.title || t("video.player")}
                allow="autoplay; encrypted-media; picture-in-picture; fullscreen"
                referrerpolicy="strict-origin-when-cross-origin"
                sandbox="allow-scripts allow-same-origin allow-popups allow-presentation"
                allowfullscreen
              />
            </div>
          ) : (
            // biome-ignore lint/a11y/useMediaCaption: feeds don't provide caption tracks for their videos.
            <video
              class="video-file"
              controls
              playsinline
              preload="metadata"
              autoplay={autoplayVideo()}
              src={current.src}
              poster={current.poster ? imageSrc(current.poster) : undefined}
            />
          );
        }}
      </Show>
      <Show when={!video() && audio()}>
        {(a) => (
          <EpisodeCard
            entry={props.entry}
            duration={a().duration}
            onPlay={() => playEntry(qc, props.entry)}
          />
        )}
      </Show>
    </>
  );
}

/** An episode's artwork, length, "Played" badge and Play / Resume button. */
function EpisodeCard(props: { entry: Entry; duration?: number | undefined; onPlay: () => void }) {
  void ensurePlayback();
  const current = () => episode()?.entryId === props.entry.id;
  const isPlaying = () => current() && playing();
  const saved = () => playbackOf(props.entry.id);
  const resume = () => resumeAt(saved(), props.duration);
  const label = () => {
    if (isPlaying()) return t("player.pause");
    if (current()) return t("player.resume");
    return resume() > 0 ? t("player.resume_from", { time: clock(resume()) }) : t("player.play_episode");
  };
  const length = () => props.duration ?? saved()?.duration;
  return (
    <div class="episode cells">
      <Show when={thumbnailOf(props.entry)}>
        {(src) => (
          <img
            class="episode-art"
            src={imageSrc(src())}
            alt=""
            referrerpolicy="no-referrer"
            onError={(e) => {
              e.currentTarget.style.display = "none";
            }}
          />
        )}
      </Show>
      <div class="episode-text">
        <p class="episode-facts label">
          <Show when={length()}>{(d) => <span>{clock(d())}</span>}</Show>
          <Show when={saved()?.completed}>
            <span class="badge">{t("player.played")}</span>
          </Show>
        </p>
        <button type="button" class="button primary episode-play" onClick={() => props.onPlay()}>
          <Icon name={isPlaying() ? "pause" : "play"} filled /> {label()}
        </button>
      </div>
    </div>
  );
}
