import { Navigate, Route, Router, type RouteSectionProps } from "@solidjs/router";
import { QueryClient, QueryClientProvider } from "@tanstack/solid-query";
import { createEffect } from "solid-js";
import { ApiError } from "./api/client";
import { desktop } from "./api/desktop";
import { isDesktop } from "./api/transport";
import { AuthGate } from "./features/auth/AuthGate";
import { SignIn, SignUp } from "./features/auth/AuthPages";
import { ConnectPage, NeedsServer } from "./features/auth/ConnectPage";
import { ReaderLayout } from "./features/layout/ReaderLayout";
import { PublicList } from "./features/public/PublicList";
import { SettingsPage } from "./features/settings/SettingsPage";
import { locale, t } from "./i18n";

export function makeQueryClient(): QueryClient {
  return new QueryClient({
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
}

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

/** The tray menu speaks the app's language. */
function TrayLabels() {
  createEffect(() => {
    locale();
    void desktop
      .setTrayLabels({ open: t("tray.open"), quit: t("tray.quit"), unread: t("tray.unread") })
      .catch(() => {});
  });
  return null;
}

export function App(props: { client?: QueryClient }) {
  const client = props.client ?? makeQueryClient();
  return (
    <QueryClientProvider client={client}>
      {isDesktop() && <TrayLabels />}
      <Router>
        <Route path="/connect" component={ConnectPage} />
        <Route path="/l/:slug" component={PublicList} />
        <Route path="/login" component={GuardedSignIn} />
        <Route path="/signup" component={GuardedSignUp} />
        <Route path="/" component={Signed}>
          <Route path="/" component={ReaderLayout} />
          <Route path="/feed/:feedId" component={ReaderLayout} />
          <Route path="/folder/:folderId" component={ReaderLayout} />
          <Route path="/view/:view" component={ReaderLayout} />
          <Route path="/smart/:smartId" component={ReaderLayout} />
          <Route path="/list/:listId" component={ReaderLayout} />
          <Route path="/starred" component={ReaderLayout} />
          <Route path="/later" component={ReaderLayout} />
          <Route path="/settings/:tab?" component={SettingsPage} />
          <Route path="*" component={() => <Navigate href="/" />} />
        </Route>
      </Router>
    </QueryClientProvider>
  );
}
