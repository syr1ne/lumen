import { createMemo, For, Show } from "solid-js";
import { currentRules, segments } from "../lib/spotlight";

/** Text with Spotlight matches highlighted. */
export function Spot(props: { text: string }) {
  const parts = createMemo(() => segments(currentRules(), props.text));
  return (
    <For each={parts()}>
      {(p) => (
        <Show when={p.color} fallback={p.text}>
          {(color) => (
            <mark class="spot" style={{ "--spot": color() }}>
              {p.text}
            </mark>
          )}
        </Show>
      )}
    </For>
  );
}
