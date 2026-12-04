// The full-screen player: artwork, large controls and the transcript beside
// them. A modal <dialog>: Esc (or the collapse button) goes back to the bar.
// Loaded the first time it opens.

import { createQuery } from "@tanstack/solid-query";
import { onCleanup, onMount, Show } from "solid-js";
import { fetchEntry, keys } from "../../api/queries";
import { Icon } from "../../components/Icon";
import { modalOpened } from "../../components/modal";
import { t } from "../../i18n";
import { boxyWave, WAVES, waveTrigger } from "../../lib/boxyWave";
import { lazyPart } from "../../lib/lazyPart";
import { hasTranscript } from "./media";
import { Artwork, PlayerExtras, Scrubber, Transport } from "./PlayerBar";
import { episode, play, setExpanded } from "./player";

const TranscriptView = lazyPart(() => import("./Transcript"));

export default function ExpandedPlayer(props: { onOpenEntry: (id: number) => void }) {
  let dialog: HTMLDialogElement | undefined;
  let toastHost: HTMLDivElement | undefined;
  // It comes and goes with the pixel dissolve (lib/boxyWave): captured as it
  // closes, then the dialog goes at once and the ash carries on alone.
  onMount(() => {
    if (!dialog || dialog.open) return;
    const run = waveTrigger("player-full");
    dialog.classList.toggle("waving", run.animate);
    dialog.showModal();
    if (toastHost) onCleanup(modalOpened(toastHost));
    if (run.animate) void boxyWave(dialog, "appear", { ...WAVES.large, signal: run.signal });
  });
  const close = () => {
    if (!dialog?.open) return;
    const run = waveTrigger("player-full");
    if (run.animate) void boxyWave(dialog, "disappear", { ...WAVES.large, signal: run.signal });
    dialog.close();
  };
  onCleanup(close);
  const id = () => episode()?.entryId ?? 0;
  const entry = createQuery(() => ({
    queryKey: keys.entry(id()),
    queryFn: () => fetchEntry(id()),
    enabled: id() > 0,
  }));
  const withTranscript = () => !!entry.data && hasTranscript(entry.data);
  return (
    <dialog
      ref={dialog}
      class="expanded-player"
      aria-label={t("player.label")}
      onClose={() => setExpanded(false)}
      onCancel={(e) => {
        // Escape: closed here, so it goes with the dissolve.
        e.preventDefault();
        close();
      }}
    >
      <Show when={episode()}>
        {(ep) => (
          <>
            <header class="xp-bar cells">
              <button
                type="button"
                class="icon-button"
                aria-label={t("player.collapse")}
                title={t("player.collapse")}
                onClick={() => close()}
              >
                <Icon name="collapse" />
              </button>
              <span class="label xp-label">{t("player.label")}</span>
              <button
                type="button"
                class="cell"
                onClick={() => {
                  const entryId = ep().entryId;
                  close();
                  props.onOpenEntry(entryId);
                }}
              >
                <Icon name="article" size={16} />
                {t("player.show_notes")}
              </button>
            </header>
            <div class="xp-body" classList={{ "with-transcript": withTranscript() }}>
              <div class="xp-main">
                <Artwork src={ep().image} class="xp-art" size={320} />
                <h2 class="xp-title">{ep().title}</h2>
                <p class="xp-feed label">{ep().feedTitle}</p>
                <Scrubber />
                <Transport big />
                <PlayerExtras />
              </div>
              <Show when={withTranscript()}>
                <aside class="xp-transcript">
                  <TranscriptView entryId={ep().entryId} onPlay={(at) => play(ep(), at)} />
                </aside>
              </Show>
            </div>
          </>
        )}
      </Show>
      <div ref={toastHost} class="toast-host" />
    </dialog>
  );
}
