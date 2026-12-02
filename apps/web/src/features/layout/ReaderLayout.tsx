import { useNavigate } from "@solidjs/router";
import { useQueryClient } from "@tanstack/solid-query";
import {
  createComputed,
  createEffect,
  createMemo,
  createSignal,
  on,
  onCleanup,
  onMount,
  Show,
} from "solid-js";
import { useFullLibrary } from "../../api/queries";
import { MenuHost } from "../../components/Menu";
import { boxyWave, WAVES, waveEnabled, waveTrigger } from "../../lib/boxyWave";
import { swapWave } from "../../lib/boxyWave/solid";
import { lazyPart } from "../../lib/lazyPart";
import { isPhone, layout, sidebarHidden, sidebarSide } from "../../lib/prefs";
import { installShortcuts, type Shortcut } from "../../lib/shortcuts";
import { shortcutsFor } from "../commands/bindings";
import { type TimelineHandle, useCommands } from "../commands/commands";
import { HelpSheet, Palette } from "../commands/Palette";
import { setCommandRunner } from "../commands/shellCommands";
import { hiddenStatusKnown, hiddenUnlocked } from "../hidden/lock";
import { Sidebar } from "../library/Sidebar";
import { closeLightbox, LightboxHost, setLightboxList } from "../media/gallery";
import { PlayerBar } from "../media/PlayerBar";
import { ReaderHosts } from "../reader/hosts";
import { setQuickLook } from "../reader/peek";
import { Reader } from "../reader/Reader";
import { Timeline } from "../timeline/Timeline";
import { BottomBar, BrandCell, TabStrip } from "./Chrome";
import { drawerModal } from "./drawer";
import { FirstRun } from "./FirstRun";
import { installIntentPrefetch } from "./prefetch";
import { Reconnecting } from "./Reconnecting";
import { listWidth, Resizer, setListWidth, setSidebarWidth, sidebarWidth } from "./Resizer";
import { isHiddenScope, isWideScope, useReaderState } from "./state";
import {
  addFeedOpen,
  discover,
  drawerOpen,
  editing,
  feedManagerOpen,
  latch,
  moveTarget,
  newFolderOpen,
  pane,
  setDrawerOpen,
  setPane,
  welcomeOpen,
} from "./ui";
import { VersionBanner } from "./VersionBanner";

// Rarely open: loaded on first use.
const FeedManager = lazyPart(() => import("../library/FeedManager"));
const AddFeed = lazyPart(() => import("../discover/AddFeed"));
const Discover = lazyPart(() => import("../discover/Discover"));
// The welcome hints, opened again from Settings › About.
const WelcomeDialog = lazyPart(() => import("./Welcome").then((m) => ({ default: m.WelcomeDialog })));
// The Highlights view takes the timeline's place.
const HighlightsPane = lazyPart(() => import("../highlights/HighlightsPane"));
// The folder and feed dialogs and "Move to…": loaded the first time one
// opens, then kept mounted (a closing dialog needs to be there to go).
const NewFolderDialog = lazyPart(() =>
  import("../library/LibraryDialogs").then((m) => ({ default: m.NewFolderDialog })),
);
const EditSubscriptionDialog = lazyPart(() =>
  import("../library/LibraryDialogs").then((m) => ({ default: m.EditSubscriptionDialog })),
);
const EditFolderDialog = lazyPart(() =>
  import("../library/LibraryDialogs").then((m) => ({ default: m.EditFolderDialog })),
);
const MoveDialog = lazyPart(() => import("../library/MoveDialog").then((m) => ({ default: m.MoveDialog })));

/**
 * Sidebar, timeline and reader. CSS picks the arrangement: three panes on
 * wide screens, two (timeline or reader beside the sidebar) on medium ones,
 * one at a time on phones; `data-layout` lets people force one.
 */
export function ReaderLayout() {
  const state = useReaderState();
  const navigate = useNavigate();
  const library = useFullLibrary();
  const [timeline, setTimeline] = createSignal<TimelineHandle>();
  const commands = useCommands(state, timeline);
  const libraryDialogsWanted = latch(() => newFolderOpen() || editing() !== undefined);
  const moveWanted = latch(() => moveTarget() !== undefined);
  // No list in the Highlights view: list commands (mark all read) do nothing there.
  const onHighlights = () => state.scope().kind === "highlights";
  createEffect(() => {
    if (onHighlights()) setTimeline(undefined);
  });
  // Social, Pictures and Videos take the whole area beside the sidebar: no
  // reader column; an entry opens over the list (quick look), which keeps
  // its place.
  const wide = createMemo(() => !onHighlights() && isWideScope(state.scope(), library.data));
  createEffect(
    on([wide, () => state.selectedId()], ([isWide, id]) => {
      if (!isWide || id === undefined) return;
      setQuickLook(id);
      state.close();
    }),
  );
  // Locked (by hand, idle, another tab, or found so at start): nothing
  // hidden stays on screen.
  createEffect(() => {
    if (!hiddenStatusKnown() || hiddenUnlocked() || !isHiddenScope(state.scope())) return;
    closeLightbox();
    setQuickLook(undefined);
    navigate("/", { replace: true });
  });
  // The player's title and the lightbox's "Open entry" open it in the reader
  // (over the list in Social, Pictures and Videos).
  const openEntry = (id: number) => {
    if (wide()) {
      setQuickLook(id);
      return;
    }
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
  // Narrow windows show the list or the reader, one at a time: switching
  // between them, the one going leaves as ash while the other comes in. Not
  // in Social, Pictures and Videos, which open entries over the list.
  let root: HTMLDivElement | undefined;
  // Lists and entries fetched ahead on hover, focus or press (prefetch.ts).
  const qc = useQueryClient();
  onMount(() => {
    if (root) onCleanup(installIntentPrefetch(root, { qc, library: () => library.data }));
  });
  // The phone's drawer keeps Tab and screen readers in it while open.
  onMount(() => {
    if (root) drawerModal(root, () => isPhone() && drawerOpen());
  });
  const reading = createMemo(() => state.selectedId() !== undefined);
  const paneOf = (name: "timeline" | "reader") =>
    root?.querySelector<HTMLElement>(`:scope > .${name}`) ?? undefined;
  createComputed(
    on(
      reading,
      (now) => {
        if (wide() || onHighlights()) return;
        const from = paneOf(now ? "timeline" : "reader");
        const to = paneOf(now ? "reader" : "timeline");
        // Both on screen (three panes): nothing switches.
        if (!from || !to || to.getClientRects().length > 0) return;
        swapWave(from, "pane", WAVES.quick, {
          to: () => paneOf(now ? "reader" : "timeline"),
          // The list draws its rows once it has a size again.
          ready: () =>
            to.getClientRects().length > 0 &&
            (now || !!to.querySelector(".virtual-row, .pane-center, .welcome-panel")),
        });
      },
      { defer: true },
    ),
  );
  // The phone drawer comes and goes with the dissolve instead of sliding.
  createComputed(
    on(
      drawerOpen,
      (open) => {
        const sidebar = root?.querySelector<HTMLElement>(":scope > .sidebar");
        if (!sidebar || getComputedStyle(sidebar).position !== "fixed") return;
        const run = waveTrigger("drawer");
        if (!run.animate) return;
        if (open)
          queueMicrotask(() => void boxyWave(sidebar, "appear", { ...WAVES.quick, signal: run.signal }));
        // Captured now; it hides at once (no slide) and the ash carries on alone.
        else void boxyWave(sidebar, "disappear", { ...WAVES.quick, detached: true, signal: run.signal });
      },
      { defer: true },
    ),
  );
  // Clicking into a pane gives it the keyboard (the sidebar opens lists, so the list).
  const onPointerDown = (e: PointerEvent) => {
    const el = e.target instanceof Element ? e.target : undefined;
    if (el?.closest(".reader")) setPane(state.selectedId() !== undefined ? "reader" : "list");
    else if (el?.closest(".timeline, .sidebar, .view-strip")) setPane("list");
  };
  return (
    <div
      ref={root}
      class="reader-layout"
      data-layout={layout()}
      data-dissolve={waveEnabled() ? "" : undefined}
      data-side={sidebarSide()}
      data-reading={state.selectedId() !== undefined ? "" : undefined}
      data-drawer={drawerOpen() ? "" : undefined}
      data-pane={pane() === "list" ? undefined : pane()}
      data-sidebar-hidden={sidebarHidden() ? "" : undefined}
      data-wide={wide() ? "" : undefined}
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
      {/* Phones: no brand row or strip; the tabs are along the bottom (BottomBar). */}
      <Show when={!isPhone()}>
        <BrandCell />
        <TabStrip state={state} />
      </Show>
      <Sidebar state={state} />
      <Show when={!sidebarHidden()}>
        <Resizer pane="sidebar" side={sidebarSide()} width={sidebarWidth()} onWidth={setSidebarWidth} />
      </Show>
      <Show when={!wide()}>
        <Resizer pane="list" side={sidebarSide()} width={listWidth()} onWidth={setListWidth} />
      </Show>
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
      <ReaderHosts entries={() => timeline()?.entries() ?? []} onOpen={openEntry} media={wide()} />
      <Show when={addFeedOpen()}>
        <AddFeed />
      </Show>
      <Show when={discover()}>
        <Discover />
      </Show>
      <Show when={libraryDialogsWanted()}>
        <NewFolderDialog />
        <EditSubscriptionDialog />
        <EditFolderDialog />
      </Show>
      <Show when={moveWanted()}>
        <MoveDialog />
      </Show>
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
