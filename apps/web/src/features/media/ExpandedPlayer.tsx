// The full-screen player: artwork, large controls and the transcript beside
// them. A modal <dialog>: Esc (or the collapse button) goes back to the bar.
// Loaded the first time it opens.

import { createQuery } from "@tanstack/solid-query";
import { lazy, onCleanup, onMount, Show } from "solid-js";
import { fetchEntry, keys } from "../../api/queries";
import { Icon } from "../../components/Icon";
import { t } from "../../i18n";
import { hasTranscript } from "./media";
import { Artwork, PlayerExtras, Scrubber, Transport } from "./PlayerBar";
import { episode, play, setExpanded } from "./player";

const TranscriptView = lazy(() => import("./Transcript"));

export default function ExpandedPlayer(props: { onOpenEntry: (id: number) => void }) {
  let dialog: HTMLDialogElement | undefined;
  onMount(() => {
    if (dialog && !dialog.open) dialog.showModal();
  });
  onCleanup(() => {
    if (dialog?.open) dialog.close();
  });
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
                onClick={() => dialog?.close()}
              >
                <Icon name="collapse" />
              </button>
              <span class="label xp-label">{t("player.label")}</span>
              <button
                type="button"
                class="cell"
                onClick={() => {
                  const entryId = ep().entryId;
                  dialog?.close();
                  props.onOpenEntry(entryId);
                }}
              >
                <Icon name="article" size={16} />
                {t("player.show_notes")}
              </button>
            </header>
            <div class="xp-body" classList={{ "with-transcript": withTranscript() }}>
              <div class="xp-main">
                <Artwork src={ep().image} class="xp-art" />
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
    </dialog>
  );
}
