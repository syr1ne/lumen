import { createSignal, onCleanup, onMount } from "solid-js";
import type { EntrySummary } from "../../api/client";
import { type DeepLink, desktop, onShellEvent } from "../../api/desktop";
import { isDesktop } from "../../api/transport";
import { Toasts } from "../../components/Toasts";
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
import { Sidebar } from "../library/Sidebar";
import { Lightbox } from "../media/Lightbox";
import { PlayerBar } from "../media/PlayerBar";
import { Reader } from "../reader/Reader";
import { ListDialog, SmartFolderDialog } from "../rules/CollectionDialogs";
import { Timeline } from "../timeline/Timeline";
import { useReaderState } from "./state";
import { drawerOpen, setAddFeedInput, setAddFeedOpen, setDrawerOpen } from "./ui";
import { VersionBanner } from "./VersionBanner";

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
  // Desktop: `feed:` and `lumen://` links opened the app.
  const followLink = (link: DeepLink) => {
    if (link.kind === "subscribe") {
      setAddFeedInput(link.url);
      setAddFeedOpen(true);
    } else {
      state.open(link.id);
    }
  };
  onMount(() => {
    if (!isDesktop()) return;
    const stop = onShellEvent<DeepLink>("lumen://deeplink", followLink);
    void desktop
      .takeDeepLinks()
      .then((links) => {
        for (const link of links) followLink(link);
      })
      .catch(() => {});
    onCleanup(() => void stop.then((s) => s()));
  });
  return (
    <div
      class="reader-layout"
      data-layout={layout()}
      data-side={sidebarSide()}
      data-reading={state.selectedId() !== undefined ? "" : undefined}
      data-drawer={drawerOpen() ? "" : undefined}
    >
      <VersionBanner />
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
      <Lightbox />
      <SmartFolderDialog />
      <ListDialog />
      <Toasts />
      <AddFeedDialog />
      <NewFolderDialog />
      <EditSubscriptionDialog />
      <EditFolderDialog />
      <Palette commands={commands} />
      <HelpSheet commands={commands} />
    </div>
  );
}
