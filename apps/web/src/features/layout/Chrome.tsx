// The frame around the panes: the brand cell, the tab strip across the
// top, and the phone's bottom bar. All of them mirror with the sidebar side.

import { A, useNavigate } from "@solidjs/router";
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
import { lockHidden, setUnlockDialog } from "../hidden/state";
import { allUnread, hiddenLibrary } from "../library/tree";
import {
  CATEGORY_ICONS,
  CATEGORY_KEYS,
  type Collection,
  type Tab,
  tabPath,
  visibleCategories,
} from "./categories";
import { collectionOf, type ReaderState } from "./state";
import { setDrawerOpen } from "./ui";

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
 * collection in it) is open. It keeps the sidebar's collection: from
 * Starred on Articles, Videos leads to starred videos.
 */
function TabCell(props: {
  tab: Tab;
  active: Tab;
  collection: Collection | undefined;
  index: number;
  icon: IconName;
  label: string;
  count: number;
}) {
  const current = () => props.active === props.tab;
  return (
    <A
      href={tabPath(props.tab, props.collection)}
      class="cell"
      activeClass="route-current"
      end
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
    >
      <Icon name={props.icon} size={16} />
      <span class="label-text">{props.label}</span>
      <Show when={props.count > 0 && showUnreadCounts()}>
        <span class="count">{props.count}</span>
      </Show>
    </A>
  );
}

/**
 * Everything, then the categories (as chosen in Settings), then Hidden while
 * hidden feeds are unlocked: one thin row of cells. While locked, a lock cell
 * at the end unlocks them.
 */
export function TabStrip(props: { state: ReaderState }) {
  const navigate = useNavigate();
  const library = useLibrary();
  const full = useFullLibrary();
  const unread = createMemo(() => (library.data ? allUnread(library.data) : { total: 0, byView: [] }));
  const hiddenUnread = createMemo(() =>
    hiddenUnlocked() && full.data ? allUnread(hiddenLibrary(full.data)).total : 0,
  );
  const categories = () => visibleCategories();
  const collection = () => collectionOf(props.state.scope());
  return (
    <nav class="view-strip" aria-label={t("nav.tabs")} ref={scrollHints}>
      <ScrollHint side="start" />
      <TabCell
        tab="all"
        active={props.state.tab()}
        collection={collection()}
        index={0}
        icon="all"
        label={t("nav.everything")}
        count={unread().total}
      />
      <For each={categories()}>
        {(category, i) => (
          <TabCell
            tab={category}
            active={props.state.tab()}
            collection={collection()}
            index={i() + 1}
            icon={CATEGORY_ICONS[category] ?? "article"}
            label={t(CATEGORY_KEYS[category] ?? "category.articles")}
            count={unread().byView[category] ?? 0}
          />
        )}
      </For>
      <Show
        when={hiddenUnlocked()}
        fallback={
          <button
            type="button"
            class="cell lock-cell"
            aria-label={t("hidden.unlock_title")}
            title={t("hidden.unlock_title")}
            onClick={() => setUnlockDialog({ go: true })}
          >
            <Icon name="lock" size={16} />
          </button>
        }
      >
        <TabCell
          tab="hidden"
          active={props.state.tab()}
          collection={undefined}
          index={categories().length + 1}
          icon="eye-off"
          label={t("hidden.tab")}
          count={hiddenUnread()}
        />
        <button
          type="button"
          class="cell lock-cell"
          aria-label={t("hidden.lock")}
          title={t("hidden.lock")}
          onClick={() => {
            if (props.state.tab() === "hidden") navigate("/");
            void lockHidden();
          }}
        >
          <Icon name="unlock" size={16} />
        </button>
      </Show>
      <ScrollHint side="end" />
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
 * Phones: the actions thumbs need, in large cells. While reading it holds
 * the entry's actions; otherwise the list's.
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
    <nav class="bottom-bar" aria-label={t("layout.actions")}>
      <Show
        when={props.state.selectedId() !== undefined}
        fallback={
          <>
            <button
              type="button"
              class="cell"
              aria-label={t("nav.open_menu")}
              onClick={() => setDrawerOpen(true)}
            >
              <Icon name="menu" size={18} />
              <span aria-hidden="true">{t("layout.feeds")}</span>
            </button>
            <Cell icon="search" label={t("layout.search")} id="timeline.search" />
            <AskAi short />
            <Cell icon="checks" label={t("layout.all_read")} id="timeline.mark_all" />
            <A href="/settings" class="cell">
              <Icon name="settings" size={18} />
              <span>{t("nav.settings")}</span>
            </A>
          </>
        }
      >
        <Cell icon="back" label={t("action.back")} onClick={() => props.state.close()} />
        <Cell icon="check" label={t("entry.read_short")} id="entry.read" />
        <AskAi short />
        <Cell icon="star" label={t("entry.star")} id="entry.star" />
        <Cell icon="external" label={t("entry.open_short")} id="entry.browser" />
      </Show>
    </nav>
  );
}
