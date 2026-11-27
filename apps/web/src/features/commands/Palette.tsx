import { A, useNavigate } from "@solidjs/router";
import { createEffect, createMemo, createSignal, For, Show } from "solid-js";
import { useLibrary, useSmartFolders } from "../../api/queries";
import { isDesktop } from "../../api/transport";
import { Dialog } from "../../components/Dialog";
import { Icon, type IconName } from "../../components/Icon";
import { toast } from "../../components/Toasts";
import { type Key, t, tIn } from "../../i18n";
import { chordsOf, displayChord, displayKeys } from "../../lib/shortcuts";
import { useUser } from "../auth/AuthGate";
import { type ReaderState, scopeTitle, VIEW_KEYS } from "../layout/state";
import {
  helpOpen,
  paletteOpen,
  setHelpOpen,
  setListDialog,
  setPaletteOpen,
  setSearchOpen,
} from "../layout/ui";
import { shareUrl } from "../library/ListDialog";
import { TABS } from "../settings/SettingsPage";
import { isCustom, keysOf } from "./bindings";
import type { Command } from "./commands";
import { CATEGORIES, CATEGORY_LABELS, type Category } from "./registry";

interface Item {
  id: string;
  label: string;
  hint?: string;
  /** English label and hint, so English words find translated items. */
  en?: string;
  keys?: string;
  icon: IconName;
  run: () => void;
}

/**
 * Lower scores rank first; undefined means no match. Every query word in the
 * text (any order) is a strong match (under 100); otherwise the query's
 * letters in order, with a penalty for gaps.
 */
export function fuzzyScore(query: string, text: string): number | undefined {
  const q = query.toLowerCase().trim();
  if (!q) return 0;
  const s = text.toLowerCase();
  const words = q.split(/\s+/);
  if (words.every((w) => s.includes(w))) return Math.min(99, s.indexOf(words[0] ?? ""));
  let at = 0;
  let gaps = 0;
  for (const ch of q.replace(/\s+/g, "")) {
    const found = s.indexOf(ch, at);
    if (found < 0) return undefined;
    gaps += found - at;
    at = found + 1;
  }
  return 100 + gaps;
}

const CATEGORY_ICONS: Record<Category, IconName> = {
  navigate: "chevron",
  entry: "article",
  timeline: "all",
  subscriptions: "rss",
  media: "audio",
  layout: "panel-left",
  app: "settings",
};
const VIEW_ICONS: IconName[] = ["article", "social", "image", "video", "audio", "bell"];
const VIEW_COMMANDS = [
  "view.articles",
  "view.social",
  "view.pictures",
  "view.videos",
  "view.audio",
  "view.notifications",
];

const english = (label: Key, hint?: Key) => `${tIn("en", label)} ${hint ? tIn("en", hint) : ""}`;

async function copy(text: string, done: Key) {
  try {
    await navigator.clipboard.writeText(text);
    toast({ title: t(done) });
  } catch {
    toast({ title: t("palette.copy_failed") });
  }
}

export function Palette(props: { commands: () => Command[]; state: ReaderState }) {
  const navigate = useNavigate();
  const library = useLibrary();
  const smartFolders = useSmartFolders();
  const user = useUser();
  const [query, setQuery] = createSignal("");
  const [active, setActive] = createSignal(0);
  const close = () => {
    setPaletteOpen(false);
    setQuery("");
    setActive(0);
  };
  // Everything the palette can do, before filtering.
  const all = createMemo<Item[]>(() => {
    const lib = library.data;
    const commands: Item[] = props
      .commands()
      .filter((c) => !c.keyOnly)
      .map((c) => {
        const first = keysOf(c)[0];
        const view = VIEW_ICONS[VIEW_COMMANDS.indexOf(c.id)];
        return {
          id: c.id,
          label: t(c.label),
          hint: t(CATEGORY_LABELS[c.category]),
          en: english(c.label, CATEGORY_LABELS[c.category]),
          ...(first !== undefined && { keys: displayKeys(first) }),
          icon: view ?? CATEGORY_ICONS[c.category],
          run: c.run,
        };
      });
    const folders: Item[] = (lib?.folders ?? []).map((f) => ({
      id: `folder-${f.id}`,
      label: f.name,
      hint: t("nav.folder"),
      en: `${f.name} ${tIn("en", "nav.folder")}`,
      icon: "folder",
      run: () => navigate(`/folder/${f.id}`),
    }));
    // Each feed once (legacy listed every feed twice).
    const feeds: Item[] = (lib?.subscriptions ?? []).map((s) => {
      const view = VIEW_KEYS[s.view_type] ?? "view.articles";
      return {
        id: `feed-${s.id}`,
        label: s.title,
        hint: t("palette.feed_in", { view: t(view) }),
        en: `${s.title} ${tIn("en", "palette.feed_in", { view: tIn("en", view) })}`,
        icon: VIEW_ICONS[s.view_type] ?? "rss",
        run: () => navigate(`/feed/${s.feed_id}`),
      };
    });
    const smart: Item[] = (smartFolders.data ?? []).map((f) => ({
      id: `smart-${f.id}`,
      label: f.name,
      hint: t("nav.smart_folder"),
      en: `${f.name} ${tIn("en", "nav.smart_folder")}`,
      icon: "search",
      run: () => navigate(`/smart/${f.id}`),
    }));
    const lists: Item[] = (lib?.lists ?? []).flatMap((l) => {
      const hint = t("nav.list");
      const items: Item[] = [
        {
          id: `list-${l.id}`,
          label: l.title,
          hint,
          en: `${l.title} ${tIn("en", "nav.list")}`,
          icon: l.is_public ? "share" : "all",
          run: () => navigate(`/list/${l.id}`),
        },
        {
          id: `list-edit-${l.id}`,
          label: t("palette.edit_list", { list: l.title }),
          hint,
          en: tIn("en", "palette.edit_list", { list: l.title }),
          icon: "edit",
          run: () => setListDialog(l.id),
        },
        {
          id: `list-id-${l.id}`,
          label: t("palette.copy_list_id", { list: l.title }),
          hint,
          en: tIn("en", "palette.copy_list_id", { list: l.title }),
          icon: "text",
          run: () => void copy(String(l.id), "palette.list_id_copied"),
        },
      ];
      if (l.is_public) {
        items.push(
          {
            id: `list-url-${l.id}`,
            label: t("palette.copy_list_url", { list: l.title }),
            hint,
            en: tIn("en", "palette.copy_list_url", { list: l.title }),
            icon: "share",
            run: () => void copy(shareUrl(l), "palette.list_url_copied"),
          },
          {
            id: `list-page-${l.id}`,
            label: t("palette.open_list_page", { list: l.title }),
            hint,
            en: tIn("en", "palette.open_list_page", { list: l.title }),
            icon: "external",
            run: () => window.open(shareUrl(l), "_blank", "noopener,noreferrer"),
          },
        );
      }
      return items;
    });
    const settings: Item[] = TABS.filter(
      (x) => (!x.admin || user().is_admin) && (!x.desktop || isDesktop()),
    ).map((x) => ({
      id: `settings-${x.id}`,
      label: t("palette.settings_tab", { name: t(x.label) }),
      hint: t("nav.settings"),
      en: `${tIn("en", "palette.settings_tab", { name: tIn("en", x.label) })} ${tIn("en", "nav.settings")}`,
      icon: "settings",
      run: () => navigate(`/settings/${x.id}`),
    }));
    return [...commands, ...folders, ...feeds, ...smart, ...lists, ...settings];
  });
  // Full-text search: the list on screen, and everything.
  const searches = (q: string): Item[] => {
    const scope = props.state.scope();
    const out: Item[] = [];
    // A smart folder is a saved search: words don't combine with it.
    if (scope.kind !== "all" && scope.kind !== "smart") {
      out.push({
        id: "search-here",
        label: t("palette.search_here", {
          list: scopeTitle(scope, library.data, smartFolders.data),
          query: q,
        }),
        hint: t("palette.full_text"),
        icon: "search",
        run: () => {
          props.state.setQuery(q);
          setSearchOpen(true);
        },
      });
    }
    out.push({
      id: "search-all",
      label: t("palette.search_everything", { query: q }),
      hint: t("palette.full_text"),
      icon: "search",
      run: () => {
        navigate(`/?q=${encodeURIComponent(q)}`);
        setSearchOpen(true);
      },
    });
    return out;
  };
  const items = createMemo<Item[]>(() => {
    const q = query().trim();
    const ranked = all()
      .map((item) => {
        const shown = fuzzyScore(q, `${item.label} ${item.hint ?? ""}`);
        const en = item.en ? fuzzyScore(q, item.en) : undefined;
        const score = shown === undefined ? en : en === undefined ? shown : Math.min(shown, en);
        return { item, score };
      })
      .filter((x): x is { item: Item; score: number } => x.score !== undefined)
      .sort((a, b) => a.score - b.score);
    const top = ranked.slice(0, 50).map((x) => x.item);
    if (!q) return top;
    // Searching leads, unless a command, feed or folder matched well.
    const at = (ranked[0]?.score ?? 100) < 100 ? 1 : 0;
    return [...top.slice(0, at), ...searches(q), ...top.slice(at)];
  });
  // Keep the active row in view while arrowing through.
  createEffect(() => {
    const id = items()[active()]?.id;
    if (id) document.getElementById(`palette-${id}`)?.scrollIntoView?.({ block: "nearest" });
  });
  const choose = (item: Item | undefined) => {
    if (!item) return;
    close();
    item.run();
  };
  const onKey = (e: KeyboardEvent) => {
    const n = items().length;
    if (e.key === "ArrowDown") {
      e.preventDefault();
      if (n > 0) setActive((i) => (i + 1) % n);
    } else if (e.key === "ArrowUp") {
      e.preventDefault();
      if (n > 0) setActive((i) => (i - 1 + n) % n);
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
              <Icon name={item.icon} size={16} />
              <span class="palette-label">{item.label}</span>
              <Show when={item.hint}>
                <span class="palette-hint">{item.hint}</span>
              </Show>
              <Show when={item.keys}>
                <kbd>{item.keys}</kbd>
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

/** One binding as keys: a sequence shows each key ("G" "S"). */
export function Keys(props: { keys: string }) {
  return (
    <span class="keys">
      <For each={chordsOf(props.keys)}>{(chord) => <kbd>{displayChord(chord)}</kbd>}</For>
    </span>
  );
}

export function HelpSheet(props: { commands: () => Command[] }) {
  const groups = createMemo(() =>
    CATEGORIES.map((category) => ({
      category,
      commands: props.commands().filter((c) => c.category === category && keysOf(c).length > 0),
    })).filter((g) => g.commands.length > 0),
  );
  const close = () => setHelpOpen(false);
  return (
    <Dialog open={helpOpen()} onClose={close} title={t("command.help")} class="help-sheet">
      <p class="muted small">
        {t("shortcuts.help_intro")}{" "}
        <A href="/settings/shortcuts" onClick={close}>
          {t("shortcuts.change")}
        </A>
      </p>
      <For each={groups()}>
        {(g) => (
          <section class="help-group">
            <h3 class="label">{t(CATEGORY_LABELS[g.category])}</h3>
            <dl class="shortcuts">
              <For each={g.commands}>
                {(c) => (
                  <>
                    <dt>
                      <For each={keysOf(c)}>{(k) => <Keys keys={k} />}</For>
                    </dt>
                    <dd>
                      {t(c.label)}
                      <Show when={isCustom(c.id)}>
                        <span class="badge">{t("shortcuts.custom")}</span>
                      </Show>
                    </dd>
                  </>
                )}
              </For>
            </dl>
          </section>
        )}
      </For>
    </Dialog>
  );
}
