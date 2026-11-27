import { useLocation } from "@solidjs/router";
import { createEffect, createMemo, createSignal, lazy, onCleanup, onMount, Show } from "solid-js";
import { MenuHost } from "../../components/Menu";
import { layout, sidebarHidden, sidebarSide } from "../../lib/prefs";
import { installShortcuts, type Shortcut } from "../../lib/shortcuts";
import { shortcutsFor } from "../commands/bindings";
import { type TimelineHandle, useCommands } from "../commands/commands";
import { HelpSheet, Palette } from "../commands/Palette";
import { setCommandRunner } from "../commands/shellCommands";
import { EditFolderDialog, EditSubscriptionDialog, NewFolderDialog } from "../library/LibraryDialogs";
import { MoveDialog } from "../library/MoveDialog";
import { Sidebar } from "../library/Sidebar";
import { LightboxHost, setLightboxList } from "../media/gallery";
import { PlayerBar } from "../media/PlayerBar";
import { ReaderHosts } from "../reader/hosts";
import { Reader } from "../reader/Reader";
import { Timeline } from "../timeline/Timeline";
import { BottomBar, BrandCell, ViewStrip } from "./Chrome";
import { FirstRun } from "./FirstRun";
import { Reconnecting } from "./Reconnecting";
import { listWidth, Resizer, setListWidth, setSidebarWidth, sidebarWidth } from "./Resizer";
import { useReaderState } from "./state";
import {
  addFeedOpen,
  discover,
  drawerOpen,
  feedManagerOpen,
  listDialog,
  pane,
  setDrawerOpen,
  setPane,
  smartDialog,
  welcomeOpen,
} from "./ui";
import { VersionBanner } from "./VersionBanner";

// Rarely open: loaded on first use.
const FeedManager = lazy(() => import("../library/FeedManager"));
const ListDialog = lazy(() => import("../library/ListDialog"));
const SmartFolderDialog = lazy(() => import("../rules/SmartFolderDialog"));
const AddFeed = lazy(() => import("../discover/AddFeed"));
const Discover = lazy(() => import("../discover/Discover"));
// The welcome hints, opened again from Settings › About.
const WelcomeDialog = lazy(() => import("./Welcome").then((m) => ({ default: m.WelcomeDialog })));
// The Highlights view takes the timeline's place.
const HighlightsPane = lazy(() => import("../highlights/HighlightsPane"));

/**
 * Sidebar, timeline and reader. CSS picks the arrangement: three panes on
 * wide screens, two (timeline or reader beside the sidebar) on medium ones,
 * one at a time on phones; `data-layout` lets people force one.
 */
export function ReaderLayout() {
  const state = useReaderState();
  const location = useLocation();
  const [timeline, setTimeline] = createSignal<TimelineHandle>();
  const commands = useCommands(state, timeline);
  // No list in the Highlights view: list commands (mark all read) do nothing there.
  const onHighlights = () => location.pathname === "/highlights";
  createEffect(() => {
    if (onHighlights()) setTimeline(undefined);
  });
  // The player's title and the lightbox's "Open entry" open it in the reader.
  const openEntry = (id: number) => {
    state.open(id);
    setPane("reader");
  };
  // The lightbox can browse the whole list's pictures or videos.
  setLightboxList(() => timeline()?.entries() ?? []);
  // Every key of every command (custom or default) that works in the pane
  // with the keyboard.
  const shortcuts = createMemo<Shortcut[]>(() => shortcutsFor(commands(), pane()));
  // The desktop app's menu runs commands too.
  onMount(() =>
    onCleanup(
      setCommandRunner((id) =>
        commands()
          .find((c) => c.id === id)
          ?.run(),
      ),
    ),
  );
  onMount(() =>
    onCleanup(
      installShortcuts(shortcuts, {
        // The sidebar's keyboard cursor is a focused link: Enter is ours there.
        claim: (el) => pane() === "sidebar" && el.closest(".sidebar") !== null,
      }),
    ),
  );
  // Closing the entry hands the keyboard back to the list.
  createEffect(() => {
    if (state.selectedId() === undefined && pane() === "reader") setPane("list");
  });
  // Clicking into a pane gives it the keyboard (the sidebar opens lists, so the list).
  const onPointerDown = (e: PointerEvent) => {
    const el = e.target instanceof Element ? e.target : undefined;
    if (el?.closest(".reader")) setPane(state.selectedId() !== undefined ? "reader" : "list");
    else if (el?.closest(".timeline, .sidebar, .view-strip")) setPane("list");
  };
  return (
    <div
      class="reader-layout"
      data-layout={layout()}
      data-side={sidebarSide()}
      data-reading={state.selectedId() !== undefined ? "" : undefined}
      data-drawer={drawerOpen() ? "" : undefined}
      data-pane={pane() === "list" ? undefined : pane()}
      data-sidebar-hidden={sidebarHidden() ? "" : undefined}
      style={{
        // Widths people dragged (the CSS has the defaults; ⌘B's hidden sidebar wins).
        ...(sidebarWidth() !== undefined && !sidebarHidden() && { "--sidebar-w": `${sidebarWidth()}px` }),
        ...(listWidth() !== undefined && { "--timeline-w": `${listWidth()}px` }),
      }}
      onPointerDown={onPointerDown}
    >
      <VersionBanner />
      <FirstRun />
      <Reconnecting />
      <BrandCell />
      <ViewStrip />
      <Sidebar />
      <Show when={!sidebarHidden()}>
        <Resizer pane="sidebar" side={sidebarSide()} width={sidebarWidth()} onWidth={setSidebarWidth} />
      </Show>
      <Resizer pane="list" side={sidebarSide()} width={listWidth()} onWidth={setListWidth} />
      <button
        type="button"
        class="drawer-scrim"
        aria-hidden="true"
        tabIndex={-1}
        onClick={() => setDrawerOpen(false)}
      />
      <Show when={onHighlights()} fallback={<Timeline state={state} onLoaded={setTimeline} />}>
        <HighlightsPane state={state} />
      </Show>
      <Reader
        state={state}
        step={(delta) =>
          commands()
            .find((c) => c.id === (delta > 0 ? "reader.next" : "reader.prev"))
            ?.run()
        }
      />
      <PlayerBar onOpenEntry={openEntry} />
      <BottomBar state={state} commands={commands} />
      <LightboxHost onOpenEntry={openEntry} />
      <ReaderHosts entries={() => timeline()?.entries() ?? []} onOpen={openEntry} />
      <Show when={smartDialog() !== undefined}>
        <SmartFolderDialog />
      </Show>
      <Show when={listDialog() !== undefined}>
        <ListDialog />
      </Show>
      <Show when={addFeedOpen()}>
        <AddFeed />
      </Show>
      <Show when={discover()}>
        <Discover />
      </Show>
      <NewFolderDialog />
      <EditSubscriptionDialog />
      <EditFolderDialog />
      <MoveDialog />
      <Show when={feedManagerOpen()}>
        <FeedManager />
      </Show>
      <Show when={welcomeOpen()}>
        <WelcomeDialog />
      </Show>
      <MenuHost />
      <Palette commands={commands} state={state} />
      <HelpSheet commands={commands} />
    </div>
  );
}
