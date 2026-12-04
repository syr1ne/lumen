import { Navigate, useNavigate } from "@solidjs/router";
import { createQuery, useQueryClient } from "@tanstack/solid-query";
import {
  createContext,
  createEffect,
  type JSX,
  Match,
  on,
  onCleanup,
  onMount,
  Show,
  Switch,
  useContext,
} from "solid-js";
import { ApiError, type User } from "../../api/client";
import { connectLiveEvents, liveConnected } from "../../api/events";
import { fetchSession, keys, refreshReading, useMeta } from "../../api/queries";
import { Spinner } from "../../components/Spinner";
import { toast } from "../../components/Toasts";
import { t } from "../../i18n";
import { showSystemNotification } from "../../lib/notify";
import { flushStateQueue, releaseHeldStateChanges, startStateQueue } from "../../lib/offline/sync";
import { claimCache, onWorkerNavigate } from "../../lib/offline/worker";
import { pullPrefs, startPrefSync } from "../../lib/prefsync";
import { hiddenUnlocked } from "../hidden/lock";
import { refreshHiddenStatus, startHidden } from "../hidden/state";
import { noteArrival } from "../layout/ui";
import { onPlaybackChanged, playbackSignedIn, setPlaybackAccount } from "../media/playback";
import { episode, stop } from "../media/player";
import { whileSignedIn } from "./account";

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
            {/* Restarted for another account (a cached session can be replaced). */}
            <Show when={s().user.id} keyed>
              {(id) => <Live user={id} />}
            </Show>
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
  // Podcast positions are this account's; the episode playing is too. When
  // the account changes (signed out, or another one in, here or in another
  // tab) it stops without saving: a save would reach the wrong account.
  setPlaybackAccount(props.user);
  onCleanup(() => {
    stop({ save: false });
    setPlaybackAccount(undefined);
  });
  // Hidden feeds: locked when the app starts (unless this tab unlocked
  // them), locked again after ten idle minutes.
  onMount(() => onCleanup(startHidden(qc)));
  onMount(() =>
    onCleanup(
      connectLiveEvents(qc, {
        onPreferences: pullPrefs,
        onHidden: () => void refreshHiddenStatus(),
        // Not our own saves of the episode playing here.
        onPlayback: (id) => {
          if (id === undefined || episode()?.entryId !== id) onPlaybackChanged(id);
        },
        onNewEntries: noteArrival,
        onNotify: (e) => {
          const url = `/feed/${e.feed_id}?entry=${e.entry_id}`;
          const title = e.title || t("entry.untitled");
          // In the background: a system notification (or the push the
          // service worker shows); otherwise a toast.
          void showSystemNotification(
            { title, body: e.feed_title, url, tag: `lumen-entry-${e.entry_id}` },
            navigate,
          ).then((shown) => {
            if (!shown) toast({ title, body: e.feed_title, action: () => navigate(url) });
          });
        },
      }),
    ),
  );
  // Offline reading: the worker caches this account's answers; changes made
  // offline (or before a reload) are sent, and sent again on reconnecting.
  onMount(() => {
    claimCache(props.user);
    onWorkerNavigate(navigate);
    onCleanup(() => onWorkerNavigate(undefined));
  });
  // What sends as this account: its read / star changes, its preferences
  // and its podcast positions.
  // When another tab changes the account they stop at once, before the
  // session is checked again (and this restarts for the new account).
  onMount(() =>
    onCleanup(
      whileSignedIn(
        props.user,
        [
          () => startPrefSync(props.user),
          () => startStateQueue(props.user, () => void refreshReading(qc)),
          () => playbackSignedIn(props.user),
        ],
        () => {
          stop({ save: false });
          void qc.invalidateQueries({ queryKey: keys.session });
        },
      ),
    ),
  );
  createEffect(on(liveConnected, (up) => up && flushStateQueue(), { defer: true }));
  // Changes to hidden feeds' entries that went out after they locked.
  createEffect(on(hiddenUnlocked, (unlocked) => unlocked && releaseHeldStateChanges()));
  return null;
}
