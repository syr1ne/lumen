import { Navigate, Route, Router, type RouteSectionProps } from "@solidjs/router";
import { QueryClient, QueryClientProvider } from "@tanstack/solid-query";
import { ApiError } from "./api/client";
import { AuthGate } from "./features/auth/AuthGate";
import { SignIn, SignUp } from "./features/auth/AuthPages";
import { ReaderLayout } from "./features/layout/ReaderLayout";
import { SettingsPage } from "./features/settings/SettingsPage";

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
  return <AuthGate>{props.children}</AuthGate>;
}

export function App(props: { client?: QueryClient }) {
  const client = props.client ?? makeQueryClient();
  return (
    <QueryClientProvider client={client}>
      <Router>
        <Route path="/login" component={SignIn} />
        <Route path="/signup" component={SignUp} />
        <Route path="/" component={Signed}>
          <Route path="/" component={ReaderLayout} />
          <Route path="/feed/:feedId" component={ReaderLayout} />
          <Route path="/folder/:folderId" component={ReaderLayout} />
          <Route path="/starred" component={ReaderLayout} />
          <Route path="/later" component={ReaderLayout} />
          <Route path="/settings/:tab?" component={SettingsPage} />
          <Route path="*" component={() => <Navigate href="/" />} />
        </Route>
      </Router>
    </QueryClientProvider>
  );
}
