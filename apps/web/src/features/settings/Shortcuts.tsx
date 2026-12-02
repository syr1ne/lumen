// Settings › Shortcuts: every command with its keys. Click a key to change
// it, then press the new keys (Esc cancels; for a sequence like G S, press
// the second key within a second). A key another command uses is never
// saved as a clash: swap the two, take it over, or cancel.

import { createSignal, For, onCleanup, onMount, Show } from "solid-js";
import { confirmAction } from "../../components/Confirm";
import { focusAfterRemoval, refocus } from "../../components/focus";
import { Icon } from "../../components/Icon";
import { toast } from "../../components/Toasts";
import { t } from "../../i18n";
import { type Conflict, displayKeys, isModifierOnly, keyName } from "../../lib/shortcuts";
import { bind, isCustom, keysOf, reset, resetAll, unbind } from "../commands/bindings";
import { Keys } from "../commands/Palette";
import { CATEGORIES, CATEGORY_LABELS, COMMAND_DEFS, type CommandDef } from "../commands/registry";

/** The key being recorded: replacing key `index` of a command, or adding one. */
interface Recording {
  id: string;
  index: number | undefined;
}

/** A change that would clash, waiting for a decision. */
interface Pending {
  id: string;
  index: number | undefined;
  /** The new keys; undefined when it's a reset to the defaults. */
  keys: string | undefined;
  conflicts: Conflict[];
  canSwap: boolean;
}

const labelOf = (id: string) => {
  const def = COMMAND_DEFS.find((d) => d.id === id);
  return def ? t(def.label) : id;
};

export default function Shortcuts() {
  const [recording, setRecording] = createSignal<Recording>();
  const [first, setFirst] = createSignal<string>();
  const [pending, setPending] = createSignal<Pending>();
  let timer: ReturnType<typeof setTimeout> | undefined;

  const stop = () => {
    clearTimeout(timer);
    setRecording(undefined);
    setFirst(undefined);
  };
  const start = (id: string, index: number | undefined) => {
    stop();
    setPending(undefined);
    setRecording({ id, index });
  };
  const finish = (keys: string) => {
    const r = recording();
    stop();
    if (!r) return;
    const result = bind(r.id, r.index, keys);
    if (!result.ok) setPending({ ...r, keys, conflicts: result.conflicts, canSwap: result.canSwap });
  };
  const resolve = (mode: "replace" | "swap") => {
    const p = pending();
    if (!p) return;
    const result = p.keys === undefined ? reset(p.id, "replace") : bind(p.id, p.index, p.keys, mode);
    setPending(result.ok ? undefined : { ...p, conflicts: result.conflicts, canSwap: result.canSwap });
  };
  const resetOne = (id: string) => {
    setPending(undefined);
    const result = reset(id);
    if (!result.ok)
      setPending({ id, index: undefined, keys: undefined, conflicts: result.conflicts, canSwap: false });
  };

  onMount(() => {
    const onKey = (e: KeyboardEvent) => {
      if (!recording()) return;
      e.preventDefault();
      e.stopPropagation();
      const name = keyName(e);
      if (isModifierOnly(name)) return;
      if (name === "escape") {
        stop();
        return;
      }
      const head = first();
      if (head !== undefined) {
        finish(`${head} ${name}`);
      } else if (/^(mod|ctrl|meta|alt)\+/.test(name)) {
        // Chords with ⌘, Ctrl or Alt don't start sequences.
        finish(name);
      } else {
        // Wait a moment for the second key of a sequence.
        setFirst(name);
        timer = setTimeout(() => finish(name), 1000);
      }
    };
    window.addEventListener("keydown", onKey, true);
    onCleanup(() => {
      window.removeEventListener("keydown", onKey, true);
      clearTimeout(timer);
    });
  });

  const Row = (props: { def: CommandDef }) => {
    const id = props.def.id;
    const isRecording = (index: number | undefined) => recording()?.id === id && recording()?.index === index;
    const recordingLabel = () => {
      const head = first();
      return head ? `${displayKeys(head)} …` : t("shortcuts.press_keys");
    };
    return (
      <li class="shortcut-row" data-recording={recording()?.id === id ? "" : undefined}>
        <span class="shortcut-name">
          {t(props.def.label)}
          <Show when={isCustom(id)}>
            <span class="badge">{t("shortcuts.custom")}</span>
          </Show>
        </span>
        <span class="shortcut-keys">
          <For each={keysOf(props.def)}>
            {(keys, i) => (
              <span class="key-chip">
                <button
                  type="button"
                  class="key-button"
                  aria-pressed={isRecording(i())}
                  aria-label={t("shortcuts.change_key", {
                    keys: displayKeys(keys),
                    command: t(props.def.label),
                  })}
                  onClick={() => start(id, i())}
                >
                  <Show when={isRecording(i())} fallback={<Keys keys={keys} />}>
                    <span class="recording">{recordingLabel()}</span>
                  </Show>
                </button>
                <button
                  type="button"
                  class="key-remove"
                  aria-label={t("shortcuts.remove_key", {
                    keys: displayKeys(keys),
                    command: t(props.def.label),
                  })}
                  onClick={(e) => {
                    focusAfterRemoval(e.currentTarget, ".key-chip");
                    stop();
                    setPending(undefined);
                    unbind(id, i());
                  }}
                >
                  <Icon name="x" size={14} />
                </button>
              </span>
            )}
          </For>
          <button
            type="button"
            class="key-button add"
            aria-pressed={isRecording(undefined)}
            aria-label={t("shortcuts.add_key", { command: t(props.def.label) })}
            onClick={() => start(id, undefined)}
          >
            <Show when={isRecording(undefined)} fallback={<Icon name="plus" size={14} />}>
              <span class="recording">{recordingLabel()}</span>
            </Show>
          </button>
          <Show when={isCustom(id)}>
            <button
              type="button"
              class="button small"
              onClick={(e) => {
                const add = e.currentTarget.parentElement?.querySelector(".key-button.add");
                resetOne(id);
                // Back to the defaults, Reset goes: focus to the row's Add key.
                refocus(add);
              }}
            >
              {t("shortcuts.reset")}
            </button>
          </Show>
        </span>
        <Show when={pending()?.id === id ? pending() : undefined}>
          {(p) => (
            <div class="shortcut-conflict" role="alert">
              <p>
                {t("shortcuts.conflict", {
                  keys: p()
                    .conflicts.flatMap((c) => c.keys)
                    .map((k) => displayKeys(k))
                    .join(", "),
                  commands: p()
                    .conflicts.map((c) => labelOf(c.id))
                    .join("”, “"),
                })}
              </p>
              <div class="cells">
                <Show when={p().canSwap}>
                  <button type="button" class="cell" onClick={() => resolve("swap")}>
                    {t("shortcuts.swap")}
                  </button>
                </Show>
                <button type="button" class="cell primary" onClick={() => resolve("replace")}>
                  {t("shortcuts.replace")}
                </button>
                <button type="button" class="cell" onClick={() => setPending(undefined)}>
                  {t("action.cancel")}
                </button>
              </div>
            </div>
          )}
        </Show>
      </li>
    );
  };

  return (
    <div class="settings-column">
      <section class="settings-section shortcut-settings">
        <h2>{t("shortcuts.title")}</h2>
        <p class="muted small">{t("shortcuts.intro")}</p>
        <div class="row">
          <button
            type="button"
            class="button"
            onClick={async () => {
              if (!(await confirmAction(t("shortcuts.reset_all_confirm"), t("shortcuts.reset_all")))) return;
              stop();
              setPending(undefined);
              resetAll();
              toast({ title: t("shortcuts.all_reset") });
            }}
          >
            {t("shortcuts.reset_all")}
          </button>
        </div>
        <For each={CATEGORIES}>
          {(category) => (
            <div class="shortcut-group">
              <h3 class="label">{t(CATEGORY_LABELS[category])}</h3>
              <ul class="shortcut-list">
                <For each={COMMAND_DEFS.filter((d) => d.category === category)}>
                  {(def) => <Row def={def} />}
                </For>
              </ul>
            </div>
          )}
        </For>
      </section>
    </div>
  );
}
