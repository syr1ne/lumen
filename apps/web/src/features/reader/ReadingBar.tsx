// Phones, while reading: the one bar of the reader, along the bottom (the
// toolbar on top is gone). Back, Read, Star, Read later and More, from the
// thumb's corner outward: the layout's side says which corner (the bar
// mirrors with it, styles/reader-phone.css). More opens a sheet with the
// rest of the toolbar. It slides away while scrolling down (phone.ts).

import { useNavigate } from "@solidjs/router";
import { createQuery } from "@tanstack/solid-query";
import type { Accessor } from "solid-js";
import { fetchEntry, keys } from "../../api/queries";
import { Icon, type IconName } from "../../components/Icon";
import { type MenuEntry, type MenuSpec, openMenu } from "../../components/Menu";
import { t } from "../../i18n";
import { safeUrl } from "../../lib/html";
import { READER_SIZE, readerSize, setReaderSize, setTheme, theme } from "../../lib/prefs";
import type { Command } from "../commands/commands";
import { drawerCovers } from "../layout/drawer";
import type { ReaderState } from "../layout/state";
import { listOnScreen } from "../media/gallery";
import { copyMenu } from "./actions";
import { readerInfo, readingBarHidden } from "./phone";

/** The text sizes the sheet offers (Settings has every one). */
const SIZES = [14, 16, 18, 20, 22, 24, 26].filter((n) => n >= READER_SIZE.min && n <= READER_SIZE.max);

export function ReadingBar(props: { state: ReaderState; commands: Accessor<Command[]> }) {
  const navigate = useNavigate();
  // The reader's own query: the same cache entry, nothing fetched twice.
  const query = createQuery(() => ({
    queryKey: keys.entry(props.state.selectedId() ?? 0),
    queryFn: () => fetchEntry(props.state.selectedId() ?? 0),
    enabled: props.state.selectedId() !== undefined,
  }));
  const entry = () => query.data;
  const run = (id: string) =>
    props
      .commands()
      .find((c) => c.id === id)
      ?.run();

  /** Where the open entry is in the list on screen: first, last, or neither. */
  const ends = () => {
    const id = props.state.selectedId();
    const list = listOnScreen();
    if (id === undefined) return { first: false, last: false };
    const i = list.findIndex((e) => e.id === id);
    if (i < 0) return { first: false, last: false };
    return { first: i === 0, last: i === list.length - 1 };
  };

  const item = (label: string, icon: IconName, go: () => void, more: Partial<MenuEntry> = {}): MenuEntry =>
    ({ label, icon, run: go, ...more }) as MenuEntry;

  /** Text size and theme: a sheet of its own. */
  const appearanceSheet = (at: DOMRect, from: HTMLElement): void => {
    const spec: MenuSpec = {
      label: t("reader.text_theme"),
      items: [
        { kind: "heading", label: t("appearance.text_size") },
        ...SIZES.map((n) =>
          item(t("appearance.px", { n }), "text", () => setReaderSize(n), {
            role: "radio",
            checked: readerSize() === n,
          }),
        ),
        { kind: "separator" },
        item(t("command.theme_system"), "monitor", () => setTheme("system"), {
          role: "radio",
          checked: theme() === "system",
        }),
        item(t("command.theme_light"), "sun", () => setTheme("light"), {
          role: "radio",
          checked: theme() === "light",
        }),
        item(t("command.theme_dark"), "moon", () => setTheme("dark"), {
          role: "radio",
          checked: theme() === "dark",
        }),
        { kind: "separator" },
        item(t("reader.reading_settings"), "settings", () => navigate("/settings/appearance")),
      ],
    };
    // After this sheet has closed (choosing an item closes it).
    queueMicrotask(() => openMenu(spec, at, from));
  };

  /** Everything else the toolbar has, as a sheet. */
  const more = (button: HTMLButtonElement) => {
    const e = entry();
    if (!e) return;
    const at = button.getBoundingClientRect();
    const hasUrl = !!safeUrl(e.url);
    const info = readerInfo();
    const { first, last } = ends();
    const items: MenuEntry[] = [
      ...(hasUrl
        ? [
            item(t("reader.show_full_text"), "text", () => run("entry.full_text"), {
              role: "checkbox",
              checked: info.full,
            }),
          ]
        : []),
      item(t("media.share"), "share", () => run("entry.share"), { disabled: !hasUrl }),
      item(t("entry.open_original"), "external", () => run("entry.browser"), { disabled: !hasUrl }),
      item(t("reader.copy"), "link", () => queueMicrotask(() => openMenu(copyMenu(e), at, button))),
      { kind: "separator" },
      item(t("reader.find"), "search", () => run("reader.find")),
      item(t("reader.contents"), "toc", () => run("entry.toc"), { disabled: !info.hasToc }),
      item(t("reader.gallery"), "image", () => run("entry.gallery")),
      item(t("reader.print"), "print", () => run("entry.print")),
      item(t("reader.text_theme"), "sliders", () => appearanceSheet(at, button)),
      { kind: "separator" },
      item(t("reader.prev_entry"), "back", () => run("reader.prev"), { disabled: first }),
      item(t("reader.next_entry"), "chevron", () => run("reader.next"), { disabled: last }),
    ];
    openMenu({ label: t("reader.more"), items }, at, button);
  };

  const Cell = (p: {
    icon: IconName;
    label: string;
    /** The action's full name, for screen readers (the label is short). */
    title?: string;
    pressed?: boolean;
    filled?: boolean;
    popup?: boolean;
    onClick: (e: MouseEvent & { currentTarget: HTMLButtonElement }) => void;
  }) => (
    <button
      type="button"
      class="cell"
      aria-label={p.title ?? p.label}
      aria-pressed={p.pressed}
      aria-haspopup={p.popup ? "menu" : undefined}
      onClick={(e) => p.onClick(e)}
    >
      <Icon name={p.icon} size={18} filled={p.filled ?? false} />
      <span aria-hidden="true">{p.label}</span>
    </button>
  );

  const read = () => !!entry()?.read_at;
  const starred = () => !!entry()?.starred_at;
  const later = () => !!entry()?.read_later_at;
  return (
    <nav
      class="bottom-bar reading-bar"
      aria-label={t("layout.actions")}
      data-hidden={readingBarHidden() ? "" : undefined}
      // Out of the way (and out of the tab order) while it's slid away, and
      // under the phone's drawer (which leaves this one's inert to it).
      inert={readingBarHidden() || drawerCovers() || undefined}
      data-own-inert=""
    >
      <Cell icon="back" label={t("action.back")} onClick={() => props.state.close()} />
      <Cell
        icon={read() ? "circle" : "check"}
        label={read() ? t("entry.unread_short") : t("entry.read_short")}
        title={read() ? t("entry.mark_unread") : t("entry.mark_read")}
        onClick={() => run("entry.read")}
      />
      <Cell
        icon="star"
        label={t("entry.star")}
        title={starred() ? t("entry.unstar") : t("entry.star")}
        pressed={starred()}
        filled={starred()}
        onClick={() => run("entry.star")}
      />
      <Cell
        icon="bookmark"
        label={t("entry.later_short")}
        title={later() ? t("entry.remove_later") : t("entry.read_later")}
        pressed={later()}
        filled={later()}
        onClick={() => run("entry.later")}
      />
      <Cell icon="more" label={t("reader.more")} popup onClick={(e) => more(e.currentTarget)} />
    </nav>
  );
}
