import { Navigate } from "@solidjs/router";
import { createSignal, type JSX, Match, Show, Switch } from "solid-js";
import { connectError, desktop, useDesktopState } from "../../api/desktop";
import { isDesktop } from "../../api/transport";
import { FormStatus } from "../../components/FormStatus";
import { t } from "../../i18n";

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
  const state = useDesktopState();
  const [error, setError] = createSignal<string>();
  const [busy, setBusy] = createSignal(false);
  // A server saved by an older version over plain http:// on the network.
  const refused = () => {
    const r = state.data?.refused_server;
    if (!r) return undefined;
    if (r.reason !== "needs_https") return connectError(r.reason);
    let server = r.url;
    try {
      server = new URL(r.url).host;
    } catch {}
    return t("connect.saved_needs_https", { server });
  };
  const submit = async (e: SubmitEvent) => {
    e.preventDefault();
    const url = String(new FormData(e.currentTarget as HTMLFormElement).get("url") ?? "");
    setBusy(true);
    setError(undefined);
    try {
      // Switching servers keeps the old server's token in the keychain,
      // under its own address, for switching back.
      await desktop.connect(url);
      // A fresh page, not just a route change: the shell lets the page frame
      // its server (YouTube plays through it) in the CSP it sends with the
      // page. The gate then sends people on: the reader if this computer is
      // still signed in there, else sign-in (or setup on a new server).
      location.replace("/");
    } catch (err) {
      setError(connectError(err));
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
                value={state.data?.server_url ?? state.data?.refused_server?.url ?? ""}
                required
                autofocus
              />
            </label>
            <FormStatus error={error() ?? refused()} />
            <button class="button primary" type="submit" disabled={busy()}>
              {t("connect.button")}
            </button>
          </form>
        </section>
      </main>
    </Show>
  );
}
