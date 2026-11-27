// The frame around the panes: the brand cell, the view strip across the
// top, and the phone's bottom bar. All of them mirror with the sidebar side.

import { A } from "@solidjs/router";
import { type Accessor, createMemo, For, Show } from "solid-js";
import { liveConnected } from "../../api/events";
import { useLibrary } from "../../api/queries";
import { Icon, type IconName } from "../../components/Icon";
import { toast } from "../../components/Toasts";
import { t } from "../../i18n";
import { offline } from "../../lib/offline/network";
import { changesWaiting } from "../../lib/offline/sync";
import { showUnreadCounts } from "../../lib/prefs";
import type { Command } from "../commands/commands";
import { allUnread } from "../library/tree";
import { type ReaderState, VIEW_KEYS } from "./state";
import { setDrawerOpen } from "./ui";
import { visibleViews } from "./views";

export const VIEW_ICONS: IconName[] = ["article", "social", "image", "video", "audio", "bell"];

/** Unread entries per view, from the library's counts (feeds hidden from All left out). */
function useViewUnread() {
  const library = useLibrary();
  return createMemo(() => (library.data ? allUnread(library.data).byView : [0, 0, 0, 0, 0, 0]));
}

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
        <span
          class="live label"
          data-on={liveConnected() && !offline() ? "" : undefined}
          data-offline={offline() ? "" : undefined}
          title={offline() ? t("offline.hint") : undefined}
          data-testid="live-mark"
        >
          {liveConnected() && !offline() ? t("status.live") : t("status.offline")}
        </span>
      </span>
    </div>
  );
}

/** Articles, Social, Pictures, Videos, Audio, Notifications (as chosen in Settings): one thin row of cells. */
export function ViewStrip() {
  const unread = useViewUnread();
  return (
    <nav class="view-strip" aria-label={t("nav.views")}>
      <For each={visibleViews()}>
        {(view, i) => (
          <A
            href={`/view/${view}`}
            class="cell"
            activeClass="active"
            title={`${t(VIEW_KEYS[view] ?? "view.articles")} (${i() + 1})`}
          >
            <Icon name={VIEW_ICONS[view] ?? "article"} size={16} />
            <span class="label-text">{t(VIEW_KEYS[view] ?? "view.articles")}</span>
            <Show when={(unread()[view] ?? 0) > 0 && showUnreadCounts()}>
              <span class="count">{unread()[view]}</span>
            </Show>
          </A>
        )}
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
