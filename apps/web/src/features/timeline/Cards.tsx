// How one entry looks in each view's list: a row (Articles, Notifications,
// Audio, and any category shown as a list), a card (Social), a tile
// (Pictures, Videos, Audio's grid).

import { useQueryClient } from "@tanstack/solid-query";
import {
  createEffect,
  createMemo,
  createSignal,
  type JSX,
  Match,
  onCleanup,
  Show,
  Switch,
  untrack,
} from "solid-js";
import type { EntrySummary, Library } from "../../api/client";
import { keys } from "../../api/queries";
import { Icon } from "../../components/Icon";
import { Spot } from "../../components/Spot";
import { dateTime, relativeTime, t } from "../../i18n";
import { textParagraph } from "../../lib/html";
import { expandSocial, showThumbnails } from "../../lib/prefs";
import { currentRules, highlightDom } from "../../lib/spotlight";
import { Favicon } from "../library/Sidebar";
import { feedHtmlClick, prepareHtml } from "../media/article";
import { frameOf } from "../media/frame";
import { openLightbox, openStream } from "../media/gallery";
import {
  audioOf,
  clock,
  imagesOf,
  isPendingThumb,
  isShort,
  lowThumbSrc,
  nthTry,
  PENDING_RETRY_MS,
  PENDING_TRIES,
  retryWithoutThumb,
  thumbnailOf,
  thumbSrc,
  videoDurationOf,
  videoOf,
} from "../media/media";
import { ensurePlayback, playbackOf } from "../media/playback";
import { episode, playFromList, playing } from "../media/player";
import { VideoFrame } from "../media/VideoFrame";
import { columnWidth } from "./display";
import { EntryActions } from "./EntryActions";
import { rowSummary } from "./summary";
import { startMarquee, stopMarquee, tiltHandlers } from "./tilt";

/** Feed id → its picture, once per loaded library (not a search per card). */
const feedImages = new WeakMap<Library, Map<number, string>>();

/** The feed's own picture (its logo or icon), from the loaded library. */
function feedImageOf(qc: ReturnType<typeof useQueryClient>, entry: EntrySummary): string | undefined {
  const library = qc.getQueryData<Library>(keys.library);
  if (!library) return undefined;
  let images = feedImages.get(library);
  if (!images) {
    images = new Map();
    for (const s of library.subscriptions) if (s.image) images.set(s.feed_id, s.image);
    feedImages.set(library, images);
  }
  return images.get(entry.feed_id);
}

interface CardProps {
  entry: EntrySummary;
  selected: boolean;
  onOpen: () => void;
  /** In the first row on screen: its picture loads first. */
  priority?: boolean;
  /** A row shows its title, not its summary (the Videos category as a list). */
  titleOnly?: boolean;
}

/** How a list shows its entries: `audio` is Audio's list, `audio-grid` its grid. */
export type CardLayout = "list" | "audio" | "audio-grid" | "social" | "pictures" | "videos" | "notifications";

/**
 * One entry in the layout's look. The virtual list keeps a row's element
 * when another entry moves into its place (new entries above, marking read
 * in "unread only"), so the card is made again for each entry: a card's own
 * state (a picture that failed, "Show more", a picture's shape, a video
 * preview) belongs to the entry it was made for, not to the next one.
 */
export function EntryCard(props: { layout: CardLayout } & CardProps): JSX.Element {
  return (
    <Show when={props.entry.id} keyed>
      {(_id) => (
        <Switch fallback={<Row {...props} />}>
          <Match when={props.layout === "audio"}>
            <Row {...props} audio />
          </Match>
          <Match when={props.layout === "notifications"}>
            <Row {...props} compact />
          </Match>
          <Match when={props.layout === "social"}>
            <SocialCard {...props} />
          </Match>
          <Match when={props.layout === "pictures"}>
            <PictureTile {...props} />
          </Match>
          <Match when={props.layout === "videos"}>
            <VideoTile {...props} />
          </Match>
          <Match when={props.layout === "audio-grid"}>
            <AudioTile {...props} />
          </Match>
        </Switch>
      )}
    </Show>
  );
}

/** `hideFeed`: a Social post whose author is its feed names it once, in bold. */
function Meta(props: { entry: EntrySummary; hideFeed?: boolean }) {
  return (
    <span class="entry-meta">
      <Show when={!props.hideFeed}>
        <span class="entry-feed">{props.entry.feed_title}</span>
      </Show>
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

/**
 * Articles; Audio adds a play cover (the episode's picture or the feed's
 * logo, with a play / pause badge); Notifications are compact (feed icon,
 * title, time at the end; legacy views.rs:140-179).
 */
function Row(props: CardProps & { audio?: boolean; compact?: boolean }) {
  const qc = useQueryClient();
  const thumb = () => thumbnailOf(props.entry);
  const feedImage = () => feedImageOf(qc, props.entry);
  const [coverBroken, setCoverBroken] = createSignal(false);
  const cover = () => (coverBroken() ? undefined : (thumb() ?? feedImage()));
  const isPlaying = () => playing() && episode()?.entryId === props.entry.id;
  // Audio rows: list entries don't carry their enclosures, so the play
  // button loads the entry; played / started marks come from the account.
  if (props.audio) void ensurePlayback();
  const saved = () => (props.audio ? playbackOf(props.entry.id) : undefined);
  const length = () => audioOf(props.entry)?.duration ?? saved()?.duration;
  /** A started episode: time left and how far along. */
  const progress = () => {
    const s = saved();
    const d = length();
    if (!s || s.completed || s.position <= 0 || !d) return undefined;
    return { left: Math.max(0, d - s.position), pct: Math.min(100, (s.position / d) * 100).toFixed(1) };
  };
  // A picture that fails to load is left out rather than shown broken; a
  // video's frame stands in for a missing one (unless thumbnails are off).
  const [broken, setBroken] = createSignal(false);
  const [frameBroken, setFrameBroken] = createSignal(false);
  const frame = () =>
    frameBroken() || !showThumbnails() ? undefined : frameOf(props.entry, broken() ? undefined : thumb());
  return (
    <div class="entry-row-wrap">
      <Show when={props.audio}>
        <button
          type="button"
          class="row-play icon-button"
          classList={{ cover: !!cover() }}
          aria-label={isPlaying() ? t("player.pause") : t("player.play_episode")}
          onClick={() => void playFromList(qc, props.entry)}
        >
          <Show when={cover()}>
            {(src) => (
              <img
                src={thumbSrc(src(), 64)}
                alt=""
                loading="lazy"
                decoding="async"
                referrerpolicy="no-referrer"
                onError={(e) => retryWithoutThumb(e.currentTarget, src()) || setCoverBroken(true)}
              />
            )}
          </Show>
          <span class="row-play-badge">
            <Icon name={isPlaying() ? "pause" : "play"} filled />
          </span>
        </button>
      </Show>
      <Show when={props.compact}>
        <button
          type="button"
          class="entry-row compact"
          classList={{ unread: !props.entry.read_at, selected: props.selected }}
          aria-current={props.selected ? "true" : undefined}
          onClick={() => props.onOpen()}
        >
          <span class="entry-dot" aria-hidden="true" />
          <Show when={feedImage()} fallback={<Icon name="bell" size={16} />}>
            {(src) => <Favicon src={src()} />}
          </Show>
          <span class="entry-text">
            <span class="entry-title">
              <Spot text={props.entry.title || t("entry.untitled")} />
            </span>
            <span class="entry-feed muted small">{props.entry.feed_title}</span>
          </span>
          <time
            class="compact-time label"
            dateTime={props.entry.sort_at}
            title={dateTime(props.entry.sort_at)}
          >
            {relativeTime(props.entry.sort_at)}
          </time>
        </button>
      </Show>
      <Show when={!props.compact}>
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
            <Show when={!props.titleOnly && props.entry.summary}>
              {(summary) => (
                <span class="entry-summary">
                  <Spot text={rowSummary(summary())} />
                </span>
              )}
            </Show>
            <Show when={props.audio && (length() || saved())}>
              <span class="episode-status label">
                <Show when={length()}>{(d) => <span>{clock(d())}</span>}</Show>
                <Show
                  when={saved()?.completed}
                  fallback={
                    <Show when={progress()}>
                      {(p) => (
                        <>
                          <span>{t("player.left", { time: clock(p().left) })}</span>
                          <span
                            class="episode-progress"
                            style={{ "--pct": `${p().pct}%` }}
                            aria-hidden="true"
                          />
                        </>
                      )}
                    </Show>
                  }
                >
                  <span class="badge">{t("player.played")}</span>
                </Show>
              </span>
            </Show>
          </span>
          <Show
            when={!broken() && thumb()}
            fallback={
              <Show when={frame()} keyed>
                {(src) => <VideoFrame src={src} class="entry-thumb" onFail={() => setFrameBroken(true)} />}
              </Show>
            }
          >
            {(src) => (
              <img
                class="entry-thumb"
                src={thumbSrc(src(), 112)}
                alt=""
                loading="lazy"
                decoding="async"
                referrerpolicy="no-referrer"
                onError={(e) => retryWithoutThumb(e.currentTarget, src()) || setBroken(true)}
              />
            )}
          </Show>
        </button>
      </Show>
      <EntryActions entry={props.entry} variant="hover" />
    </div>
  );
}

/** Social posts opened with "Show more" (kept while their cards scroll away). */
const expanded = new Set<number>();

/**
 * Social (as in Folo): who posted and when, the whole post and its pictures,
 * read in one column; the actions show on hover (always on touch screens).
 */
function SocialCard(props: CardProps) {
  const qc = useQueryClient();
  // The author's picture, else the feed's (as in Folo), else an initial.
  const [avatarBroken, setAvatarBroken] = createSignal<ReadonlySet<string>>(new Set());
  const avatar = () =>
    [props.entry.author_avatar, feedImageOf(qc, props.entry)].find(
      (u): u is string => !!u && !avatarBroken().has(u),
    );
  // Pictures that fail to load are left out (legacy media.rs:361-377).
  const [broken, setBroken] = createSignal<ReadonlySet<string>>(new Set());
  const images = () =>
    imagesOf(props.entry)
      .map((m) => m.url)
      .filter((u) => !broken().has(u));
  const hide = (src: string) => setBroken(new Set([...broken(), src]));
  // A video post without pictures shows its poster (legacy views.rs:452-455).
  const video = () => (images().length === 0 ? videoOf(props.entry) : undefined);
  const [posterBroken, setPosterBroken] = createSignal(false);
  // Without a poster, a frame of the video.
  const [frameBroken, setFrameBroken] = createSignal(false);
  const poster = () => (posterBroken() ? undefined : video()?.poster);
  const frame = () => (video() && !frameBroken() ? frameOf(props.entry, poster()) : undefined);
  const initial = () => (props.entry.author || props.entry.feed_title || "?").slice(0, 1).toUpperCase();
  // Pictures in the post load as thumbnails for the column (its width when
  // the card renders; resizing doesn't rebuild the post).
  const html = createMemo(() =>
    prepareHtml(props.entry.inline_html ?? (props.entry.summary ? textParagraph(props.entry.summary) : ""), {
      thumbWidth: untrack(columnWidth),
    }),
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
      <Show when={avatar()} keyed fallback={<span class="avatar fallback">{initial()}</span>}>
        {(src) => (
          <img
            class="avatar"
            src={thumbSrc(src, 36)}
            alt=""
            loading="lazy"
            decoding="async"
            referrerpolicy="no-referrer"
            onError={(e) =>
              retryWithoutThumb(e.currentTarget, src) || setAvatarBroken(new Set([...avatarBroken(), src]))
            }
          />
        )}
      </Show>
      <div class="social-body">
        <button type="button" class="social-head" onClick={() => props.onOpen()}>
          <strong>{props.entry.author || props.entry.feed_title}</strong>
          <Meta
            entry={props.entry}
            hideFeed={!props.entry.author || props.entry.author === props.entry.feed_title}
          />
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
                <button
                  type="button"
                  class="social-image"
                  onClick={() =>
                    openLightbox(images(), i, {
                      caption: props.entry.title || props.entry.author || undefined,
                      entryId: props.entry.id,
                    })
                  }
                >
                  <img
                    src={thumbSrc(src, images().length === 1 ? columnWidth() : columnWidth() / 2)}
                    alt=""
                    loading="lazy"
                    decoding="async"
                    referrerpolicy="no-referrer"
                    onError={(e) => retryWithoutThumb(e.currentTarget, src) || hide(src)}
                  />
                  {/* The picture has no words of its own: name the button. */}
                  <span class="visually-hidden">
                    {t("reader.picture_n", { n: i + 1, total: images().length })}
                  </span>
                  <Show when={i === 3 && images().length > 4}>
                    <span class="more-images">
                      <span aria-hidden="true">+{images().length - 4}</span>
                      <span class="visually-hidden">
                        {t("media.more_images", { n: images().length - 4 })}
                      </span>
                    </span>
                  </Show>
                </button>
              ))}
          </div>
        </Show>
        <Show when={poster() || frame()}>
          <button
            type="button"
            class="social-video tile-frame"
            aria-label={t("video.play_named", { title: props.entry.title || t("entry.untitled") })}
            onClick={() => {
              if (!openStream(props.entry, "videos")) props.onOpen();
            }}
          >
            <Show
              when={poster()}
              fallback={
                <Show when={frame()} keyed>
                  {(src) => <VideoFrame src={src} onFail={() => setFrameBroken(true)} />}
                </Show>
              }
            >
              {(poster) => (
                <img
                  src={thumbSrc(poster(), columnWidth())}
                  alt=""
                  loading="lazy"
                  decoding="async"
                  referrerpolicy="no-referrer"
                  onError={(e) => retryWithoutThumb(e.currentTarget, poster()) || setPosterBroken(true)}
                />
              )}
            </Show>
            <span class="tile-play" aria-hidden="true">
              <Icon name="play" filled />
            </span>
          </button>
        </Show>
      </div>
      <EntryActions entry={props.entry} variant="hover" original />
    </article>
  );
}

/**
 * Pictures: the first picture in masonry, keeping its shape, without a
 * caption (the list shows the text; ADR 0022); a click opens all of them
 * full size.
 */
function PictureTile(props: CardProps) {
  const media = () => imagesOf(props.entry);
  const images = () => media().map((m) => m.url);
  const thumb = () => thumbnailOf(props.entry);
  const title = () => props.entry.title || t("entry.untitled");
  // Masonry keeps each picture's shape: from the feed's sizes when it gives
  // them (so the space is reserved before loading), else once it loads;
  // square until then.
  const [loaded, setLoaded] = createSignal<string>();
  const ratio = () => {
    const first = media()[0];
    return first?.width && first.height ? `${first.width} / ${first.height}` : (loaded() ?? "1 / 1");
  };
  // Low resolution first (a few kilobytes, so the grid fills at once), then
  // the sharp copy for the column once it has loaded in the background. A
  // sharp copy that fails leaves the low one; a low one that fails is
  // retried the usual way (retryWithoutThumb).
  const lowSrc = () => {
    const url = thumb();
    return url ? lowThumbSrc(url) : undefined;
  };
  const sharpSrc = () => {
    const url = thumb();
    return url ? thumbSrc(url, columnWidth()) : undefined;
  };
  const [lowLoaded, setLowLoaded] = createSignal(false);
  const [sharpShown, setSharpShown] = createSignal<string>();
  createEffect(() => {
    const want = sharpSrc();
    if (!want || !lowLoaded() || want === sharpShown()) return;
    if (want === lowSrc()) {
      setSharpShown(want);
      return;
    }
    const sharp = new Image();
    sharp.decoding = "async";
    sharp.referrerPolicy = "no-referrer";
    let tries = 0;
    let retry: ReturnType<typeof setTimeout> | undefined;
    sharp.onload = () => {
      // Still being made (media.ts isPendingThumb): ask again shortly; the
      // low copy stays meanwhile.
      if (!isPendingThumb(sharp)) setSharpShown(want);
      else if (++tries <= PENDING_TRIES)
        retry = setTimeout(() => (sharp.src = nthTry(want, tries)), PENDING_RETRY_MS);
    };
    sharp.src = want;
    onCleanup(() => {
      clearTimeout(retry);
      sharp.onload = null;
      sharp.removeAttribute("src");
    });
  });
  // Every picture of the list, from this entry's first; each marks its entry read.
  const open = () => {
    if (!openStream(props.entry, "pictures")) props.onOpen();
  };
  return (
    <div class="tile-wrap" data-masonry="">
      <button
        type="button"
        class="tile picture"
        classList={{ unread: !props.entry.read_at, selected: props.selected }}
        aria-label={title()}
        onClick={open}
      >
        <span class="tile-media" style={{ "aspect-ratio": ratio() }}>
          {/* Rare: the server lists only entries with a picture here (`with_pictures`). */}
          <Show when={thumb()} fallback={<span class="tile-empty">{t("entry.no_media")}</span>}>
            {(src) => (
              <img
                src={sharpShown() ?? lowSrc()}
                alt=""
                loading={props.priority ? "eager" : "lazy"}
                fetchpriority={props.priority ? "high" : "auto"}
                decoding="async"
                referrerpolicy="no-referrer"
                onError={(e) => retryWithoutThumb(e.currentTarget, src())}
                onLoad={(e) => {
                  const img = e.currentTarget;
                  if (img.naturalWidth && img.naturalHeight)
                    setLoaded(`${img.naturalWidth} / ${img.naturalHeight}`);
                  // The low copy (asked again while it was being made, or
                  // the original it fell back to): now the sharp one.
                  if (!sharpShown()) setLowLoaded(true);
                }}
              />
            )}
          </Show>
          <Show when={images().length > 1}>
            <span class="tile-badge">{images().length}</span>
          </Show>
        </span>
      </button>
      <EntryActions entry={props.entry} variant="hover" />
    </div>
  );
}

/**
 * A Video or Audio card's wrap (ADR 0022): it tilts toward the pointer over
 * its accent plate, and its title scrolls while hovered or focused when it
 * is cut off (tilt.ts; media.css draws it).
 */
function cardWrap() {
  const tilt = tiltHandlers();
  let title: HTMLElement | undefined;
  return {
    titleRef: (el: HTMLElement) => {
      title = el;
    },
    props: {
      "data-card": "",
      onPointerMove: tilt.onPointerMove,
      onPointerEnter: () => startMarquee(title),
      onPointerLeave: (e: PointerEvent) => {
        tilt.onPointerLeave(e);
        stopMarquee(title);
      },
      onFocusIn: () => startMarquee(title),
      onFocusOut: () => stopMarquee(title),
    },
  };
}

/**
 * Videos: a 16:9 poster that plays the list's videos in the lightbox, and
 * the title, which opens the entry.
 */
function VideoTile(props: CardProps) {
  const thumb = () => thumbnailOf(props.entry);
  const playable = () => !!videoOf(props.entry);
  const duration = () => videoDurationOf(props.entry);
  // A poster that fails to load is left out rather than shown broken; a
  // frame of the video stands in for a missing one.
  const [broken, setBroken] = createSignal(false);
  const [frameBroken, setFrameBroken] = createSignal(false);
  const frame = () => (frameBroken() ? undefined : frameOf(props.entry, broken() ? undefined : thumb()));
  const card = cardWrap();
  return (
    <div class="tile-wrap" {...card.props}>
      <div
        class="tile video"
        classList={{ unread: !props.entry.read_at, selected: props.selected, short: isShort(props.entry) }}
      >
        <button
          type="button"
          class="tile-frame"
          aria-label={t("video.play_named", { title: props.entry.title || t("entry.untitled") })}
          onClick={() => {
            if (!playable() || !openStream(props.entry, "videos")) props.onOpen();
          }}
        >
          <Show
            when={!broken() && thumb()}
            fallback={
              <Show when={frame()} keyed>
                {(src) => <VideoFrame src={src} onFail={() => setFrameBroken(true)} />}
              </Show>
            }
          >
            {(src) => (
              <img
                src={thumbSrc(src(), columnWidth())}
                alt=""
                loading={props.priority ? "eager" : "lazy"}
                fetchpriority={props.priority ? "high" : "auto"}
                decoding="async"
                referrerpolicy="no-referrer"
                onError={(e) => retryWithoutThumb(e.currentTarget, src()) || setBroken(true)}
              />
            )}
          </Show>
          <span class="tile-play" aria-hidden="true">
            <Icon name="play" filled />
          </span>
          <Show when={duration()}>{(d) => <span class="tile-badge">{clock(d())}</span>}</Show>
          <Show when={props.entry.starred_at}>
            <span class="tile-star">
              <Icon name="star" size={14} filled />
              <span class="visually-hidden">{t("entry.starred")}</span>
            </span>
          </Show>
        </button>
        <button type="button" class="tile-body" onClick={() => props.onOpen()}>
          <span class="tile-title" ref={card.titleRef}>
            <span class="marquee">
              <Spot text={props.entry.title || t("entry.untitled")} />
            </span>
          </span>
          <span class="tile-meta muted small">
            {props.entry.feed_title} · {relativeTime(props.entry.sort_at)}
          </span>
        </button>
      </div>
      <EntryActions entry={props.entry} variant="hover" />
    </div>
  );
}

/**
 * Audio's grid, as in a video site: every episode in the same 16:9 frame
 * (its own picture, else the feed's), a play button that plays it in the
 * player, its length and how far along it is, and the title below, which
 * opens the entry (ADR 0022).
 */
function AudioTile(props: CardProps) {
  const qc = useQueryClient();
  const [broken, setBroken] = createSignal(false);
  const cover = () => (broken() ? undefined : (thumbnailOf(props.entry) ?? feedImageOf(qc, props.entry)));
  const isPlaying = () => playing() && episode()?.entryId === props.entry.id;
  // List entries don't carry their enclosures: the play button loads the
  // entry; played / started marks come from the account.
  void ensurePlayback();
  const saved = () => playbackOf(props.entry.id);
  const length = () => audioOf(props.entry)?.duration ?? saved()?.duration;
  /** How far along a started episode is, in percent. */
  const progress = () => {
    const s = saved();
    const d = length();
    if (!s || s.completed || s.position <= 0 || !d) return undefined;
    return `${Math.min(100, (s.position / d) * 100).toFixed(1)}%`;
  };
  const title = () => props.entry.title || t("entry.untitled");
  const card = cardWrap();
  return (
    <div class="tile-wrap" {...card.props}>
      <div
        class="tile audio"
        classList={{ unread: !props.entry.read_at, selected: props.selected, playing: isPlaying() }}
      >
        <button
          type="button"
          class="tile-frame"
          aria-label={isPlaying() ? t("player.pause") : t("player.play_episode")}
          onClick={() => void playFromList(qc, props.entry)}
        >
          <Show when={cover()} fallback={<span class="audio-blank" aria-hidden="true" />}>
            {(src) => (
              <img
                src={thumbSrc(src(), columnWidth())}
                alt=""
                loading={props.priority ? "eager" : "lazy"}
                fetchpriority={props.priority ? "high" : "auto"}
                decoding="async"
                referrerpolicy="no-referrer"
                onError={(e) => retryWithoutThumb(e.currentTarget, src()) || setBroken(true)}
              />
            )}
          </Show>
          <span class="audio-play" aria-hidden="true">
            <Icon name={isPlaying() ? "pause" : "play"} filled />
          </span>
          <Show when={saved()?.completed}>
            <span class="tile-played">{t("player.played")}</span>
          </Show>
          <Show when={length()}>{(d) => <span class="tile-badge">{clock(d())}</span>}</Show>
          <Show when={props.entry.starred_at}>
            <span class="tile-star">
              <Icon name="star" size={14} filled />
              <span class="visually-hidden">{t("entry.starred")}</span>
            </span>
          </Show>
          <Show when={progress()}>
            {(pct) => <span class="tile-progress" style={{ "--pct": pct() }} aria-hidden="true" />}
          </Show>
        </button>
        <button type="button" class="tile-body" onClick={() => props.onOpen()}>
          <span class="tile-title" ref={card.titleRef}>
            <span class="marquee">
              <Spot text={title()} />
            </span>
          </span>
        </button>
      </div>
      <EntryActions entry={props.entry} variant="hover" />
    </div>
  );
}
