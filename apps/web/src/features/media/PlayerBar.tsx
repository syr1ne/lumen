import { createMemo, Show } from "solid-js";
import { Icon } from "../../components/Icon";
import { t } from "../../i18n";
import { WAVES } from "../../lib/boxyWave";
import { createPresence } from "../../lib/boxyWave/solid";
import { safeUrl } from "../../lib/html";
import { lazyPart } from "../../lib/lazyPart";
import { isPhone, skipBack, skipForward } from "../../lib/prefs";
import { clock, retryWithoutThumb, thumbSrc } from "./media";
import {
  buffering,
  duration,
  episode,
  expanded,
  failed,
  muted,
  nextRate,
  playing,
  rate,
  seek,
  setExpanded,
  setRate,
  setVolume,
  skipAhead,
  skipBackward,
  stop,
  time,
  toggle,
  toggleMute,
  volume,
} from "./player";

// The full-screen player: loaded when first opened.
const ExpandedPlayer = lazyPart(() => import("./ExpandedPlayer"));

/** "1.25×", "2×". */
export const rateLabel = (r: number) => `${Number(r.toFixed(2))}×`;

/** Back, play / pause (with buffering) and forward. */
export function Transport(props: { big?: boolean }) {
  const size = () => (props.big ? 28 : 18);
  return (
    <div class="transport cells" classList={{ big: !!props.big }}>
      <button
        type="button"
        class="icon-button"
        aria-label={t("player.back", { n: skipBack() })}
        title={t("player.back", { n: skipBack() })}
        onClick={skipBackward}
      >
        <Icon name="rewind" size={size()} />
      </button>
      <button
        type="button"
        class="icon-button play"
        classList={{ busy: buffering() && !failed() }}
        aria-busy={buffering() && !failed()}
        aria-label={playing() ? t("player.pause") : t("player.play")}
        title={t("player.play_pause_key")}
        onClick={toggle}
      >
        <Icon name={playing() ? "pause" : "play"} size={size() + 2} filled />
      </button>
      <button
        type="button"
        class="icon-button"
        aria-label={t("player.forward", { n: skipForward() })}
        title={t("player.forward", { n: skipForward() })}
        onClick={skipAhead}
      >
        <Icon name="forward" size={size()} />
      </button>
    </div>
  );
}

/** Elapsed time, the seek bar and the time left. */
export function Scrubber() {
  const pct = () => (duration() > 0 ? Math.min(100, (time() / duration()) * 100) : 0);
  return (
    <div class="scrubber">
      <span class="player-time">{clock(time())}</span>
      <input
        class="player-seek"
        type="range"
        min="0"
        step="1"
        max={Math.max(1, Math.floor(duration()))}
        value={Math.floor(time())}
        style={{ "--pct": `${pct().toFixed(2)}%` }}
        aria-label={t("player.position")}
        aria-valuetext={clock(time())}
        onInput={(e) => seek(Number(e.currentTarget.value))}
      />
      <span class="player-time" title={t("player.remaining")}>
        {duration() ? `−${clock(Math.max(0, duration() - time()))}` : "–:––"}
      </span>
    </div>
  );
}

/** Mute and volume, speed, download. */
export function PlayerExtras() {
  return (
    <div class="player-extras cells">
      <button
        type="button"
        class="icon-button small pl-wide"
        aria-pressed={muted()}
        aria-label={t("player.mute")}
        title={t("player.mute")}
        onClick={toggleMute}
      >
        <Icon name={muted() || volume() === 0 ? "volume-off" : "volume"} size={16} />
      </button>
      <input
        class="player-volume pl-wide"
        type="range"
        min="0"
        max="1"
        step="0.05"
        value={volume()}
        style={{ "--pct": `${Math.round(volume() * 100)}%` }}
        aria-label={t("player.volume")}
        onInput={(e) => setVolume(Number(e.currentTarget.value))}
      />
      <button
        type="button"
        class="toggle player-rate"
        aria-label={t("player.speed")}
        title={t("player.speed")}
        onClick={() => setRate(nextRate(rate()))}
      >
        {rateLabel(rate())}
      </button>
      <Show when={safeUrl(episode()?.src)}>
        {(href) => (
          <a
            class="icon-button small"
            href={href()}
            target="_blank"
            rel="noopener noreferrer"
            download=""
            aria-label={t("player.download")}
            title={t("player.download")}
          >
            <Icon name="download" size={16} />
          </a>
        )}
      </Show>
    </div>
  );
}

/**
 * Artwork (or a placeholder), for the bar and the full-screen player: a
 * thumbnail `size` CSS pixels wide, not the feed's original (often a
 * 3000-pixel square).
 */
export function Artwork(props: { src?: string | undefined; class: string; size: number }) {
  return (
    <span class={props.class} aria-hidden="true">
      <Show when={props.src} fallback={<Icon name="audio" />}>
        {(src) => (
          <img
            src={thumbSrc(src(), props.size)}
            alt=""
            decoding="async"
            referrerpolicy="no-referrer"
            onError={(e) => {
              if (!retryWithoutThumb(e.currentTarget, src())) e.currentTarget.style.visibility = "hidden";
            }}
          />
        )}
      </Show>
    </span>
  );
}

/** The bar's artwork size (CSS px): `.player-art` is one cell square (`--cell`, 44-48 px). */
const BAR_ART = 48;

/** The podcast player, docked under the panes while an episode is loaded. */
/**
 * Phones: one slim row in thumb reach. The episode (a tap opens the full
 * player), then close and play/pause, play in the corner of the hand the
 * layout is set for; a hairline along the top shows how far it has played.
 */
function MiniBar(props: {
  barRef: (el: HTMLElement) => void;
  episode: NonNullable<ReturnType<typeof episode>>;
}) {
  const pct = () => (duration() > 0 ? Math.min(100, (time() / duration()) * 100) : 0);
  return (
    <section
      ref={props.barRef}
      class="player-bar mini"
      classList={{ failed: failed() }}
      aria-label={t("player.label")}
      style={{ "--pct": `${pct().toFixed(2)}%` }}
    >
      <button type="button" class="player-info" title={t("player.expand")} onClick={() => setExpanded(true)}>
        <Artwork src={props.episode.image} class="player-art" size={BAR_ART} />
        <span class="player-text">
          <span class="player-title">{props.episode.title}</span>
          <span class="player-feed">
            {failed()
              ? t("player.error")
              : buffering()
                ? t("player.buffering")
                : duration()
                  ? `${clock(time())} / ${clock(duration())}`
                  : props.episode.feedTitle}
          </span>
        </span>
      </button>
      <button type="button" class="icon-button" aria-label={t("player.close")} onClick={() => stop()}>
        <Icon name="x" size={18} />
      </button>
      <button
        type="button"
        class="icon-button play"
        classList={{ busy: buffering() && !failed() }}
        aria-busy={buffering() && !failed()}
        aria-label={playing() ? t("player.pause") : t("player.play")}
        onClick={toggle}
      >
        <Icon name={playing() ? "pause" : "play"} size={22} filled />
      </button>
    </section>
  );
}

export function PlayerBar(props: { onOpenEntry: (id: number) => void }) {
  // The bar is a row of the layout (the panes shrink for it): it stays in
  // place, showing the last episode, until its ash is gone.
  const bar = createPresence(() => episode() !== undefined, "player-bar", WAVES.quick);
  const shownEpisode = createMemo<ReturnType<typeof episode>>(
    (last) => episode() ?? (bar.closing() ? last : undefined),
  );
  return (
    <Show when={bar.shown() && shownEpisode()}>
      {(ep) => (
        <>
          <Show when={isPhone()}>
            <MiniBar barRef={bar.ref} episode={ep()} />
          </Show>
          <Show when={!isPhone()}>
            <section
              ref={bar.ref}
              class="player-bar"
              classList={{ failed: failed() }}
              aria-label={t("player.label")}
            >
              <Transport />
              <button
                type="button"
                class="player-info"
                title={t("player.open_episode")}
                onClick={() => props.onOpenEntry(ep().entryId)}
              >
                <Artwork src={ep().image} class="player-art" size={BAR_ART} />
                <span class="player-text">
                  <span class="player-title">{ep().title}</span>
                  <span class="player-feed">
                    {failed() ? t("player.error") : buffering() ? t("player.buffering") : ep().feedTitle}
                  </span>
                </span>
              </button>
              <Scrubber />
              <PlayerExtras />
              <div class="player-end cells">
                <button
                  type="button"
                  class="icon-button small"
                  aria-label={t("player.expand")}
                  title={t("player.expand")}
                  onClick={() => setExpanded(true)}
                >
                  <Icon name="expand" size={16} />
                </button>
                <button
                  type="button"
                  class="icon-button small"
                  aria-label={t("player.close")}
                  title={t("player.close")}
                  onClick={() => stop()}
                >
                  <Icon name="x" size={16} />
                </button>
              </div>
            </section>
          </Show>
          <Show when={expanded() && episode()}>
            <ExpandedPlayer onOpenEntry={props.onOpenEntry} />
          </Show>
        </>
      )}
    </Show>
  );
}
