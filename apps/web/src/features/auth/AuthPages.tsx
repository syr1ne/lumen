import { A, useNavigate } from "@solidjs/router";
import { useQueryClient } from "@tanstack/solid-query";
import { createSignal, type JSX, Match, Show, Switch } from "solid-js";
import { api, unwrap } from "../../api/client";
import { keys, useMeta } from "../../api/queries";
import { FormStatus } from "../../components/FormStatus";
import { t } from "../../i18n";
import { errorText } from "../../lib/errors";
import { clearCachedAccountData } from "../../lib/offline/worker";
import { announceAccount } from "./account";
import { ServerLine } from "./ConnectPage";

function AuthCard(props: { title: string; children: JSX.Element }) {
  return (
    <main class="auth-page">
      <section class="auth-card">
        <h1 class="brand">Lumen</h1>
        <h2>{props.title}</h2>
        {props.children}
      </section>
    </main>
  );
}

function useSignedIn() {
  const qc = useQueryClient();
  const navigate = useNavigate();
  return (data: { user: { id: number } }) => {
    qc.clear();
    qc.setQueryData(keys.session, data);
    // Other tabs of the old account stop what is still theirs.
    announceAccount(data.user.id);
    navigate("/", { replace: true });
  };
}

export function SignIn() {
  const done = useSignedIn();
  const meta = useMeta();
  const [error, setError] = createSignal<string>();
  const [busy, setBusy] = createSignal(false);
  const submit = async (e: SubmitEvent) => {
    e.preventDefault();
    const form = new FormData(e.currentTarget as HTMLFormElement);
    setBusy(true);
    setError(undefined);
    try {
      // Another account's cached answers never show for this one.
      clearCachedAccountData();
      await unwrap(
        api.POST("/api/v1/auth/login", {
          body: {
            username: String(form.get("username")).trim(),
            password: String(form.get("password")),
          },
        }),
      );
      // The session cookie is set; load who we are.
      const session = await unwrap(api.GET("/api/v1/auth/session"));
      done(session);
    } catch (err) {
      setError(errorText(err));
    } finally {
      setBusy(false);
    }
  };
  return (
    <AuthCard title={t("auth.sign_in")}>
      <form class="stack" onSubmit={submit}>
        <label>
          {t("auth.username")}
          <input
            name="username"
            autocomplete="username"
            autocapitalize="none"
            spellcheck={false}
            maxLength={32}
            required
          />
        </label>
        <label>
          {t("auth.password")}
          <input name="password" type="password" autocomplete="current-password" required />
        </label>
        <FormStatus error={error()} />
        <button class="button primary" type="submit" disabled={busy()}>
          {t("auth.sign_in")}
        </button>
      </form>
      <p class="muted small">{t("auth.forgot_hint")}</p>
      <Show when={meta.data && meta.data.registration !== "closed"}>
        <p class="muted">
          {t("auth.no_account")} <A href="/signup">{t("auth.sign_up")}</A>
        </p>
      </Show>
      <ServerLine />
    </AuthCard>
  );
}

export function SignUp() {
  const done = useSignedIn();
  const meta = useMeta();
  const [error, setError] = createSignal<string>();
  const [busy, setBusy] = createSignal(false);
  const setup = () => meta.data?.setup_required === true;
  const needsInvite = () => !setup() && meta.data?.registration === "invite_only";
  const submit = async (e: SubmitEvent) => {
    e.preventDefault();
    const form = new FormData(e.currentTarget as HTMLFormElement);
    if (form.get("password") !== form.get("confirm")) {
      setError(t("auth.passwords_differ"));
      return;
    }
    setBusy(true);
    setError(undefined);
    try {
      const invite = String(form.get("invite") ?? "").trim();
      await unwrap(
        api.POST("/api/v1/auth/signup", {
          body: {
            username: String(form.get("username")).trim(),
            password: String(form.get("password")),
            name: String(form.get("name") ?? ""),
            invite_code: invite || null,
          },
        }),
      );
      const session = await unwrap(api.GET("/api/v1/auth/session"));
      done(session);
    } catch (err) {
      setError(errorText(err));
    } finally {
      setBusy(false);
    }
  };
  return (
    <AuthCard title={setup() ? t("auth.setup_title") : t("auth.sign_up")}>
      <Switch>
        <Match when={meta.data?.registration === "closed" && !setup()}>
          <p>{t("auth.registration_closed")}</p>
          <A href="/login">{t("auth.sign_in")}</A>
        </Match>
        <Match when={meta.data}>
          <Show when={setup()}>
            <p class="muted">{t("auth.setup_hint")}</p>
          </Show>
          <form class="stack" onSubmit={submit}>
            <label>
              {t("auth.name")}
              <input name="name" autocomplete="name" />
            </label>
            <div class="field">
              <label>
                {t("auth.username")}
                <input
                  name="username"
                  autocomplete="username"
                  autocapitalize="none"
                  spellcheck={false}
                  minLength={3}
                  maxLength={32}
                  pattern="[A-Za-z0-9._\-]{3,32}"
                  required
                  aria-describedby="username-rule"
                />
              </label>
              <small class="muted" id="username-rule">
                {t("auth.username_rule")}
              </small>
            </div>
            <div class="field">
              <label>
                {t("auth.password")}
                <input
                  name="password"
                  type="password"
                  autocomplete="new-password"
                  minLength={10}
                  required
                  aria-describedby="password-rule"
                />
              </label>
              <small class="muted" id="password-rule">
                {t("auth.password_rule")}
              </small>
            </div>
            <label>
              {t("auth.password_again")}
              <input name="confirm" type="password" autocomplete="new-password" required />
            </label>
            <Show when={needsInvite()}>
              <label>
                {t("auth.invite_code")}
                <input name="invite" autocomplete="off" required />
              </label>
            </Show>
            <FormStatus error={error()} />
            <button class="button primary" type="submit" disabled={busy()}>
              {setup() ? t("auth.create_admin") : t("auth.sign_up")}
            </button>
          </form>
          <Show when={!setup()}>
            <p class="muted">
              {t("auth.have_account")} <A href="/login">{t("auth.sign_in")}</A>
            </p>
          </Show>
        </Match>
      </Switch>
      <ServerLine />
    </AuthCard>
  );
}
