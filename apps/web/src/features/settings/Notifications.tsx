// Settings → Notifications: what sends them, this browser's permission,
// push for this browser (VAPID Web Push, through the server), a test, and
// the browsers that receive pushes. Lazy-loaded: only opened to change it.

import { A } from "@solidjs/router";
import { createQuery, useQueryClient } from "@tanstack/solid-query";
import {
  createMemo,
  createResource,
  createSignal,
  For,
  Match,
  onCleanup,
  onMount,
  Show,
  Switch,
} from "solid-js";
import { ApiError, api, type Schemas, unwrap } from "../../api/client";
import { isDesktop } from "../../api/transport";
import { FormStatus, useFormStatus } from "../../components/FormStatus";
import { focusAfterRemoval } from "../../components/focus";
import { Icon } from "../../components/Icon";
import { toast, toastError } from "../../components/Toasts";
import { dateTime, relativeTime, t } from "../../i18n";
import { parseUserAgent } from "../../lib/devices";
import { errorText } from "../../lib/errors";
import {
  permission,
  pushSubscription,
  pushSupported,
  refreshPermission,
  requestPermission,
  turnOffPushHere,
} from "../../lib/notify";
import { workerRegistration } from "../../lib/offline/worker";
import { SwitchRow } from "./controls";

type PushDevice = Schemas["PushDevice"];

const PUSH_KEY = ["push"] as const;

/** The browser didn't allow notifications. */
class Denied extends Error {}

/** "Chrome on macOS": how this browser is listed (in the language in use). */
export function browserName(ua: string): string {
  const info = parseUserAgent(ua);
  return t("devices.browser_on", {
    browser: info.browser ?? t("settings.browser"),
    os: info.os ?? t("settings.this_device"),
  });
}

/** The server key as `applicationServerKey` wants it. */
export function keyBytes(b64url: string): Uint8Array<ArrayBuffer> {
  const b64 = b64url.replace(/-/g, "+").replace(/_/g, "/");
  const raw = atob(b64 + "=".repeat((4 - (b64.length % 4)) % 4));
  const out = new Uint8Array(new ArrayBuffer(raw.length));
  for (let i = 0; i < raw.length; i++) out[i] = raw.charCodeAt(i);
  return out;
}

function Triggers() {
  return (
    <section class="settings-section" aria-labelledby="notify-h">
      <h2 id="notify-h">{t("notify.title")}</h2>
      <p class="section-hint">{t("notify.hint")}</p>
      <ul class="notify-triggers">
        <li>{t("notify.trigger_rules")}</li>
        <li>{t("notify.trigger_mute")}</li>
        <li>{t("notify.trigger_where")}</li>
      </ul>
      <div class="form-actions">
        <A href="/settings/rules" class="cell">
          <Icon name="settings" size={16} /> {t("notify.open_rules")}
        </A>
      </div>
    </section>
  );
}

function PermissionState() {
  return (
    <Switch>
      <Match when={permission() === "granted"}>
        <p class="notify-state" data-state="granted">
          <Icon name="check" size={16} /> {t("notify.allowed")}
        </p>
      </Match>
      <Match when={permission() === "denied"}>
        <p class="notify-state" data-state="denied" role="status">
          {t("notify.denied")}
        </p>
      </Match>
      <Match when={permission() === "default"}>
        <div class="notify-state" data-state="default">
          <span>{t("notify.ask_hint")}</span>
        </div>
        <div class="form-actions">
          <button type="button" class="cell primary" onClick={() => void requestPermission()}>
            <Icon name="bell" size={16} /> {t("notify.allow")}
          </button>
        </div>
      </Match>
      <Match when={permission() === "unsupported"}>
        <p class="notify-state" data-state="unsupported">
          {t("notify.unsupported")}
        </p>
      </Match>
    </Switch>
  );
}

function DeviceRow(props: {
  device: PushDevice;
  onRemove: (d: PushDevice) => void;
  onTest: (d: PushDevice) => void;
}) {
  const d = () => props.device;
  return (
    <li class="device-row" data-testid="push-device">
      <span class="device-icon" aria-hidden="true">
        <Icon name="bell" size={18} />
      </span>
      <div class="device-text">
        <strong>
          {d().name || t("notify.unnamed")}
          <Show when={d().current}>
            <span class="badge">{t("settings.this_device")}</span>
          </Show>
        </strong>
        <small>
          {t("notify.added", { when: dateTime(d().created_at) })}
          <Show when={d().last_sent_at}>
            {(at) => <> · {t("notify.last_sent", { when: relativeTime(at()) })}</>}
          </Show>
        </small>
        <Show when={d().last_error}>
          {(err) => <small class="device-error">{t("notify.last_error", { error: err() })}</small>}
        </Show>
      </div>
      <button type="button" class="cell" onClick={() => props.onTest(d())}>
        {t("notify.test_short")}
      </button>
      <button
        type="button"
        class="cell danger"
        onClick={(e) => {
          focusAfterRemoval(e.currentTarget, "li");
          props.onRemove(d());
        }}
      >
        {t("notify.remove")}
      </button>
    </li>
  );
}

function Push() {
  const qc = useQueryClient();
  const status = useFormStatus();
  const info = createQuery(() => ({ queryKey: PUSH_KEY, queryFn: () => unwrap(api.GET("/api/v1/push")) }));
  const [local, { refetch: refetchLocal }] = createResource(pushSubscription);
  const [busy, setBusy] = createSignal(false);
  const here = createMemo(() => {
    const endpoint = local()?.endpoint;
    return endpoint ? info.data?.devices.find((d) => d.endpoint === endpoint) : undefined;
  });
  const reload = async () => {
    await refetchLocal();
    await qc.invalidateQueries({ queryKey: PUSH_KEY });
  };

  const turnOn = async () => {
    const key = info.data?.public_key;
    if (!key) return;
    if ((await requestPermission()) !== "granted") throw new Denied();
    const reg = await workerRegistration();
    if (!reg) throw new Error("no service worker");
    let sub = await reg.pushManager.getSubscription();
    if (!sub) {
      sub = await reg.pushManager.subscribe({ userVisibleOnly: true, applicationServerKey: keyBytes(key) });
    }
    const json = sub.toJSON();
    await unwrap(
      api.POST("/api/v1/push/subscriptions", {
        body: {
          endpoint: sub.endpoint,
          keys: { p256dh: json.keys?.p256dh ?? "", auth: json.keys?.auth ?? "" },
          name: browserName(navigator.userAgent),
        },
      }),
    );
  };

  const toggle = (on: boolean) => {
    if (busy()) return;
    setBusy(true);
    void (async () => {
      try {
        if (on) await turnOn();
        else await turnOffPushHere();
        status.succeed(on ? t("notify.push_on_done") : t("notify.push_off_done"));
      } catch (e) {
        // The browser's push service can refuse too (a DOMException).
        status.fail(
          e instanceof Denied
            ? t("notify.denied")
            : e instanceof ApiError
              ? errorText(e)
              : t("notify.push_failed"),
        );
      } finally {
        setBusy(false);
        await reload();
      }
    })();
  };

  const test = async (d?: PushDevice) => {
    try {
      const report = await unwrap(api.POST("/api/v1/push/test", { body: d ? { id: d.id } : {} }));
      toast({
        title: t("notify.test_sent", { sent: report.sent, failed: report.failed }),
        ...(report.removed > 0 ? { body: t("notify.test_removed", { n: report.removed }) } : {}),
      });
    } catch (e) {
      toastError(e);
    }
    await qc.invalidateQueries({ queryKey: PUSH_KEY });
  };

  const remove = async (d: PushDevice) => {
    try {
      if (d.endpoint === local()?.endpoint) await turnOffPushHere();
      else await unwrap(api.DELETE("/api/v1/push/subscriptions/{id}", { params: { path: { id: d.id } } }));
    } catch (e) {
      toastError(e);
    }
    await reload();
  };

  return (
    <section class="settings-section" aria-labelledby="push-h">
      <h2 id="push-h">
        {t("notify.push")}
        <span class="count">{info.data?.devices.length ?? 0}</span>
      </h2>
      <p class="section-hint">{t("notify.push_hint")}</p>
      <Switch>
        <Match when={!pushSupported()}>
          <p class="notify-state">{t("notify.push_unsupported")}</p>
        </Match>
        <Match when={info.data && !info.data.public_key}>
          <p class="notify-state">{t("notify.push_off_server")}</p>
        </Match>
        <Match when={info.data}>
          <SwitchRow
            label={t("notify.push_here")}
            hint={t("notify.push_here_hint")}
            checked={here() !== undefined}
            onChange={toggle}
          />
        </Match>
      </Switch>
      <FormStatus ok={status.ok()} error={status.error()} />
      <Show when={(info.data?.devices.length ?? 0) > 0}>
        <ul class="device-list" data-testid="push-devices">
          <For each={info.data?.devices}>
            {(d) => <DeviceRow device={d} onRemove={(x) => void remove(x)} onTest={(x) => void test(x)} />}
          </For>
        </ul>
        <div class="form-actions notify-actions">
          <button type="button" class="cell" onClick={() => void test()}>
            <Icon name="bell" size={16} /> {t("notify.test")}
          </button>
        </div>
      </Show>
    </section>
  );
}

export default function Notifications() {
  onMount(() => {
    refreshPermission();
    // The browser's settings may change while the page is open.
    const again = () => refreshPermission();
    window.addEventListener("focus", again);
    onCleanup(() => window.removeEventListener("focus", again));
  });
  return (
    <div class="settings-grid">
      <Triggers />
      <Show
        when={!isDesktop()}
        fallback={
          <section class="settings-section">
            <p class="section-hint">{t("notify.desktop_hint")}</p>
            <div class="form-actions">
              <A href="/settings/desktop" class="cell">
                {t("desktop.tab")}
              </A>
            </div>
          </section>
        }
      >
        <section class="settings-section" aria-labelledby="permission-h">
          <h2 id="permission-h">{t("notify.permission")}</h2>
          <p class="section-hint">{t("notify.permission_hint")}</p>
          <PermissionState />
        </section>
        <Push />
      </Show>
    </div>
  );
}
