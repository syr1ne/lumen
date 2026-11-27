import { Navigate, useNavigate } from "@solidjs/router";
import { createQuery, useQueryClient } from "@tanstack/solid-query";
import { createContext, type JSX, Match, onCleanup, onMount, Switch, useContext } from "solid-js";
import { ApiError, type User } from "../../api/client";
import { connectLiveEvents } from "../../api/events";
import { fetchSession, keys, useMeta } from "../../api/queries";
import { Spinner } from "../../components/Spinner";
import { toast } from "../../components/Toasts";
import { t } from "../../i18n";
import { pullPrefs, startPrefSync } from "../../lib/prefsync";
import { setNewEntries } from "../layout/ui";
import { onPlaybackChanged } from "../media/playback";
import { episode } from "../media/player";

const UserContext = createContext<() => User>();

/** The signed-in user (inside the AuthGate). */
export function useUser(): () => User {
  const user = useContext(UserContext);
  if (!user) throw new Error("useUser outside AuthGate");
  return user;
}

/** Shows its children once signed in; otherwise sends people to sign in (or set up). */
export function AuthGate(props: { children: JSX.Element }) {
  const session = createQuery(() => ({ queryKey: keys.session, queryFn: fetchSession, staleTime: 300_000 }));
  const meta = useMeta();
  const unauthorized = () => session.error instanceof ApiError && session.error.status === 401;
  return (
    <Switch>
      {/* Checked first: a failed refetch keeps the old session data. */}
      <Match when={unauthorized() && meta.data}>
        {(m) => <Navigate href={m().setup_required ? "/signup" : "/login"} />}
      </Match>
      <Match when={session.data}>
        {(s) => (
          <UserContext.Provider value={() => s().user}>
            <Live user={s().user.id} />
            {props.children}
          </UserContext.Provider>
        )}
      </Match>
      <Match when={session.error && !unauthorized()}>
        <div class="center-page">
          <p role="alert">{t("error.server_unreachable")}</p>
          <button type="button" class="button" onClick={() => void session.refetch()}>
            {t("action.retry")}
          </button>
        </div>
      </Match>
      <Match when={true}>
        <div class="center-page">
          <Spinner label={t("status.loading")} />
        </div>
      </Match>
    </Switch>
  );
}

/** Keeps the live event stream open and preferences synced while signed in. */
function Live(props: { user: number }) {
  const qc = useQueryClient();
  const navigate = useNavigate();
  onMount(() => onCleanup(startPrefSync(props.user)));
  onMount(() =>
    onCleanup(
      connectLiveEvents(qc, {
        onPreferences: pullPrefs,
        // Not our own saves of the episode playing here.
        onPlayback: (id) => {
          if (id === undefined || episode()?.entryId !== id) onPlaybackChanged(id);
        },
        onNewEntries: () => setNewEntries(true),
        onNotify: (e) =>
          toast({
            title: e.title || t("entry.untitled"),
            body: e.feed_title,
            action: () => navigate(`/feed/${e.feed_id}?entry=${e.entry_id}`),
          }),
      }),
    ),
  );
  return null;
}
