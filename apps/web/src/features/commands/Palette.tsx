import { useNavigate } from "@solidjs/router";
import { createMemo, createSignal, For, Show } from "solid-js";
import { useLibrary } from "../../api/queries";
import { Dialog } from "../../components/Dialog";
import { Icon } from "../../components/Icon";
import { t } from "../../i18n";
import { displayKeys } from "../../lib/shortcuts";
import { helpOpen, paletteOpen, setHelpOpen, setPaletteOpen } from "../layout/ui";
import { type Command, commandLabel } from "./commands";

interface Item {
  id: string;
  label: string;
  hint?: string;
  run: () => void;
}

/** Case-insensitive subsequence match; lower scores rank first. */
export function fuzzyScore(query: string, text: string): number | undefined {
  const q = query.toLowerCase().trim();
  if (!q) return 0;
  const s = text.toLowerCase();
  const direct = s.indexOf(q);
  if (direct >= 0) return direct;
  let at = 0;
  let gaps = 0;
  for (const ch of q) {
    const found = s.indexOf(ch, at);
    if (found < 0) return undefined;
    gaps += found - at;
    at = found + 1;
  }
  return 100 + gaps;
}

export function Palette(props: { commands: () => Command[] }) {
  const navigate = useNavigate();
  const library = useLibrary();
  const [query, setQuery] = createSignal("");
  const [active, setActive] = createSignal(0);
  const close = () => {
    setPaletteOpen(false);
    setQuery("");
    setActive(0);
  };
  const items = createMemo<Item[]>(() => {
    const all: Item[] = [
      ...props
        .commands()
        .filter((c) => !c.keyOnly)
        .map((c) => ({
          id: c.id,
          label: commandLabel(c),
          ...(c.keys && { hint: displayKeys(c.keys) }),
          run: c.run,
        })),
      ...(library.data?.folders ?? []).map((f) => ({
        id: `folder-${f.id}`,
        label: f.name,
        hint: t("nav.folder"),
        run: () => navigate(`/folder/${f.id}`),
      })),
      ...(library.data?.subscriptions ?? []).map((s) => ({
        id: `feed-${s.id}`,
        label: s.title,
        hint: t("nav.feed"),
        run: () => navigate(`/feed/${s.feed_id}`),
      })),
    ];
    return all
      .map((item) => ({ item, score: fuzzyScore(query(), item.label) }))
      .filter((x): x is { item: Item; score: number } => x.score !== undefined)
      .sort((a, b) => a.score - b.score)
      .slice(0, 50)
      .map((x) => x.item);
  });
  const choose = (item: Item | undefined) => {
    if (!item) return;
    close();
    item.run();
  };
  const onKey = (e: KeyboardEvent) => {
    if (e.key === "ArrowDown") {
      e.preventDefault();
      setActive((i) => Math.min(items().length - 1, i + 1));
    } else if (e.key === "ArrowUp") {
      e.preventDefault();
      setActive((i) => Math.max(0, i - 1));
    } else if (e.key === "Enter") {
      e.preventDefault();
      choose(items()[active()]);
    }
  };
  return (
    <Dialog open={paletteOpen()} onClose={close} title={t("command.palette")} class="palette">
      <div class="palette-input">
        <Icon name="search" />
        <input
          type="text"
          autofocus
          role="combobox"
          aria-expanded="true"
          aria-controls="palette-list"
          aria-activedescendant={items()[active()] ? `palette-${items()[active()]?.id}` : undefined}
          placeholder={t("palette.placeholder")}
          value={query()}
          onInput={(e) => {
            setQuery(e.currentTarget.value);
            setActive(0);
          }}
          onKeyDown={onKey}
        />
      </div>
      <div class="palette-list" id="palette-list" role="listbox">
        <For each={items()}>
          {(item, i) => (
            // biome-ignore lint/a11y/useKeyWithClickEvents: the combobox input handles the keyboard (arrows, Enter).
            <div
              id={`palette-${item.id}`}
              role="option"
              tabIndex={-1}
              aria-selected={i() === active()}
              classList={{ active: i() === active() }}
              onMouseMove={() => setActive(i())}
              onClick={() => choose(item)}
            >
              <span>{item.label}</span>
              <Show when={item.hint}>
                <kbd>{item.hint}</kbd>
              </Show>
            </div>
          )}
        </For>
        <Show when={items().length === 0}>
          <p class="muted">{t("palette.nothing")}</p>
        </Show>
      </div>
    </Dialog>
  );
}

export function HelpSheet(props: { commands: () => Command[] }) {
  return (
    <Dialog open={helpOpen()} onClose={() => setHelpOpen(false)} title={t("command.help")}>
      <dl class="shortcuts">
        <For each={props.commands().filter((c) => c.keys)}>
          {(c) => (
            <>
              <dt>
                <kbd>{displayKeys(c.keys ?? "")}</kbd>
              </dt>
              <dd>{commandLabel(c)}</dd>
            </>
          )}
        </For>
      </dl>
    </Dialog>
  );
}
