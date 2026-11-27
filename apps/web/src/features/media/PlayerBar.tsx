import { Show } from "solid-js";
import { Icon } from "../../components/Icon";
import { t } from "../../i18n";
import { clock } from "./media";
import { duration, episode, playing, rate, seek, setRate, skip, stop, time, toggle } from "./player";

const RATES = [1, 1.25, 1.5, 1.75, 2, 0.75];

/** The podcast player, docked under the panes while an episode is loaded. */
export function PlayerBar() {
  return (
    <Show when={episode()}>
      {(ep) => (
        <section class="player-bar" aria-label={t("player.label")}>
          <button
            type="button"
            class="icon-button"
            aria-label={t("player.back15")}
            title={t("player.back15")}
            onClick={() => skip(-15)}
          >
            <Icon name="rewind" />
          </button>
          <button
            type="button"
            class="icon-button play"
            aria-label={playing() ? t("player.pause") : t("player.play")}
            onClick={toggle}
          >
            <Icon name={playing() ? "pause" : "play"} filled />
          </button>
          <button
            type="button"
            class="icon-button"
            aria-label={t("player.forward30")}
            title={t("player.forward30")}
            onClick={() => skip(30)}
          >
            <Icon name="forward" />
          </button>
          <div class="player-info">
            <span class="player-title">{ep().title}</span>
            <span class="muted small">{ep().feedTitle}</span>
          </div>
          <span class="player-time">{clock(time())}</span>
          <input
            class="player-seek"
            type="range"
            min="0"
            max={Math.max(1, Math.floor(duration()))}
            value={Math.floor(time())}
            aria-label={t("player.position")}
            onInput={(e) => seek(Number(e.currentTarget.value))}
          />
          <span class="player-time">{duration() ? clock(duration()) : "–:––"}</span>
          <button
            type="button"
            class="toggle"
            aria-label={t("player.speed")}
            title={t("player.speed")}
            onClick={() => setRate(RATES[(RATES.indexOf(rate()) + 1) % RATES.length] ?? 1)}
          >
            {rate()}×
          </button>
          <button type="button" class="icon-button" aria-label={t("player.close")} onClick={stop}>
            <Icon name="x" />
          </button>
        </section>
      )}
    </Show>
  );
}
