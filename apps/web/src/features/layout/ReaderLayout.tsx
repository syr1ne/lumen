import { createSignal, lazy, onCleanup, onMount, Show } from "solid-js";
import type { EntrySummary } from "../../api/client";
import { MenuHost } from "../../components/Menu";
import { layout, sidebarSide } from "../../lib/prefs";
import { installShortcuts } from "../../lib/shortcuts";
import { useCommands } from "../commands/commands";
import { HelpSheet, Palette } from "../commands/Palette";
import {
  AddFeedDialog,
  EditFolderDialog,
  EditSubscriptionDialog,
  NewFolderDialog,
} from "../library/LibraryDialogs";
import { ListDialog } from "../library/ListDialog";
import { MoveDialog } from "../library/MoveDialog";
import { Sidebar } from "../library/Sidebar";
import { Lightbox } from "../media/Lightbox";
import { PlayerBar } from "../media/PlayerBar";
import { Reader } from "../reader/Reader";
import { SmartFolderDialog } from "../rules/SmartFolderDialog";
import { Timeline } from "../timeline/Timeline";
import { BottomBar, BrandCell, ViewStrip } from "./Chrome";
import { useReaderState } from "./state";
import { drawerOpen, feedManagerOpen, setDrawerOpen } from "./ui";
import { VersionBanner } from "./VersionBanner";

// Rarely open: loaded on first use.
const FeedManager = lazy(() => import("../library/FeedManager"));

/**
 * Sidebar, timeline and reader. CSS picks the arrangement: three panes on
 * wide screens, two (timeline or reader beside the sidebar) on medium ones,
 * one at a time on phones; `data-layout` lets people force one.
 */
export function ReaderLayout() {
  const state = useReaderState();
  const [loaded, setLoaded] = createSignal<() => EntrySummary[]>(() => []);
  const commands = useCommands(state, () => loaded()());
  onMount(() =>
    onCleanup(
      installShortcuts(() => commands().flatMap((c) => (c.keys ? [{ keys: c.keys, run: c.run }] : []))),
    ),
  );
  return (
    <div
      class="reader-layout"
      data-layout={layout()}
      data-side={sidebarSide()}
      data-reading={state.selectedId() !== undefined ? "" : undefined}
      data-drawer={drawerOpen() ? "" : undefined}
    >
      <VersionBanner />
      <BrandCell />
      <ViewStrip />
      <Sidebar />
      <button
        type="button"
        class="drawer-scrim"
        aria-hidden="true"
        tabIndex={-1}
        onClick={() => setDrawerOpen(false)}
      />
      <Timeline state={state} onLoaded={(get) => setLoaded(() => get)} />
      <Reader state={state} />
      <PlayerBar />
      <BottomBar state={state} commands={commands} />
      <Lightbox />
      <SmartFolderDialog />
      <ListDialog />
      <AddFeedDialog />
      <NewFolderDialog />
      <EditSubscriptionDialog />
      <EditFolderDialog />
      <MoveDialog />
      <Show when={feedManagerOpen()}>
        <FeedManager />
      </Show>
      <MenuHost />
      <Palette commands={commands} />
      <HelpSheet commands={commands} />
    </div>
  );
}
