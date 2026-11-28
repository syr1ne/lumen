import { Navigate, Route, Router, type RouteSectionProps, useLocation, useNavigate } from "@solidjs/router";
import { QueryCache, QueryClient, QueryClientProvider } from "@tanstack/solid-query";
import { createEffect, ErrorBoundary, lazy, onCleanup, onMount } from "solid-js";
import { ApiError } from "./api/client";
import { type DeepLink, desktop, onShellEvent, shellLabels, type UpdateNotice } from "./api/desktop";
import { keys } from "./api/queries";
import { isDesktop } from "./api/transport";
import { ConfirmHost } from "./components/Confirm";
import { CrashProbe, CrashScreen } from "./components/CrashScreen";
import { SafeModeBanner } from "./components/SafeModeBanner";
import { Toasts, toast } from "./components/Toasts";
import { AuthGate } from "./features/auth/AuthGate";
import { SignIn, SignUp } from "./features/auth/AuthPages";
import { ConnectPage, NeedsServer } from "./features/auth/ConnectPage";
import { listenShellCommands } from "./features/commands/shellCommands";
import { UnlockHost } from "./features/hidden/UnlockHost";
import { legacyPath } from "./features/layout/legacy";
import { ReaderLayout } from "./features/layout/ReaderLayout";
import { setAddFeedInput, setAddFeedOpen } from "./features/layout/ui";
import { locale, t } from "./i18n";

const loadSettings = () => import("./features/settings/SettingsPage");
// Settings and the library dialogs aren't needed for the first paint: they
// load once the page is idle (and so are on the device for offline use).
const SettingsPage = lazy(() => loadSettings().then((m) => ({ default: m.SettingsPage })));
const LATER = [
  loadSettings,
  () => import("./features/library/LibraryDialogs"),
  () => import("./features/library/MoveDialog"),
];

/** Loads the parts the first paint left out, when the browser is idle. */
function loadLater(): void {
  const run = () => {
    for (const load of LATER) void load().catch(() => {});
  };
  if (typeof requestIdleCallback === "function") requestIdleCallback(run, { timeout: 5_000 });
  else setTimeout(run, 2_000);
}

export function makeQueryClient(): QueryClient {
  const client: QueryClient = new QueryClient({
    // A 401 anywhere means the session ended: let the gate find out and
    // send people to sign in.
    queryCache: new QueryCache({
      onError: (error, query) => {
        if (error instanceof ApiError && error.status === 401 && query.queryKey[0] !== keys.session[0]) {
          void client.invalidateQueries({ queryKey: keys.session });
        }
      },
    }),
    defaultOptions: {
      queries: {
        // Cached data shows at once; it refreshes in the background.
        staleTime: 30_000,
        refetchOnWindowFocus: true,
        retry: (count, error) =>
          !(error instanceof ApiError && error.status >= 400 && error.status < 500) && count < 2,
      },
    },
  });
  return client;
}

/** Every path the reader (sidebar, list, article) shows. */
const READER_PATHS = [
  "/",
  "/feed/:feedId",
  "/folder/:folderId",
  "/view/:view",
  "/hidden",
  "/hidden/feed/:feedId",
  "/hidden/folder/:folderId",
  "/hidden/view/:view",
  // The Hidden tab's collections: its starred, read later… (ADR 0021).
  "/hidden/starred",
  "/hidden/later",
  "/hidden/history",
  "/hidden/highlights",
  // A sidebar collection within a category (ADR 0021).
  "/view/:view/starred",
  "/view/:view/later",
  "/view/:view/history",
  "/view/:view/highlights",
  "/starred",
  "/later",
  "/history",
  "/highlights",
];

function Signed(props: RouteSectionProps) {
  return (
    <NeedsServer>
      <AuthGate>{props.children}</AuthGate>
    </NeedsServer>
  );
}

const GuardedSignIn = () => (
  <NeedsServer>
    <SignIn />
  </NeedsServer>
);
const GuardedSignUp = () => (
  <NeedsServer>
    <SignUp />
  </NeedsServer>
);

/** Reader paths: a deep link to an entry opens it over the current one. */
const READER_PATH = /^\/($|feed\/|folder\/|view\/|hidden|starred$|later$|history$|highlights$)/;

/**
 * Desktop: `feed:` and `lumen://` links that opened the app. Listened for
 * here, at the root, so links that arrive on other pages aren't lost.
 */
function DeepLinks() {
  const navigate = useNavigate();
  const location = useLocation();
  const follow = (link: DeepLink) => {
    const onReader = READER_PATH.test(location.pathname);
    if (link.kind === "subscribe") {
      setAddFeedInput(link.url);
      setAddFeedOpen(true);
      if (!onReader) navigate("/");
    } else {
      navigate(`${onReader ? location.pathname : "/"}?entry=${link.id}`);
    }
  };
  onMount(() => {
    const stop = onShellEvent<DeepLink>("lumen://deeplink", follow);
    void desktop
      .takeDeepLinks()
      .then((links) => {
        for (const link of links) follow(link);
      })
      .catch(() => {});
    onCleanup(() => void stop.then((s) => s()));
  });
  return null;
}

/**
 * Desktop: the native menu's items (`lumen://command`) and update notices
 * (`lumen://update`: found by the daily check or the menu's "Check for
 * Updates…"; installing waits for a click).
 */
function MenuCommands() {
  const navigate = useNavigate();
  const onUpdate = (n: UpdateNotice) => {
    if (n.status === "available")
      toast({
        title: t("desktop.update_found", { version: n.version }),
        actionLabel: t("desktop.restart_to_update"),
        action: () =>
          void desktop
            .installUpdate()
            .catch((e: unknown) => toast({ title: t("error.invalid", { detail: String(e) }) })),
      });
    else if (n.status === "none") toast({ title: t("desktop.up_to_date") });
    else toast({ title: t("error.invalid", { detail: n.message }) });
  };
  onMount(() => {
    const stopCommands = listenShellCommands(navigate);
    const stopUpdates = onShellEvent<UpdateNotice>("lumen://update", onUpdate);
    onCleanup(() => {
      stopCommands();
      void stopUpdates.then((stop) => stop());
    });
  });
  return null;
}

/** Around every page: notifications, confirmations and desktop links. */
function Shell(props: RouteSectionProps) {
  return (
    <>
      {props.children}
      <Toasts />
      <ConfirmHost />
      <UnlockHost />
      <SafeModeBanner />
      {isDesktop() && <DeepLinks />}
      {isDesktop() && <MenuCommands />}
    </>
  );
}

/** The tray and the app menu speak the app's language. */
function TrayLabels() {
  createEffect(() => {
    locale();
    void desktop
      .setTrayLabels({
        open: t("tray.open"),
        quit: t("tray.quit"),
        unread: t("tray.unread"),
        refresh: t("tray.refresh"),
      })
      .catch(() => {});
    void desktop.setMenuLabels(shellLabels()).catch(() => {});
  });
  return null;
}

export function App(props: { client?: QueryClient }) {
  const client = props.client ?? makeQueryClient();
  onMount(loadLater);
  return (
    // An error nothing else caught replaces the page with a way out (reload,
    // copy the details, safe mode) instead of leaving it blank.
    <ErrorBoundary fallback={(error) => <CrashScreen error={error} />}>
      <QueryClientProvider client={client}>
        {isDesktop() && <TrayLabels />}
        <CrashProbe />
        <Router root={Shell}>
          <Route path="/connect" component={ConnectPage} />
          <Route path="/login" component={GuardedSignIn} />
          <Route path="/signup" component={GuardedSignUp} />
          <Route path="/" component={Signed}>
            {/* One route for every list, so the reader stays mounted from list to
                list (separate routes would build the whole layout again on
                each tab switch); the Hidden tab's lists are the /hidden ones. */}
            <Route path={READER_PATHS} component={ReaderLayout} />
            <Route path="/settings/:tab?" component={SettingsPage} />
            {/* Old bookmarks (legacy paths) land on today's route; anything else on All. */}
            <Route path="*" component={() => <Navigate href={legacyPath(useLocation().pathname)} />} />
          </Route>
        </Router>
      </QueryClientProvider>
    </ErrorBoundary>
  );
}
