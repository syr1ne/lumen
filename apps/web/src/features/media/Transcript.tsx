import { createQuery } from "@tanstack/solid-query";
import { createEffect, createMemo, For, Match, on, Switch } from "solid-js";
import { api, unwrap } from "../../api/client";
import { keys } from "../../api/queries";
import { Spinner } from "../../components/Spinner";
import { t } from "../../i18n";
import { errorText } from "../../lib/errors";
import { clock } from "./media";
import { episode, seek, time } from "./player";

/**
 * An episode's transcript. While that episode plays, the current line is
 * highlighted; clicking a line jumps there.
 */
export function TranscriptView(props: { entryId: number; onPlay: () => void }) {
  const query = createQuery(() => ({
    queryKey: keys.transcript(props.entryId),
    queryFn: () =>
      unwrap(api.GET("/api/v1/entries/{id}/transcript", { params: { path: { id: props.entryId } } })),
    staleTime: Number.POSITIVE_INFINITY,
  }));
  const thisPlaying = () => episode()?.entryId === props.entryId;
  const current = createMemo(() => {
    if (!thisPlaying()) return -1;
    const cues = query.data?.cues ?? [];
    const now = time();
    let found = -1;
    for (let i = 0; i < cues.length; i++) {
      if ((cues[i]?.start ?? 0) <= now) found = i;
      else break;
    }
    return found;
  });
  // Keep the current line in view as it moves.
  let list: HTMLOListElement | undefined;
  createEffect(
    on(current, (i) => {
      if (i >= 0) list?.children[i]?.scrollIntoView?.({ block: "nearest" });
    }),
  );
  return (
    <section class="transcript" aria-label={t("transcript.label")}>
      <h2>{t("transcript.label")}</h2>
      <Switch>
        <Match when={query.isPending}>
          <Spinner label={t("status.loading")} />
        </Match>
        <Match when={query.isError}>
          <p class="muted">{errorText(query.error)}</p>
        </Match>
        <Match when={query.data && query.data.cues.length > 0}>
          <ol class="cues" ref={list}>
            <For each={query.data?.cues}>
              {(cue, i) => (
                <li classList={{ current: i() === current() }}>
                  <button
                    type="button"
                    class="cue"
                    onClick={() => {
                      if (!thisPlaying()) props.onPlay();
                      seek(cue.start);
                    }}
                  >
                    <time>{clock(cue.start)}</time>
                    <span>
                      {cue.speaker ? <strong>{cue.speaker}: </strong> : null}
                      {cue.text}
                    </span>
                  </button>
                </li>
              )}
            </For>
          </ol>
        </Match>
        <Match when={query.data}>
          <For each={query.data?.paragraphs}>{(p) => <p>{p}</p>}</For>
        </Match>
      </Switch>
    </section>
  );
}
