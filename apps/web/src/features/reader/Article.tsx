// One entry as an article: where it comes from (folder › feed, the link's
// host), its title, media, byline, contents, text, transcript, attachments
// and tags. The reader and quick look both show entries with this.

import { A } from "@solidjs/router";
import { useQueryClient } from "@tanstack/solid-query";
import {
  createEffect,
  createMemo,
  createSignal,
  createUniqueId,
  For,
  type JSX,
  on,
  onCleanup,
  Show,
  untrack,
} from "solid-js";
import type { Entry, Folder } from "../../api/client";
import { keys, setEntryState, transcriptQuery, useLibrary } from "../../api/queries";
import { Icon } from "../../components/Icon";
import { Spot } from "../../components/Spot";
import { toastError } from "../../components/Toasts";
import { tabKeys } from "../../components/tabs";
import { dateTime, t } from "../../i18n";
import { WAVES } from "../../lib/boxyWave";
import { createPresence } from "../../lib/boxyWave/solid";
import { safeUrl } from "../../lib/html";
import { lazyPart } from "../../lib/lazyPart";
import { codeHighlight } from "../../lib/prefs";
import { currentRules, highlightDom } from "../../lib/spotlight";
import { type HighlightActions, Highlights } from "../highlights/Highlights";
import { CATEGORY } from "../layout/categories";
import { feedHtmlClick } from "../media/article";
import { FRAME_AT, frameOf, frameSrc } from "../media/frame";
import { openLightbox } from "../media/gallery";
import {
  attachmentsOf,
  audioOf,
  bodyHasVideo,
  clock,
  columnSrc,
  galleryTileWidth,
  hasTranscript,
  imageSrc,
  isDirectVideo,
  readerGallery,
  readingColumnWidth,
  retryWithoutThumb,
  thumbnailOf,
  thumbSrc,
  videoOf,
} from "../media/media";
import { ensurePlayback, playbackOf, resumeAt } from "../media/playback";
import { episode, playEntry, playing } from "../media/player";
import {
  collectHeadings,
  currentHeading,
  deadAttachment,
  fileName,
  type Heading,
  hostOf,
  humanSize,
  TOC_MIN,
  untitledHeadline,
} from "./extras";
import { guardLink } from "./links";

// Loaded with the first transcript shown.
const TranscriptView = lazyPart(() => import("../media/Transcript"));
// Loaded with the first text selection on the page.
const SelectionBar = lazyPart(() => import("./SelectionBar"));
const [selecting, setSelecting] = createSignal(false);
if (typeof document !== "undefined") {
  const first = () => {
    if (document.getSelection()?.isCollapsed === false) {
      setSelecting(true);
      document.removeEventListener("selectionchange", first);
    }
  };
  document.addEventListener("selectionchange", first);
}

// The code highlighter loads with the first article that has code.
type Highlighter = typeof import("./highlight");
const [highlighter, setHighlighter] = createSignal<Highlighter>();
let loading = false;
function loadHighlighter(): void {
  if (loading) return;
  loading = true;
  import("./highlight")
    .then((m) => setHighlighter(() => m))
    .catch(() => {
      loading = false;
    });
}

/** A BCP 47 tag, as far as `lang` needs one (feeds put odd things here). */
const LANG = /^[a-z]{2,3}(?:-[a-z0-9]{1,8})*$/i;

/** The folders down to `id`, outermost first. */
export function folderPath(
  folders: readonly Pick<Folder, "id" | "name" | "parent_id">[],
  id?: number | null,
) {
  const out: Pick<Folder, "id" | "name">[] = [];
  const seen = new Set<number>();
  let at = id ?? undefined;
  while (at !== undefined && !seen.has(at)) {
    seen.add(at);
    const f = folders.find((x) => x.id === at);
    if (!f) break;
    out.unshift(f);
    at = f.parent_id ?? undefined;
  }
  return out;
}

interface ArticleProps {
  entry: Entry;
  /** The prepared HTML to show (feed text or full text). */
  html: string;
  /** Showing the full text from the website (a badge says so). */
  full?: boolean;
  /** The element that scrolls the article (contents follow it). */
  scroller: () => HTMLElement | undefined;
  tocOpen: () => boolean;
  setTocOpen: (open: boolean) => void;
  /** The article's text element, once rendered. */
  onBody?: (el: HTMLDivElement | undefined) => void;
  onHeadings?: (headings: Heading[]) => void;
  /** "Next entry" at the end (the reader only). */
  onNext?: () => void;
  /** Highlights and notes (the reader only). */
  annotate?: boolean;
  /** Show the full text: a highlight was made on it. */
  onWantFull?: () => void;
  /** A breadcrumb link was followed (quick look closes). */
  onNavigate?: () => void;
  /** Shown under the byline (the phone's full-text toggle, errors). */
  children?: JSX.Element;
}

export function Article(props: ArticleProps) {
  const qc = useQueryClient();
  const [headings, setHeadings] = createSignal<Heading[]>([]);
  const [body, setBody] = createSignal<HTMLDivElement>();
  const [tab, setTab] = createSignal<"notes" | "transcript">("notes");
  const [article, setArticle] = createSignal<HTMLElement>();
  // Counts renders of the text: highlights are marked again after each.
  const [rendered, setRendered] = createSignal(0);
  const [highlights, setHighlights] = createSignal<HighlightActions>();
  // Heading ids of this article only: quick look can show one over the reader's.
  const headingPrefix = `lumen-h-${createUniqueId()}`;
  // Fetch an episode's transcript as it opens, so its tab shows it at once.
  createEffect(() => {
    if (hasTranscript(props.entry)) void qc.prefetchQuery(transcriptQuery(props.entry.id));
  });
  createEffect(
    on(
      () => props.entry.id,
      () => setTab("notes"),
      { defer: true },
    ),
  );
  const podcastTabs = () => !!audioOf(props.entry) && hasTranscript(props.entry);
  const lang = () =>
    props.entry.language && LANG.test(props.entry.language) ? props.entry.language : undefined;

  // The text is set by hand so Spotlight and the code colours can mark it;
  // it is only replaced when the text, the rules or the settings change
  // (not when the entry is starred): videos keep playing, selections stay.
  createEffect(() => {
    const el = body();
    const content = props.html;
    const rules = currentRules();
    const colour = codeHighlight() && /<pre[\s>]/i.test(content);
    const hl = colour ? highlighter() : undefined;
    if (!el) return;
    el.innerHTML = content;
    if (colour && hl) hl.highlightCode(el);
    else if (colour) loadHighlighter();
    highlightDom(rules, el);
    const found = collectHeadings(el, headingPrefix);
    setHeadings(found);
    props.onHeadings?.(found);
    setRendered((n) => n + 1);
  });
  createEffect(() => props.onBody?.(body()));
  onCleanup(() => props.onBody?.(undefined));

  // No title (a social post): the start of its text, set smaller.
  const untitled = () => !props.entry.title?.trim();
  const title = () => (untitled() ? untitledHeadline(props.entry) : props.entry.title) || t("entry.untitled");
  // A Pictures feed's entry: its pictures as a grid on top, its text's hidden.
  const library = useLibrary();
  const picturesEntry = () =>
    library.data?.subscriptions.find((s) => s.feed_id === props.entry.feed_id)?.view_type ===
    CATEGORY.pictures;
  const authorUrl = () => safeUrl(props.entry.author_url);
  const date = () => props.entry.published_at ?? props.entry.sort_at;

  return (
    <article class="article" lang={lang()} ref={setArticle} data-pictures={picturesEntry() ? "" : undefined}>
      <Breadcrumb entry={props.entry} onNavigate={props.onNavigate} />
      <h1 class="article-title" data-untitled={untitled() ? "" : undefined}>
        <Show when={safeUrl(props.entry.url)} fallback={<Spot text={title()} />}>
          {(url) => (
            <a href={url()} target="_blank" rel="noopener noreferrer" onClick={guardLink}>
              <Spot text={title()} />
            </a>
          )}
        </Show>
      </h1>
      <Show when={props.entry.hidden_at}>
        <p class="hidden-note">
          {t("reader.hidden")}{" "}
          <button
            type="button"
            class="button small"
            onClick={() =>
              void setEntryState(qc, [props.entry.id], { hidden: false })
                .then(() => qc.invalidateQueries({ queryKey: keys.entry(props.entry.id) }))
                .catch(toastError)
            }
          >
            {t("reader.unhide")}
          </button>
        </p>
      </Show>
      <EntryMedia
        entry={props.entry}
        bodyHtml={props.html}
        pictures={picturesEntry()}
        columnWidth={() => readingColumnWidth(body(), props.scroller())}
      />
      <p class="article-byline label">
        <Show when={props.entry.author}>
          {(author) => (
            <Show when={authorUrl()} fallback={<span>{author()}</span>}>
              {(url) => (
                <a href={url()} target="_blank" rel="noopener noreferrer" onClick={guardLink}>
                  {author()}
                </a>
              )}
            </Show>
          )}
        </Show>
        <time dateTime={date()}>{dateTime(date())}</time>
        <Show when={props.full}>
          <span class="article-badge">{t("reader.full_text_badge")}</span>
        </Show>
      </p>
      {props.children}
      <Show when={podcastTabs()}>
        <div class="cells article-tabs" role="tablist" aria-label={t("reader.episode")} onKeyDown={tabKeys}>
          <button
            type="button"
            role="tab"
            class="cell"
            aria-selected={tab() === "notes"}
            tabIndex={tab() === "notes" ? 0 : -1}
            onClick={() => setTab("notes")}
          >
            {t("reader.show_notes")}
          </button>
          <button
            type="button"
            role="tab"
            class="cell"
            aria-selected={tab() === "transcript"}
            tabIndex={tab() === "transcript" ? 0 : -1}
            onClick={() => setTab("transcript")}
          >
            {t("transcript.label")}
          </button>
        </div>
      </Show>
      <div class="article-main" hidden={podcastTabs() && tab() === "transcript"}>
        <Show when={headings().length >= TOC_MIN}>
          <Toc
            headings={headings()}
            open={props.tocOpen()}
            setOpen={props.setTocOpen}
            scroller={props.scroller}
          />
        </Show>
        {/* Feed HTML is sanitised on the server before storage, and the CSP blocks scripts. */}
        {/* biome-ignore lint/a11y/noStaticElementInteractions: delegates clicks on the article's own links (keyboard activation fires click too). */}
        {/* biome-ignore lint/a11y/useKeyWithClickEvents: as above. */}
        <div
          class="article-body"
          data-entry-id={props.entry.id}
          data-title={props.entry.title ?? ""}
          onClick={feedHtmlClick}
          ref={setBody}
        />
        <Show when={selecting()}>
          <SelectionBar
            root={body}
            container={article}
            scroller={props.scroller}
            entry={props.entry}
            onHighlight={props.annotate ? (range, opts) => highlights()?.create(range, opts) : undefined}
          />
        </Show>
      </div>
      <Show when={props.annotate}>
        <Highlights
          entry={props.entry}
          body={body}
          rendered={rendered}
          text={() => (props.full && props.entry.content_full ? "full" : "feed")}
          container={article}
          scroller={props.scroller}
          onWantFull={props.onWantFull}
          onReady={setHighlights}
        />
      </Show>
      <Show when={hasTranscript(props.entry) && (!podcastTabs() || tab() === "transcript")}>
        <TranscriptView entryId={props.entry.id} onPlay={(at) => playEntry(qc, props.entry, at)} />
      </Show>
      <Attachments entry={props.entry} />
      <Show when={props.entry.categories.length > 0}>
        <ul class="article-tags" aria-label={t("reader.categories")}>
          <For each={props.entry.categories}>{(c) => <li class="label">{c}</li>}</For>
        </ul>
      </Show>
      <Show when={props.onNext}>
        {(next) => (
          <div class="article-end">
            <button type="button" class="button" onClick={() => next()()}>
              {t("reader.next_entry")}
              <span class="flip-inline" aria-hidden="true">
                <Icon name="chevron" size={16} />
              </span>
            </button>
          </div>
        )}
      </Show>
    </article>
  );
}

/** Folder › feed (each opens that list), the link's host and "via RSSHub". */
function Breadcrumb(props: { entry: Entry; onNavigate?: (() => void) | undefined }) {
  const library = useLibrary();
  const sub = () => library.data?.subscriptions.find((s) => s.feed_id === props.entry.feed_id);
  const path = () => folderPath(library.data?.folders ?? [], sub()?.folder_id);
  const host = () => hostOf(props.entry.url);
  return (
    <nav class="article-source label" aria-label={t("reader.breadcrumb")}>
      <For each={path()}>
        {(f) => (
          <>
            <A href={`/folder/${f.id}`} class="crumb" onClick={() => props.onNavigate?.()}>
              {f.name}
            </A>
            <span class="crumb-sep" aria-hidden="true">
              ›
            </span>
          </>
        )}
      </For>
      <Show when={sub()} fallback={<span class="crumb">{props.entry.feed_title}</span>}>
        <A href={`/feed/${props.entry.feed_id}`} class="crumb" onClick={() => props.onNavigate?.()}>
          {props.entry.feed_title}
        </A>
      </Show>
      <Show when={host()}>
        <span class="article-host">{host()}</span>
      </Show>
      <Show when={sub()?.url.startsWith("rsshub://")}>
        <span class="article-badge" title={t("reader.rsshub_hint")}>
          {t("reader.via_rsshub")}
        </span>
      </Show>
    </nav>
  );
}

/**
 * Contents for long articles: a bar that stays at the top while reading,
 * naming the section you're in; it opens into the list of headings.
 */
function Toc(props: {
  headings: Heading[];
  open: boolean;
  setOpen: (open: boolean) => void;
  scroller: () => HTMLElement | undefined;
}) {
  const id = createUniqueId();
  // The list pushes the article down: it stays in place until its ash is gone.
  const list = createPresence(() => props.open, "toc", WAVES.quick);
  const [current, setCurrent] = createSignal(-1);
  let frame = 0;
  const spy = () => {
    cancelAnimationFrame(frame);
    frame = requestAnimationFrame(() => {
      const scroller = props.scroller();
      if (!scroller) return;
      const top = scroller.getBoundingClientRect().top;
      const tops = props.headings.map(
        (h) => (document.getElementById(h.id)?.getBoundingClientRect().top ?? Number.POSITIVE_INFINITY) - top,
      );
      setCurrent(currentHeading(tops, 72));
    });
  };
  createEffect(() => {
    const scroller = props.scroller();
    void props.headings;
    if (!scroller) return;
    spy();
    scroller.addEventListener("scroll", spy, { passive: true });
    onCleanup(() => {
      scroller.removeEventListener("scroll", spy);
      cancelAnimationFrame(frame);
    });
  });
  const jump = (e: MouseEvent, h: Heading) => {
    e.preventDefault();
    const target = document.getElementById(h.id);
    if (!target) return;
    target.scrollIntoView({ block: "start" });
    target.setAttribute("tabindex", "-1");
    target.focus({ preventScroll: true });
    props.setOpen(false);
  };
  return (
    <nav class="toc" aria-label={t("reader.contents")} data-open={props.open ? "" : undefined}>
      <button
        type="button"
        class="toc-bar"
        aria-expanded={props.open}
        aria-controls={id}
        onClick={() => props.setOpen(!props.open)}
      >
        <Icon name="toc" size={16} />
        <span class="label">{t("reader.contents")}</span>
        <span class="toc-current">{props.headings[current()]?.text ?? ""}</span>
        <Icon name={props.open ? "chevron-up" : "chevron-down"} size={16} />
      </button>
      <Show when={list.shown()}>
        <ol ref={list.ref} class="toc-list" id={id}>
          <For each={props.headings}>
            {(h, i) => (
              <li data-level={h.level}>
                <a
                  href={`#${h.id}`}
                  aria-current={i() === current() ? "location" : undefined}
                  onClick={(e) => jump(e, h)}
                >
                  {h.text}
                </a>
              </li>
            )}
          </For>
        </ol>
      </Show>
    </nav>
  );
}

/** The entry's files (not its transcript): play, view or download each. */
function Attachments(props: { entry: Entry }) {
  const qc = useQueryClient();
  const files = () =>
    attachmentsOf(props.entry).filter((a) => a.rel !== "transcript" && !deadAttachment(a) && safeUrl(a.url));
  const mainAudio = () => audioOf(props.entry)?.url;
  return (
    <Show when={files().length > 0}>
      <section class="attachments" aria-labelledby={`att-${props.entry.id}`}>
        <h2 id={`att-${props.entry.id}`} class="label">
          <Icon name="paperclip" size={14} /> {t("reader.attachments")}
        </h2>
        <ul>
          <For each={files()}>
            {(a) => {
              const name = () =>
                (a.title && a.title !== "Transcript" ? a.title : undefined) ??
                fileName(a.url) ??
                t("reader.file");
              const facts = () =>
                [
                  a.mime ?? undefined,
                  a.size && a.size > 1 ? humanSize(a.size) : undefined,
                  a.duration_secs ? clock(a.duration_secs) : undefined,
                ]
                  .filter(Boolean)
                  .join(" · ");
              const audio = () => a.url === mainAudio();
              const video = () => isDirectVideo(a.url, a.mime);
              const isPlaying = () => audio() && playing() && episode()?.entryId === props.entry.id;
              return (
                <li class="cells">
                  <span class="attachment-icon" aria-hidden="true">
                    <Icon
                      name={a.mime?.startsWith("audio/") ? "audio" : video() ? "video" : "paperclip"}
                      size={16}
                    />
                  </span>
                  <span class="attachment-text">
                    <span class="attachment-name">{name()}</span>
                    <Show when={facts()}>
                      <small class="label">{facts()}</small>
                    </Show>
                  </span>
                  <Show when={audio()}>
                    <button
                      type="button"
                      class="icon-button"
                      aria-label={isPlaying() ? t("player.pause") : t("reader.play_in_player")}
                      title={isPlaying() ? t("player.pause") : t("reader.play_in_player")}
                      onClick={() => playEntry(qc, props.entry)}
                    >
                      <Icon name={isPlaying() ? "pause" : "play"} />
                    </button>
                  </Show>
                  <Show when={!audio() && video()}>
                    <button
                      type="button"
                      class="icon-button"
                      aria-label={t("reader.play_video")}
                      title={t("reader.play_video")}
                      onClick={() =>
                        openLightbox([
                          { kind: "video", src: a.url, caption: name(), entryId: props.entry.id },
                        ])
                      }
                    >
                      <Icon name="play" />
                    </button>
                  </Show>
                  <a
                    class="icon-button"
                    href={safeUrl(a.url)}
                    target="_blank"
                    rel="noopener noreferrer"
                    download=""
                    aria-label={t("reader.download", { name: name() })}
                    title={t("lightbox.download")}
                  >
                    <Icon name="download" />
                  </a>
                </li>
              );
            }}
          </For>
        </ul>
      </section>
    </Show>
  );
}

/**
 * A video player above the text (unless the article already has one), or
 * the episode's header: artwork, facts, and Play / Resume.
 */
export function EntryMedia(props: {
  entry: Entry;
  bodyHtml: string;
  pictures: boolean;
  /** The reading column's width (CSS px), which the picture grid's copies are sized by. */
  columnWidth?: () => number;
}) {
  const qc = useQueryClient();
  // Pictures that fail to load are left out (by address, so another entry's
  // aren't): the grid shows the rest at their count's layout.
  const [broken, setBroken] = createSignal<ReadonlySet<string>>(new Set());
  const gallery = createMemo(() =>
    readerGallery(props.entry, props.bodyHtml, props.pictures).filter((m) => !broken().has(m.url)),
  );
  /** How wide each picture of the grid is: its copies are that wide, not originals. */
  const tileWidth = () =>
    galleryTileWidth(gallery().length, props.columnWidth?.() ?? readingColumnWidth(undefined, undefined));
  // The same video while the entry is refetched (a read or star change)
  // keeps its player playing; another entry's video gets a new player.
  const video = createMemo(
    () => (bodyHasVideo(props.bodyHtml) ? undefined : videoOf(props.entry)),
    undefined,
    {
      equals: (a, b) => JSON.stringify(a) === JSON.stringify(b),
    },
  );
  const audio = () => audioOf(props.entry);
  return (
    <>
      <Show when={video()} keyed>
        {(current) => {
          // Without a poster, the player shows a frame (frame.ts) and
          // starts from the beginning when played.
          const still = "src" in current && !current.poster && !!frameOf(props.entry, undefined);
          let started = false;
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
              src={still ? frameSrc(current.src) : current.src}
              poster={current.poster ? imageSrc(current.poster) : undefined}
              onPlay={(e) => {
                if (started) return;
                started = true;
                const player = e.currentTarget;
                if (still && Math.abs(player.currentTime - FRAME_AT) < 0.05) player.currentTime = 0;
              }}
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
      <Show when={!video() && !audio() && gallery().length > 0}>
        <div class="reader-gallery" data-count={Math.min(gallery().length, 4)}>
          <For each={gallery()}>
            {(m, i) => (
              <button
                type="button"
                class="reader-gallery-image"
                aria-label={t("reader.picture_n", { n: i() + 1, total: gallery().length })}
                onClick={() =>
                  openLightbox(
                    gallery().map((g) => ({
                      kind: "image" as const,
                      src: g.url,
                      preview: g.preview_url ?? undefined,
                      caption: props.entry.title ?? undefined,
                      entryId: props.entry.id,
                    })),
                    i(),
                  )
                }
              >
                <img
                  src={columnSrc(m.preview_url ?? m.url, untrack(tileWidth))}
                  alt=""
                  loading="lazy"
                  decoding="async"
                  referrerpolicy="no-referrer"
                  style={m.width && m.height ? { "aspect-ratio": `${m.width} / ${m.height}` } : undefined}
                  onError={(e) =>
                    retryWithoutThumb(e.currentTarget, m.preview_url ?? m.url) ||
                    setBroken(new Set([...broken(), m.url]))
                  }
                />
              </button>
            )}
          </For>
        </div>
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
            src={thumbSrc(src(), 112)}
            alt=""
            decoding="async"
            referrerpolicy="no-referrer"
            onError={(e) => {
              if (!retryWithoutThumb(e.currentTarget, src())) e.currentTarget.style.display = "none";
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
