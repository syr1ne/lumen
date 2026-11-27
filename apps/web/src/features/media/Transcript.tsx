// An episode's transcript. While that episode plays, the current line is
// highlighted (or shown alone, in "current line" mode) and followed; a click
// on a line plays from there. Search narrows the lines; Copy takes the text.
// Loaded with the first transcript shown.

import { createQuery } from "@tanstack/solid-query";
import { createEffect, createMemo, createSignal, For, Match, on, Show, Switch } from "solid-js";
import { api, type Schemas, unwrap } from "../../api/client";
import { keys } from "../../api/queries";
import { Icon } from "../../components/Icon";
import { Spinner } from "../../components/Spinner";
import { t } from "../../i18n";
import { errorText } from "../../lib/errors";
import { setTranscriptMode, transcriptMode } from "../../lib/prefs";
import { copyLink } from "./gallery";
import { clock } from "./media";
import { episode, playing, time } from "./player";

type Cue = Schemas["Transcript"]["cues"][number];

/** The line changes this much before its start, as the words begin. */
const LEAD = 0.25;

/** The cue being spoken at `now` (cues are in time order), or -1. */
export function cueAt(cues: readonly Pick<Cue, "start">[], now: number): number {
  let lo = 0;
  let hi = cues.length;
  while (lo < hi) {
    const mid = (lo + hi) >> 1;
    if ((cues[mid]?.start ?? 0) <= now + LEAD) lo = mid + 1;
    else hi = mid;
  }
  return lo - 1;
}

/** Each cue's speaker, only where the speaker changes. */
export function speakerTurns(cues: readonly Pick<Cue, "speaker">[]): (string | undefined)[] {
  let last: string | null | undefined;
  return cues.map((c) => {
    const show = c.speaker && c.speaker !== last ? c.speaker : undefined;
    if (c.speaker) last = c.speaker;
    return show;
  });
}

/** The transcript as plain text: a timestamp, the speaker at each turn, the words. */
export function transcriptText(cues: readonly Cue[]): string {
  const turns = speakerTurns(cues);
  return cues.map((c, i) => `[${clock(c.start)}] ${turns[i] ? `${turns[i]}: ` : ""}${c.text}`).join("\n");
}

/** Lines matching every word of `query` (case-insensitive), as indexes. */
export function searchCues(cues: readonly Pick<Cue, "text" | "speaker">[], query: string): number[] {
  const words = query.toLowerCase().split(/\s+/).filter(Boolean);
  const out: number[] = [];
  if (words.length === 0) return out;
  cues.forEach((c, i) => {
    const text = `${c.speaker ?? ""} ${c.text}`.toLowerCase();
    if (words.every((w) => text.includes(w))) out.push(i);
  });
  return out;
}

export function TranscriptView(props: { entryId: number; onPlay: (at?: number) => void }) {
  const query = createQuery(() => ({
    queryKey: keys.transcript(props.entryId),
    queryFn: () =>
      unwrap(api.GET("/api/v1/entries/{id}/transcript", { params: { path: { id: props.entryId } } })),
    staleTime: Number.POSITIVE_INFINITY,
  }));
  const cues = () => query.data?.cues ?? [];
  const thisPlaying = () => episode()?.entryId === props.entryId;
  const current = createMemo(() => (thisPlaying() ? cueAt(cues(), time()) : -1));
  const turns = createMemo(() => speakerTurns(cues()));
  const [search, setSearch] = createSignal("");
  const [follow, setFollow] = createSignal(true);
  const matches = createMemo(() => searchCues(cues(), search()));
  const shown = createMemo(() => (search().trim() ? matches() : cues().map((_, i) => i)));
  const lineMode = () => transcriptMode() === "line" && !search().trim();

  // Follow the current line while it plays.
  let list: HTMLOListElement | undefined;
  createEffect(
    on(current, (i) => {
      if (i < 0 || !follow() || lineMode() || !playing()) return;
      list?.querySelector(`[data-cue="${i}"]`)?.scrollIntoView?.({ block: "nearest" });
    }),
  );

  const playFrom = (start: number) => props.onPlay(start);
  const copy = () => {
    const text = query.data?.cues.length
      ? transcriptText(query.data.cues)
      : (query.data?.paragraphs ?? []).join("\n\n");
    void copyLink(text, t("transcript.copied"));
  };

  return (
    <section class="transcript" aria-label={t("transcript.label")}>
      <div class="transcript-head">
        <h2>{t("transcript.label")}</h2>
        <Show when={query.data}>
          <button
            type="button"
            class="icon-button small"
            aria-label={t("transcript.copy")}
            title={t("transcript.copy")}
            onClick={copy}
          >
            <Icon name="copy" size={16} />
          </button>
        </Show>
      </div>
      <Switch>
        <Match when={query.isPending}>
          <Spinner label={t("status.loading")} />
        </Match>
        <Match when={query.isError}>
          <p class="muted">{errorText(query.error)}</p>
        </Match>
        <Match when={cues().length > 0}>
          <div class="transcript-tools cells">
            <fieldset class="transcript-mode cells">
              <legend class="visually-hidden">{t("transcript.view")}</legend>
              <button
                type="button"
                class="toggle"
                aria-pressed={transcriptMode() === "line"}
                onClick={() => setTranscriptMode("line")}
              >
                {t("transcript.current_line")}
              </button>
              <button
                type="button"
                class="toggle"
                aria-pressed={transcriptMode() === "full"}
                onClick={() => setTranscriptMode("full")}
              >
                {t("transcript.full")}
              </button>
            </fieldset>
            <Show when={!lineMode()}>
              <button
                type="button"
                class="toggle"
                aria-pressed={follow()}
                title={t("transcript.follow_hint")}
                onClick={() => setFollow(!follow())}
              >
                {t("transcript.follow")}
              </button>
            </Show>
            <input
              type="search"
              class="transcript-search"
              placeholder={t("transcript.search")}
              aria-label={t("transcript.search")}
              value={search()}
              onInput={(e) => setSearch(e.currentTarget.value)}
            />
          </div>
          <Show when={search().trim()}>
            <p class="muted small" aria-live="polite">
              {t("transcript.matches", { n: matches().length })}
            </p>
          </Show>
          <Show
            when={!lineMode()}
            fallback={
              <LineView
                cues={cues()}
                current={current()}
                speaker={(i) => cues()[i]?.speaker ?? undefined}
                playing={thisPlaying()}
                onPlay={playFrom}
                onStart={() => props.onPlay()}
              />
            }
          >
            <ol class="cues" ref={list}>
              <For each={shown()}>
                {(i) => {
                  const cue = () => cues()[i];
                  return (
                    <li data-cue={i} classList={{ current: i === current() }}>
                      <button type="button" class="cue" onClick={() => playFrom(cue()?.start ?? 0)}>
                        <time>{clock(cue()?.start ?? 0)}</time>
                        <span>
                          {turns()[i] || (search().trim() && cue()?.speaker) ? (
                            <strong class="speaker">{cue()?.speaker}: </strong>
                          ) : null}
                          {cue()?.text}
                        </span>
                      </button>
                    </li>
                  );
                }}
              </For>
            </ol>
          </Show>
        </Match>
        <Match when={query.data}>
          <For each={query.data?.paragraphs}>{(p) => <p>{p}</p>}</For>
        </Match>
      </Switch>
    </section>
  );
}

/** "Current line" mode: the line being spoken, alone. */
function LineView(props: {
  cues: readonly Cue[];
  current: number;
  speaker: (i: number) => string | undefined;
  playing: boolean;
  onPlay: (at: number) => void;
  onStart: () => void;
}) {
  const i = () => Math.max(0, props.current);
  const cue = () => props.cues[i()];
  return (
    <div class="cue-stage" classList={{ idle: props.current < 0 }}>
      <p class="cue-line" aria-live="polite">
        <Show when={props.speaker(i())}>
          <strong class="speaker">{props.speaker(i())}: </strong>
        </Show>
        {cue()?.text}
      </p>
      <div class="cue-foot">
        <button
          type="button"
          class="cell"
          title={t("transcript.play_from")}
          onClick={() => props.onPlay(cue()?.start ?? 0)}
        >
          {clock(cue()?.start ?? 0)}
        </button>
        <span class="muted small">{t("transcript.line_of", { n: i() + 1, total: props.cues.length })}</span>
        <Show when={!props.playing}>
          <button type="button" class="cell" onClick={props.onStart}>
            {t("transcript.play_to_follow")}
          </button>
        </Show>
      </div>
    </div>
  );
}

export default TranscriptView;
