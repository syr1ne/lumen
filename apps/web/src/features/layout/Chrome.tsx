// The frame around the panes: the brand cell, the tab strip across the
// top, and the phone's bottom bar. All of them mirror with the sidebar side.

import { type Accessor, createMemo, For, Show } from "solid-js";
import { useFullLibrary, useLibrary } from "../../api/queries";
import { Icon, type IconName } from "../../components/Icon";
import { ScrollHint, scrollHints } from "../../components/ScrollHints";
import { toast } from "../../components/Toasts";
import { t } from "../../i18n";
import { offline } from "../../lib/offline/network";
import { changesWaiting } from "../../lib/offline/sync";
import { showUnreadCounts } from "../../lib/prefs";
import type { Command } from "../commands/commands";
import { hiddenUnlocked } from "../hidden/lock";
import { allUnread, hiddenLibrary } from "../library/tree";
import { CATEGORY_ICONS, CATEGORY_KEYS, type Tab, visibleCategories } from "./categories";
import { tabTarget } from "./memory";
import { collectionOf, type ReaderState } from "./state";

export function BrandCell() {
  return (
    <div class="brand-cell">
      <span class="brand">Lumen</span>
      <span class="brand-status">
        <Show when={changesWaiting() > 0}>
          <span
            class="sync-waiting label"
            role="status"
            title={t("offline.waiting", { n: changesWaiting() })}
            data-testid="changes-waiting"
          >
            <span aria-hidden="true">{t("offline.waiting_short", { n: changesWaiting() })}</span>
            <span class="visually-hidden">{t("offline.waiting", { n: changesWaiting() })}</span>
          </span>
        </Show>
        {/* Only when there's no network: being connected needs no mark. */}
        <Show when={offline()}>
          <span class="live label" data-offline="" title={t("offline.hint")} data-testid="live-mark">
            {t("status.offline")}
          </span>
        </Show>
      </span>
    </div>
  );
}

/**
 * One tab of the strip; active while its list (or a feed, folder or
 * collection in it) is open. Where it leads is memory.ts `tabTarget`: the
 * open collection, else the feed or folder the tab was left on, else All.
 * A plain click goes there through `go`, which tells the reader the tab was
 * chosen (state.ts `tabNavigation`); the link itself still opens elsewhere
 * (a middle or modified click, a new window). A plain link, not the
 * router's `A`, which would mark it current by its address: on Everything
 * with a feed open, the tab left on that feed isn't the one open.
 */
function TabCell(props: {
  tab: Tab;
  active: Tab;
  href: string;
  index: number;
  icon: IconName;
  label: string;
  count: number;
  go: () => void;
}) {
  const current = () => props.active === props.tab;
  return (
    <a
      href={props.href}
      class="cell"
      classList={{ active: current() }}
      aria-current={current() ? "page" : undefined}
      // On narrow screens only the active tab shows its name: keep it (and
      // the count, which a label alone would hide) for screen readers.
      aria-label={
        props.count > 0 && showUnreadCounts()
          ? t("nav.tab_unread", { label: props.label, count: props.count })
          : props.label
      }
      title={`${props.label} (${props.index + 1})`}
      onClick={(e) => {
        if (e.button !== 0 || e.metaKey || e.ctrlKey || e.shiftKey || e.altKey) return;
        e.preventDefault();
        props.go();
      }}
    >
      <Icon name={props.icon} size={16} />
      <span class="label-text">{props.label}</span>
      <Show when={props.count > 0 && showUnreadCounts()}>
        <span class="count">{props.count}</span>
      </Show>
    </a>
  );
}

/** One tab: where it leads and what it shows (the strip's and the phone's). */
export interface TabInfo {
  tab: Tab;
  href: string;
  go: () => void;
  icon: IconName;
  label: string;
  count: number;
}

/**
 * Everything, then the categories (as chosen in Settings), then Hidden while
 * hidden feeds are unlocked. The lock that unlocks and locks them is in the
 * sidebar's foot (Sidebar.tsx).
 */
export function useTabs(state: ReaderState): Accessor<TabInfo[]> {
  const library = useLibrary();
  const full = useFullLibrary();
  const unread = createMemo(() => (library.data ? allUnread(library.data) : { total: 0, byView: [] }));
  const hiddenUnread = createMemo(() =>
    hiddenUnlocked() && full.data ? allUnread(hiddenLibrary(full.data)).total : 0,
  );
  const target = (tab: Tab) =>
    tabTarget(tab, {
      current: state.tab(),
      collection: collectionOf(state.scope()),
      library: full.data,
      unlocked: hiddenUnlocked(),
    });
  const info = (tab: Tab, icon: IconName, label: string, count: number): TabInfo => ({
    tab,
    get href() {
      return target(tab);
    },
    go: () => state.goTab(tab, target(tab)),
    icon,
    label,
    count,
  });
  return createMemo(() => [
    info("all", "all", t("nav.everything"), unread().total),
    ...visibleCategories().map((category) =>
      info(
        category,
        CATEGORY_ICONS[category] ?? "article",
        t(CATEGORY_KEYS[category] ?? "category.articles"),
        unread().byView[category] ?? 0,
      ),
    ),
    ...(hiddenUnlocked() ? [info("hidden", "eye-off", t("hidden.tab"), hiddenUnread())] : []),
  ]);
}

/** Everything, the categories and Hidden: one thin row of cells. */
export function TabStrip(props: { state: ReaderState }) {
  const tabs = useTabs(props.state);
  return (
    <nav class="view-strip" aria-label={t("nav.tabs")} ref={scrollHints}>
      <ScrollHint side="start" />
      <For each={tabs()}>
        {(x, i) => (
          <TabCell
            tab={x.tab}
            active={props.state.tab()}
            href={x.href}
            go={x.go}
            index={i()}
            icon={x.icon}
            label={x.label}
            count={x.count}
          />
        )}
      </For>
      <ScrollHint side="end" />
    </nav>
  );
}

/** How many tabs the phone's bottom bar holds; the rest are in the list's More menu. */
export const PHONE_TABS = 5;

/**
 * Phones: Everything and the first categories as tabs along the bottom, an
 * icon over a short name, the unread count as a badge.
 */
export function PhoneTabs(props: { state: ReaderState }) {
  const tabs = useTabs(props.state);
  return (
    <nav class="bottom-bar phone-tabs" aria-label={t("nav.tabs")}>
      <For each={tabs().slice(0, PHONE_TABS)}>
        {(x) => {
          const current = () => props.state.tab() === x.tab;
          return (
            <a
              href={x.href}
              class="cell"
              classList={{ active: current() }}
              aria-current={current() ? "page" : undefined}
              aria-label={
                x.count > 0 && showUnreadCounts()
                  ? t("nav.tab_unread", { label: x.label, count: x.count })
                  : x.label
              }
              onClick={(e) => {
                if (e.button !== 0 || e.metaKey || e.ctrlKey || e.shiftKey || e.altKey) return;
                e.preventDefault();
                x.go();
              }}
            >
              <span class="tab-icon">
                <Icon name={x.icon} size={18} />
                <Show when={x.count > 0 && showUnreadCounts()}>
                  <span class="badge" aria-hidden="true">
                    {x.count > 999 ? "999+" : x.count}
                  </span>
                </Show>
              </span>
              <span aria-hidden="true">{x.tab === "all" ? t("nav.all") : x.label}</span>
            </a>
          );
        }}
      </For>
    </nav>
  );
}

/** "Ask AI": in its place already; AI itself arrives in Phase 5. */
export function AskAi(props: { short?: boolean }) {
  return (
    <button
      type="button"
      class="cell primary ai-cell"
      aria-disabled="true"
      title={t("ai.coming")}
      onClick={() => toast({ title: t("ai.ask"), body: t("ai.coming") })}
    >
      <Icon name="spark" size={16} />
      <span>{props.short ? t("ai.short") : t("ai.ask")}</span>
    </button>
  );
}

/**
 * Phones: along the bottom, the category tabs (PhoneTabs); while reading,
 * the entry's actions instead.
 */
export function BottomBar(props: { state: ReaderState; commands: Accessor<Command[]> }) {
  const run = (id: string) =>
    props
      .commands()
      .find((c) => c.id === id)
      ?.run();
  const Cell = (p: { icon: IconName; label: string; id?: string; onClick?: () => void }) => (
    <button type="button" class="cell" onClick={() => (p.onClick ? p.onClick() : p.id && run(p.id))}>
      <Icon name={p.icon} size={18} />
      <span>{p.label}</span>
    </button>
  );
  return (
    <Show when={props.state.selectedId() !== undefined} fallback={<PhoneTabs state={props.state} />}>
      <nav class="bottom-bar" aria-label={t("layout.actions")}>
        <Cell icon="back" label={t("action.back")} onClick={() => props.state.close()} />
        <Cell icon="check" label={t("entry.read_short")} id="entry.read" />
        <Cell icon="star" label={t("entry.star")} id="entry.star" />
        <Cell icon="external" label={t("entry.open_short")} id="entry.browser" />
      </nav>
    </Show>
  );
}
