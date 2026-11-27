import { Navigate, useNavigate } from "@solidjs/router";
import { createQuery, useQueryClient } from "@tanstack/solid-query";
import { createSignal, type JSX, Match, Show, Switch } from "solid-js";
import { desktop } from "../../api/desktop";
import { isDesktop } from "../../api/transport";
import { t } from "../../i18n";

export const desktopKey = ["desktop"] as const;

/** The shell's state (desktop only). */
export function useDesktopState() {
  return createQuery(() => ({
    queryKey: desktopKey,
    queryFn: desktop.state,
    enabled: isDesktop(),
    staleTime: Number.POSITIVE_INFINITY,
  }));
}

/**
 * In the desktop app, pages that talk to the server need one chosen first;
 * this sends people to the connect page until then. In browsers it just
 * shows its children.
 */
export function NeedsServer(props: { children: JSX.Element }) {
  const state = useDesktopState();
  return (
    <Switch>
      <Match when={!isDesktop()}>{props.children}</Match>
      <Match when={state.data && !state.data.server_url}>
        <Navigate href="/connect" />
      </Match>
      <Match when={state.data?.server_url}>{props.children}</Match>
    </Switch>
  );
}

/** "Server: reader.example.com · Change" under the sign-in forms (desktop only). */
export function ServerLine() {
  const state = useDesktopState();
  return (
    <Show when={isDesktop() && state.data?.server_url}>
      {(url) => (
        <p class="muted small">
          {t("connect.server", { server: new URL(url()).host })} ·{" "}
          <a href="/connect">{t("connect.change")}</a>
        </p>
      )}
    </Show>
  );
}

export function ConnectPage() {
  const qc = useQueryClient();
  const navigate = useNavigate();
  const state = useDesktopState();
  const [error, setError] = createSignal<string>();
  const [busy, setBusy] = createSignal(false);
  const submit = async (e: SubmitEvent) => {
    e.preventDefault();
    const url = String(new FormData(e.currentTarget as HTMLFormElement).get("url") ?? "");
    setBusy(true);
    setError(undefined);
    try {
      // Switching servers keeps the old server's token in the keychain,
      // under its own address, for switching back.
      await desktop.connect(url);
      qc.clear();
      // The gate sends people on: the reader if this computer is still
      // signed in there, else sign-in (or setup on a new server).
      navigate("/", { replace: true });
    } catch (err) {
      // The shell explains in English (e.g. "use https:// for a server on the internet").
      setError(t("connect.failed", { detail: err instanceof Error ? err.message : String(err) }));
    } finally {
      setBusy(false);
    }
  };
  return (
    <Show when={isDesktop()} fallback={<Navigate href="/" />}>
      <main class="auth-page">
        <section class="auth-card">
          <h1 class="brand">Lumen</h1>
          <h2>{t("connect.title")}</h2>
          <p class="muted">{t("connect.hint")}</p>
          <form class="stack" onSubmit={submit}>
            <label>
              {t("connect.address")}
              <input
                name="url"
                type="text"
                inputmode="url"
                autocomplete="url"
                placeholder="https://reader.example.com"
                value={state.data?.server_url ?? ""}
                required
                autofocus
              />
            </label>
            <Show when={error()}>
              <p class="form-error" role="alert">
                {error()}
              </p>
            </Show>
            <button class="button primary" type="submit" disabled={busy()}>
              {t("connect.button")}
            </button>
          </form>
        </section>
      </main>
    </Show>
  );
}
