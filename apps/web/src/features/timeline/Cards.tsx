// How one entry looks in each view's list: a row (Articles, Notifications,
// Audio), a card (Social), a tile (Pictures, Videos).

import { useQueryClient } from "@tanstack/solid-query";
import { createEffect, createMemo, createSignal, onCleanup, Show } from "solid-js";
import type { EntrySummary } from "../../api/client";
import { setEntryState } from "../../api/queries";
import { Icon } from "../../components/Icon";
import { Spot } from "../../components/Spot";
import { dateTime, relativeTime, t } from "../../i18n";
import { textParagraph } from "../../lib/html";
import { expandSocial, markReadOnOpen, picturesImageOnly, picturesMasonry } from "../../lib/prefs";
import { currentRules, highlightDom } from "../../lib/spotlight";
import { feedHtmlClick, prepareHtml } from "../media/article";
import { openLightbox } from "../media/Lightbox";
import { audioOf, clock, imageSrc, imagesOf, isShort, thumbnailOf } from "../media/media";
import { episode, play, playing } from "../media/player";
import { EntryActions } from "./EntryActions";

export interface CardProps {
  entry: EntrySummary;
  selected: boolean;
  onOpen: () => void;
}

function Meta(props: { entry: EntrySummary }) {
  return (
    <span class="entry-meta">
      <span class="entry-feed">{props.entry.feed_title}</span>
      <time dateTime={props.entry.sort_at} title={dateTime(props.entry.sort_at)}>
        {relativeTime(props.entry.sort_at)}
      </time>
      <Show when={props.entry.starred_at}>
        <span class="entry-flag">
          <Icon name="star" size={12} filled />
          <span class="visually-hidden">{t("entry.starred")}</span>
        </span>
      </Show>
      <Show when={props.entry.read_later_at}>
        <span class="entry-flag later">
          <Icon name="bookmark" size={12} filled />
          <span class="visually-hidden">{t("entry.read_later")}</span>
        </span>
      </Show>
    </span>
  );
}

/** Articles and Notifications; Audio adds a play button. */
export function Row(props: CardProps & { audio?: boolean }) {
  const thumb = () => thumbnailOf(props.entry);
  const audio = () => (props.audio ? audioOf(props.entry) : undefined);
  const isPlaying = () => playing() && episode()?.entryId === props.entry.id;
  // A picture that fails to load is left out rather than shown broken.
  const [broken, setBroken] = createSignal(false);
  return (
    <div class="entry-row-wrap">
      <Show when={audio()}>
        {(a) => (
          <button
            type="button"
            class="row-play icon-button"
            aria-label={isPlaying() ? t("player.pause") : t("player.play_episode")}
            onClick={() =>
              play({
                entryId: props.entry.id,
                title: props.entry.title ?? "",
                feedTitle: props.entry.feed_title,
                src: a().url,
              })
            }
          >
            <Icon name={isPlaying() ? "pause" : "play"} filled />
          </button>
        )}
      </Show>
      <button
        type="button"
        class="entry-row"
        classList={{ unread: !props.entry.read_at, selected: props.selected }}
        aria-current={props.selected ? "true" : undefined}
        onClick={() => props.onOpen()}
      >
        <span class="entry-dot" aria-hidden="true" />
        <span class="entry-text">
          <Meta entry={props.entry} />
          <span class="entry-title">
            <Spot text={props.entry.title || t("entry.untitled")} />
          </span>
          <Show when={props.entry.summary}>
            {(summary) => (
              <span class="entry-summary">
                <Spot text={summary()} />
              </span>
            )}
          </Show>
          <Show when={audio()?.duration}>{(d) => <span class="muted small">{clock(d())}</span>}</Show>
        </span>
        <Show when={!broken() && thumb()}>
          {(src) => (
            <img
              class="entry-thumb"
              src={imageSrc(src())}
              alt=""
              loading="lazy"
              referrerpolicy="no-referrer"
              onError={() => setBroken(true)}
            />
          )}
        </Show>
      </button>
      <EntryActions entry={props.entry} variant="hover" />
    </div>
  );
}

/** Social posts opened with "Show more" (kept while their cards scroll away). */
const expanded = new Set<number>();

/** Social: who posted, the post itself and its pictures, read in the list. */
export function SocialCard(props: CardProps) {
  const images = () => imagesOf(props.entry).map((m) => m.url);
  const initial = () => (props.entry.author || props.entry.feed_title || "?").slice(0, 1).toUpperCase();
  const html = createMemo(() =>
    prepareHtml(props.entry.inline_html ?? (props.entry.summary ? textParagraph(props.entry.summary) : "")),
  );
  // Set by hand so Spotlight can mark the post's text.
  const [text, setText] = createSignal<HTMLDivElement>();
  // Long posts are clamped with "Show more" (unless set to show whole).
  const [open, setOpen] = createSignal(expandSocial() || expanded.has(props.entry.id));
  const [long, setLong] = createSignal(false);
  const measure = () => {
    const el = text();
    if (el && !open()) setLong(el.scrollHeight > el.clientHeight + 2);
  };
  createEffect(() => {
    const el = text();
    const content = html();
    const rules = currentRules();
    if (!el) return;
    el.innerHTML = content;
    highlightDom(rules, el);
    requestAnimationFrame(measure);
  });
  createEffect(() => {
    const el = text();
    if (!el) return;
    // Pictures in the post change its height as they load.
    el.addEventListener("load", measure, true);
    onCleanup(() => el.removeEventListener("load", measure, true));
  });
  const toggleOpen = () => {
    const next = !open();
    setOpen(next);
    if (next) expanded.add(props.entry.id);
    else expanded.delete(props.entry.id);
  };
  return (
    <article
      class="social-card"
      classList={{ unread: !props.entry.read_at, selected: props.selected }}
      aria-current={props.selected ? "true" : undefined}
    >
      <Show when={props.entry.author_avatar} fallback={<span class="avatar fallback">{initial()}</span>}>
        {(src) => (
          <img class="avatar" src={imageSrc(src())} alt="" loading="lazy" referrerpolicy="no-referrer" />
        )}
      </Show>
      <div class="social-body">
        <button type="button" class="social-head" onClick={() => props.onOpen()}>
          <strong>{props.entry.author || props.entry.feed_title}</strong>
          <Meta entry={props.entry} />
        </button>
        {/* Sanitised on the server; scripts are blocked by the CSP too. */}
        {/* biome-ignore lint/a11y/noStaticElementInteractions: delegates clicks on the post's own links (keyboard activation fires click too). */}
        {/* biome-ignore lint/a11y/useKeyWithClickEvents: as above. */}
        <div
          class="social-text"
          id={`post-${props.entry.id}`}
          data-clamped={open() ? undefined : ""}
          onClick={feedHtmlClick}
          ref={setText}
        />
        <Show when={long()}>
          <button
            type="button"
            class="show-more"
            aria-expanded={open()}
            aria-controls={`post-${props.entry.id}`}
            onClick={toggleOpen}
          >
            {open() ? t("timeline.show_less") : t("timeline.show_more")}
          </button>
        </Show>
        <Show when={images().length > 0 && !props.entry.inline_html?.includes("<img")}>
          <div class="social-media" data-count={Math.min(images().length, 4)}>
            {images()
              .slice(0, 4)
              .map((src, i) => (
                <button type="button" class="social-image" onClick={() => openLightbox(images(), i)}>
                  <img src={imageSrc(src)} alt="" loading="lazy" referrerpolicy="no-referrer" />
                </button>
              ))}
          </div>
        </Show>
        <EntryActions entry={props.entry} variant="bar" />
      </div>
    </article>
  );
}

/**
 * Pictures: the first picture, with a caption unless "pictures only"; a
 * click opens all of them full size. In masonry the picture keeps its shape;
 * in the grid it is cropped square.
 */
export function PictureTile(props: CardProps) {
  const qc = useQueryClient();
  const media = () => imagesOf(props.entry);
  const images = () => media().map((m) => m.url);
  const thumb = () => thumbnailOf(props.entry);
  const title = () => props.entry.title || t("entry.untitled");
  // Masonry keeps each picture's shape: from the feed's sizes when it gives
  // them (so the space is reserved before loading), else once it loads;
  // square until then.
  const [loaded, setLoaded] = createSignal<string>();
  const ratio = () => {
    if (!picturesMasonry()) return undefined;
    const first = media()[0];
    return first?.width && first.height ? `${first.width} / ${first.height}` : (loaded() ?? "1 / 1");
  };
  const open = () => {
    if (images().length === 0) {
      props.onOpen();
      return;
    }
    openLightbox(images());
    if (!props.entry.read_at && markReadOnOpen()) void setEntryState(qc, [props.entry.id], { read: true });
  };
  return (
    <div class="tile-wrap" data-masonry={picturesMasonry() ? "" : undefined}>
      <button
        type="button"
        class="tile picture"
        classList={{ unread: !props.entry.read_at, selected: props.selected }}
        aria-label={title()}
        onClick={open}
      >
        <span class="tile-media" style={ratio() ? { "aspect-ratio": ratio() } : undefined}>
          <Show when={thumb()} fallback={<span class="tile-empty">{t("entry.no_media")}</span>}>
            {(src) => (
              <img
                src={imageSrc(src())}
                alt=""
                loading="lazy"
                referrerpolicy="no-referrer"
                onLoad={(e) => {
                  const img = e.currentTarget;
                  if (img.naturalWidth && img.naturalHeight)
                    setLoaded(`${img.naturalWidth} / ${img.naturalHeight}`);
                }}
              />
            )}
          </Show>
          <Show when={images().length > 1}>
            <span class="tile-badge">{images().length}</span>
          </Show>
        </span>
        <Show when={!picturesImageOnly()}>
          <span class="tile-caption">
            <span class="tile-title">
              <Spot text={title()} />
            </span>
            <span class="tile-meta">
              {props.entry.feed_title} · {relativeTime(props.entry.sort_at)}
            </span>
          </span>
        </Show>
      </button>
      <EntryActions entry={props.entry} variant="hover" />
    </div>
  );
}

/** Videos: a 16:9 thumbnail and the title; opening plays it in the reader. */
export function VideoTile(props: CardProps) {
  const thumb = () => thumbnailOf(props.entry);
  return (
    <div class="tile-wrap">
      <button
        type="button"
        class="tile video"
        classList={{ unread: !props.entry.read_at, selected: props.selected, short: isShort(props.entry) }}
        onClick={() => props.onOpen()}
      >
        <span class="tile-frame">
          <Show when={thumb()}>
            {(src) => <img src={imageSrc(src())} alt="" loading="lazy" referrerpolicy="no-referrer" />}
          </Show>
          <span class="tile-play" aria-hidden="true">
            <Icon name="play" filled />
          </span>
        </span>
        <span class="tile-title">
          <Spot text={props.entry.title || t("entry.untitled")} />
        </span>
        <span class="muted small">
          {props.entry.feed_title} · {relativeTime(props.entry.sort_at)}
        </span>
      </button>
      <EntryActions entry={props.entry} variant="hover" />
    </div>
  );
}
