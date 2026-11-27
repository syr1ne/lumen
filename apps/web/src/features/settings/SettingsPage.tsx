import { A, useNavigate, useParams } from "@solidjs/router";
import { createQuery, useQueryClient } from "@tanstack/solid-query";
import { createSignal, For, type JSX, Match, Show, Switch } from "solid-js";
import { api, type Invite, type ServerSettings, unwrap } from "../../api/client";
import { desktop } from "../../api/desktop";
import { keys } from "../../api/queries";
import { isDesktop } from "../../api/transport";
import { Icon } from "../../components/Icon";
import { dateTime, type Key, LOCALES, type Locale, locale, relativeTime, setLocale, t } from "../../i18n";
import { errorText } from "../../lib/errors";
import {
  type Layout,
  layout,
  markReadOnOpen,
  proxyImages,
  type Side,
  setLayout,
  setMarkReadOnOpen,
  setProxyImages,
  setSidebarSide,
  setTheme,
  sidebarSide,
  type Theme,
  theme,
} from "../../lib/prefs";
import { useUser } from "../auth/AuthGate";
import { desktopKey, useDesktopState } from "../auth/ConnectPage";
import { RulesSettings } from "../rules/RulesSettings";

const TABS: { id: string; label: Key; admin?: boolean; desktop?: boolean }[] = [
  { id: "account", label: "settings.account" },
  { id: "devices", label: "settings.devices" },
  { id: "appearance", label: "settings.appearance" },
  { id: "library", label: "settings.library" },
  { id: "rules", label: "rules.title" },
  { id: "desktop", label: "desktop.tab", desktop: true },
  { id: "server", label: "settings.server", admin: true },
];

function Status(props: { ok?: string | undefined; error?: string | undefined }) {
  return (
    <>
      <Show when={props.ok}>
        <p class="form-ok" role="status">
          {props.ok}
        </p>
      </Show>
      <Show when={props.error}>
        <p class="form-error" role="alert">
          {props.error}
        </p>
      </Show>
    </>
  );
}

function useFormStatus() {
  const [ok, setOk] = createSignal<string>();
  const [error, setError] = createSignal<string>();
  const run = async (work: () => Promise<unknown>, done: string) => {
    setOk(undefined);
    setError(undefined);
    try {
      await work();
      setOk(done);
      return true;
    } catch (e) {
      setError(errorText(e));
      return false;
    }
  };
  const fail = (message: string) => {
    setOk(undefined);
    setError(message);
  };
  const succeed = (message: string) => {
    setError(undefined);
    setOk(message);
  };
  return { ok, error, run, fail, succeed };
}

/** The desktop shell rejects with a plain (English) message. */
function shellError(e: unknown): string {
  return t("error.invalid", { detail: e instanceof Error ? e.message : String(e) });
}

function Account() {
  const user = useUser();
  const qc = useQueryClient();
  const navigate = useNavigate();
  const profile = useFormStatus();
  const password = useFormStatus();
  return (
    <>
      <section class="settings-section">
        <h2>{t("settings.profile")}</h2>
        <form
          class="stack"
          onSubmit={(e) => {
            e.preventDefault();
            const name = String(new FormData(e.currentTarget).get("name") ?? "");
            void profile.run(async () => {
              await unwrap(api.PATCH("/api/v1/account", { body: { name } }));
              await qc.invalidateQueries({ queryKey: keys.session });
            }, t("status.saved"));
          }}
        >
          <label>
            {t("auth.email")}
            <input value={user().email} disabled />
          </label>
          <label>
            {t("auth.name")}
            <input name="name" value={user().name} maxLength={100} />
          </label>
          <Status ok={profile.ok()} error={profile.error()} />
          <button class="button primary" type="submit">
            {t("action.save")}
          </button>
        </form>
      </section>
      <section class="settings-section">
        <h2>{t("settings.change_password")}</h2>
        <form
          class="stack"
          onSubmit={(e) => {
            e.preventDefault();
            const form = e.currentTarget;
            const data = new FormData(form);
            if (data.get("new") !== data.get("confirm")) {
              password.fail(t("auth.passwords_differ"));
              return;
            }
            void password
              .run(
                () =>
                  unwrap(
                    api.POST("/api/v1/account/password", {
                      body: { current: String(data.get("current")), new: String(data.get("new")) },
                    }),
                  ),
                t("settings.password_changed"),
              )
              .then((ok) => ok && form.reset());
          }}
        >
          <label>
            {t("settings.current_password")}
            <input name="current" type="password" autocomplete="current-password" required />
          </label>
          <div class="field">
            <label>
              {t("settings.new_password")}
              <input
                name="new"
                type="password"
                autocomplete="new-password"
                minLength={10}
                required
                aria-describedby="new-password-rule"
              />
            </label>
            <small class="muted" id="new-password-rule">
              {t("auth.password_rule")}
            </small>
          </div>
          <label>
            {t("auth.password_again")}
            <input name="confirm" type="password" autocomplete="new-password" required />
          </label>
          <Status ok={password.ok()} error={password.error()} />
          <button class="button primary" type="submit">
            {t("settings.change_password")}
          </button>
        </form>
      </section>
      <section class="settings-section">
        <button
          type="button"
          class="button"
          onClick={async () => {
            await unwrap(api.POST("/api/v1/auth/logout")).catch(() => {});
            qc.clear();
            navigate("/login", { replace: true });
          }}
        >
          <Icon name="logout" /> {t("auth.sign_out")}
        </button>
      </section>
    </>
  );
}

function Devices() {
  const qc = useQueryClient();
  const sessions = createQuery(() => ({
    queryKey: keys.sessions,
    queryFn: () => unwrap(api.GET("/api/v1/account/sessions")),
  }));
  const status = useFormStatus();
  return (
    <section class="settings-section">
      <h2>{t("settings.devices")}</h2>
      <p class="muted">{t("settings.devices_hint")}</p>
      <ul class="list">
        <For each={sessions.data}>
          {(s) => (
            <li class="list-row">
              <div>
                <strong>
                  {s.kind === "device" ? s.name || t("settings.device") : t("settings.browser")}
                  <Show when={s.current}>
                    {" "}
                    <span class="badge">{t("settings.this_device")}</span>
                  </Show>
                </strong>
                <small class="muted">
                  {s.user_agent ?? ""} · {t("settings.last_used", { when: relativeTime(s.last_used_at) })}
                </small>
              </div>
              <Show when={!s.current}>
                <button
                  type="button"
                  class="button danger small"
                  onClick={() =>
                    void status.run(async () => {
                      await unwrap(
                        api.DELETE("/api/v1/account/sessions/{id}", { params: { path: { id: s.id } } }),
                      );
                      await qc.invalidateQueries({ queryKey: keys.sessions });
                    }, t("settings.signed_out_device"))
                  }
                >
                  {t("settings.sign_out_device")}
                </button>
              </Show>
            </li>
          )}
        </For>
      </ul>
      <Status ok={status.ok()} error={status.error()} />
    </section>
  );
}

function Choice<T extends string>(props: {
  legend: string;
  value: T;
  options: { value: T; label: string }[];
  onChange: (v: T) => void;
}): JSX.Element {
  return (
    <fieldset class="choices">
      <legend>{props.legend}</legend>
      <For each={props.options}>
        {(o) => (
          <label class="choice">
            <input
              type="radio"
              name={props.legend}
              checked={props.value === o.value}
              onChange={() => props.onChange(o.value)}
            />
            <span>{o.label}</span>
          </label>
        )}
      </For>
    </fieldset>
  );
}

function Appearance() {
  return (
    <section class="settings-section stack">
      <h2>{t("settings.appearance")}</h2>
      <label>
        {t("settings.language")}
        <select value={locale()} onChange={(e) => setLocale(e.currentTarget.value as Locale)}>
          <For each={LOCALES}>{(l) => <option value={l.id}>{l.name}</option>}</For>
        </select>
      </label>
      <Choice<Theme>
        legend={t("settings.theme")}
        value={theme()}
        onChange={setTheme}
        options={[
          { value: "system", label: t("settings.theme_system") },
          { value: "light", label: t("settings.theme_light") },
          { value: "dark", label: t("settings.theme_dark") },
        ]}
      />
      <Choice<Layout>
        legend={t("settings.layout")}
        value={layout()}
        onChange={setLayout}
        options={[
          { value: "auto", label: t("settings.layout_auto") },
          { value: "three", label: t("settings.layout_three") },
          { value: "wide", label: t("settings.layout_wide") },
        ]}
      />
      <Choice<Side>
        legend={t("settings.sidebar_side")}
        value={sidebarSide()}
        onChange={setSidebarSide}
        options={[
          { value: "left", label: t("settings.side_left") },
          { value: "right", label: t("settings.side_right") },
        ]}
      />
      <label class="check">
        <input
          type="checkbox"
          checked={markReadOnOpen()}
          onChange={(e) => setMarkReadOnOpen(e.currentTarget.checked)}
        />
        {t("settings.mark_read_on_open")}
      </label>
      <Show when={!isDesktop()}>
        <label class="check">
          <input
            type="checkbox"
            checked={proxyImages()}
            onChange={(e) => setProxyImages(e.currentTarget.checked)}
          />
          {t("settings.proxy_images")}
        </label>
      </Show>
    </section>
  );
}

function LibrarySettings() {
  const qc = useQueryClient();
  const status = useFormStatus();
  const [report, setReport] = createSignal<{ added: number; existing: number; failed: { url: string }[] }>();
  return (
    <section class="settings-section stack">
      <h2>{t("settings.opml")}</h2>
      <p class="muted">{t("settings.opml_hint")}</p>
      <label class="button file-button">
        {t("settings.opml_import")}
        <input
          type="file"
          accept=".opml,.xml,text/xml,text/x-opml"
          onChange={async (e) => {
            const file = e.currentTarget.files?.[0];
            e.currentTarget.value = "";
            if (!file) return;
            const text = await file.text();
            await status.run(async () => {
              const r = await unwrap(
                api.POST("/api/v1/opml", {
                  body: text,
                  bodySerializer: (b: string) => b,
                  headers: { "content-type": "text/x-opml" },
                }),
              );
              setReport(r);
              await qc.invalidateQueries({ queryKey: keys.library });
            }, t("settings.opml_imported"));
          }}
        />
      </label>
      <Show when={report()}>
        {(r) => (
          <div>
            <p>
              {t("settings.opml_report", {
                added: r().added,
                existing: r().existing,
                failed: r().failed.length,
              })}
            </p>
            <Show when={r().failed.length > 0}>
              <ul class="small muted">
                <For each={r().failed}>{(f) => <li>{f.url}</li>}</For>
              </ul>
            </Show>
          </div>
        )}
      </Show>
      <Show
        when={isDesktop()}
        fallback={
          // Same origin with the session cookie: a plain download link works.
          <a class="button" href="/api/v1/opml" download="lumen.opml">
            {t("settings.opml_export")}
          </a>
        }
      >
        <button
          type="button"
          class="button"
          onClick={async () => {
            try {
              status.succeed(t("desktop.saved_to", { path: await desktop.exportOpml() }));
            } catch (e) {
              status.fail(shellError(e));
            }
          }}
        >
          {t("settings.opml_export")}
        </button>
      </Show>
      <Status ok={status.ok()} error={status.error()} />
    </section>
  );
}

function Server() {
  const qc = useQueryClient();
  const settings = createQuery(() => ({
    queryKey: keys.serverSettings,
    queryFn: () => unwrap(api.GET("/api/v1/admin/settings")),
  }));
  const invites = createQuery(() => ({
    queryKey: keys.invites,
    queryFn: () => unwrap(api.GET("/api/v1/admin/invites")),
  }));
  const status = useFormStatus();
  const inviteStatus = useFormStatus();
  const [newCode, setNewCode] = createSignal<string>();
  const inviteState = (i: Invite) =>
    i.used_at
      ? t("settings.invite_used")
      : i.expires_at && new Date(i.expires_at) < new Date()
        ? t("settings.invite_expired")
        : t("settings.invite_open");
  return (
    <>
      <section class="settings-section">
        <h2>{t("settings.registration")}</h2>
        <Show when={settings.data}>
          {(s) => (
            <form
              class="stack"
              onSubmit={(e) => {
                e.preventDefault();
                const form = new FormData(e.currentTarget);
                const body: ServerSettings = {
                  registration: String(form.get("registration")) as ServerSettings["registration"],
                  max_feeds_per_user: Number(form.get("cap")),
                };
                void status.run(async () => {
                  await unwrap(api.PUT("/api/v1/admin/settings", { body }));
                  await qc.invalidateQueries({ queryKey: keys.serverSettings });
                  await qc.invalidateQueries({ queryKey: keys.meta });
                }, t("status.saved"));
              }}
            >
              <label>
                {t("settings.registration")}
                <select name="registration">
                  <option value="open" selected={s().registration === "open"}>
                    {t("settings.registration_open")}
                  </option>
                  <option value="invite_only" selected={s().registration === "invite_only"}>
                    {t("settings.registration_invite")}
                  </option>
                  <option value="closed" selected={s().registration === "closed"}>
                    {t("settings.registration_closed")}
                  </option>
                </select>
              </label>
              <div class="field">
                <label>
                  {t("settings.feed_cap")}
                  <input
                    name="cap"
                    type="number"
                    min="0"
                    max="1000000"
                    value={s().max_feeds_per_user}
                    aria-describedby="feed-cap-hint"
                  />
                </label>
                <small class="muted" id="feed-cap-hint">
                  {t("settings.feed_cap_hint")}
                </small>
              </div>
              <Status ok={status.ok()} error={status.error()} />
              <button class="button primary" type="submit">
                {t("action.save")}
              </button>
            </form>
          )}
        </Show>
      </section>
      <section class="settings-section">
        <h2>{t("settings.invites")}</h2>
        <form
          class="row"
          onSubmit={(e) => {
            e.preventDefault();
            const form = e.currentTarget;
            const note = String(new FormData(form).get("note") ?? "");
            void inviteStatus.run(async () => {
              const created = await unwrap(
                api.POST("/api/v1/admin/invites", { body: { note, expires_in_days: 14 } }),
              );
              setNewCode(created.code);
              form.reset();
              await qc.invalidateQueries({ queryKey: keys.invites });
            }, t("settings.invite_created"));
          }}
        >
          <input name="note" placeholder={t("settings.invite_note")} maxLength={200} />
          <button class="button" type="submit">
            {t("settings.invite_create")}
          </button>
        </form>
        <Show when={newCode()}>
          <p class="code-box">
            {t("settings.invite_code_once")} <code>{newCode()}</code>
          </p>
        </Show>
        <Status ok={inviteStatus.ok()} error={inviteStatus.error()} />
        <ul class="list">
          <For each={invites.data}>
            {(i) => (
              <li class="list-row">
                <div>
                  <strong>{i.note || t("settings.invite_untitled")}</strong>
                  <small class="muted">
                    {inviteState(i)} · {dateTime(i.created_at)}
                  </small>
                </div>
                <button
                  type="button"
                  class="button small"
                  onClick={() =>
                    void inviteStatus.run(async () => {
                      await unwrap(
                        api.DELETE("/api/v1/admin/invites/{id}", { params: { path: { id: i.id } } }),
                      );
                      await qc.invalidateQueries({ queryKey: keys.invites });
                    }, t("settings.invite_deleted"))
                  }
                >
                  {t("action.delete")}
                </button>
              </li>
            )}
          </For>
        </ul>
      </section>
    </>
  );
}

function DesktopSettings() {
  const qc = useQueryClient();
  const navigate = useNavigate();
  const state = useDesktopState();
  const status = useFormStatus();
  const [update, setUpdate] = createSignal<{ version: string } | null>();
  const refresh = () => qc.invalidateQueries({ queryKey: desktopKey });
  return (
    <Show when={state.data}>
      {(s) => (
        <>
          <section class="settings-section stack">
            <h2>{t("desktop.server")}</h2>
            <p>
              <code>{s().server_url}</code>
            </p>
            <div class="row">
              <A class="button" href="/connect">
                {t("desktop.change_server")}
              </A>
              <button
                type="button"
                class="button danger"
                onClick={async () => {
                  if (!confirm(t("desktop.disconnect_confirm"))) return;
                  await desktop.disconnect().catch(() => {});
                  qc.clear();
                  navigate("/connect", { replace: true });
                }}
              >
                {t("desktop.disconnect")}
              </button>
            </div>
          </section>
          <section class="settings-section stack">
            <h2>{t("desktop.app")}</h2>
            <label class="check">
              <input
                type="checkbox"
                checked={s().start_at_login}
                onChange={async (e) => {
                  try {
                    await desktop.setStartAtLogin(e.currentTarget.checked);
                    await refresh();
                    status.succeed(t("status.saved"));
                  } catch (err) {
                    status.fail(shellError(err));
                  }
                }}
              />
              {t("desktop.start_at_login")}
            </label>
            <label class="check">
              <input
                type="checkbox"
                checked={s().close_to_tray}
                onChange={async (e) => {
                  try {
                    await desktop.setCloseToTray(e.currentTarget.checked);
                    await refresh();
                    status.succeed(t("status.saved"));
                  } catch (err) {
                    status.fail(shellError(err));
                  }
                }}
              />
              {t("desktop.close_to_tray")}
            </label>
          </section>
          <section class="settings-section stack">
            <h2>{t("desktop.updates")}</h2>
            <p class="muted">{t("desktop.version", { version: s().version })}</p>
            <Show when={s().can_update} fallback={<p class="muted">{t("desktop.no_updater")}</p>}>
              <div class="row">
                <button
                  type="button"
                  class="button"
                  onClick={async () => {
                    try {
                      const found = await desktop.checkUpdate();
                      setUpdate(found);
                      status.succeed(
                        found
                          ? t("desktop.update_found", { version: found.version })
                          : t("desktop.up_to_date"),
                      );
                    } catch (e) {
                      status.fail(shellError(e));
                    }
                  }}
                >
                  {t("desktop.check_updates")}
                </button>
                <Show when={update()}>
                  {(u) => (
                    <button
                      type="button"
                      class="button primary"
                      onClick={() => desktop.installUpdate().catch((e) => status.fail(shellError(e)))}
                    >
                      {t("desktop.install_update", { version: u().version })}
                    </button>
                  )}
                </Show>
              </div>
            </Show>
          </section>
          <Status ok={status.ok()} error={status.error()} />
        </>
      )}
    </Show>
  );
}

export function SettingsPage() {
  const params = useParams<{ tab?: string }>();
  const user = useUser();
  const tab = () => params.tab ?? "account";
  return (
    <div class="settings-page">
      <nav class="settings-nav" aria-label={t("nav.settings")}>
        <A href="/" class="nav-item">
          <Icon name="back" />
          <span class="nav-label">{t("settings.back")}</span>
        </A>
        <For each={TABS.filter((x) => (!x.admin || user().is_admin) && (!x.desktop || isDesktop()))}>
          {(x) => (
            <A href={`/settings/${x.id}`} class="nav-item" classList={{ active: tab() === x.id }}>
              <span class="nav-label">{t(x.label)}</span>
            </A>
          )}
        </For>
      </nav>
      <main class="settings-main">
        <Switch>
          <Match when={tab() === "account"}>
            <Account />
          </Match>
          <Match when={tab() === "devices"}>
            <Devices />
          </Match>
          <Match when={tab() === "appearance"}>
            <Appearance />
          </Match>
          <Match when={tab() === "library"}>
            <LibrarySettings />
          </Match>
          <Match when={tab() === "rules"}>
            <RulesSettings />
          </Match>
          <Match when={tab() === "desktop" && isDesktop()}>
            <DesktopSettings />
          </Match>
          <Match when={tab() === "server" && user().is_admin}>
            <Server />
          </Match>
        </Switch>
      </main>
    </div>
  );
}
