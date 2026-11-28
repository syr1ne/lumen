// Settings: one tab per area; each tab lives in its own file here.

import { A, useParams } from "@solidjs/router";
import { createComputed, For, lazy, Match, on, Switch } from "solid-js";
import { isDesktop } from "../../api/transport";
import { Icon } from "../../components/Icon";
import { MenuHost } from "../../components/Menu";
import { type Key, t } from "../../i18n";
import { WAVES } from "../../lib/boxyWave";
import { swapWave } from "../../lib/boxyWave/solid";
import { useUser } from "../auth/AuthGate";
import { Account } from "./Account";
import { Appearance } from "./Appearance";
import { DesktopSettings } from "./DesktopSettings";
import { Devices } from "./Devices";
import { LibrarySettings } from "./LibrarySettings";

const Shortcuts = lazy(() => import("./Shortcuts"));
// The rule editor and its import/export: only opened to change rules.
const RulesSettings = lazy(() => import("../rules/RulesSettings"));
// Admin pages: only admins open them, and rarely.
const ServerAdmin = lazy(() => import("./ServerAdmin"));
const Users = lazy(() => import("./Users"));
const About = lazy(() => import("./About"));
// Notification permission, push and its devices: rarely opened.
const Notifications = lazy(() => import("./Notifications"));

export const TABS: { id: string; label: Key; admin?: boolean; desktop?: boolean }[] = [
  { id: "account", label: "settings.account" },
  { id: "devices", label: "settings.devices" },
  { id: "appearance", label: "settings.appearance" },
  { id: "library", label: "settings.library" },
  { id: "rules", label: "rules.title" },
  { id: "notifications", label: "notify.title" },
  { id: "shortcuts", label: "shortcuts.title" },
  { id: "desktop", label: "desktop.tab", desktop: true },
  { id: "users", label: "users.title", admin: true },
  { id: "server", label: "settings.server", admin: true },
  { id: "about", label: "about.title" },
];

export function SettingsPage() {
  const params = useParams<{ tab?: string }>();
  const user = useUser();
  const tab = () => params.tab ?? "account";
  let main: HTMLElement | undefined;
  // Another section: the old one leaves as ash while the new one settles in
  // (once a lazily loaded one has arrived). Before the page changes.
  createComputed(
    on(
      tab,
      () => swapWave(main, "settings", WAVES.quick, { ready: () => (main?.childElementCount ?? 0) > 0 }),
      {
        defer: true,
      },
    ),
  );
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
      <main class="settings-main" ref={main}>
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
          <Match when={tab() === "notifications"}>
            <Notifications />
          </Match>
          <Match when={tab() === "shortcuts"}>
            <Shortcuts />
          </Match>
          <Match when={tab() === "desktop" && isDesktop()}>
            <DesktopSettings />
          </Match>
          <Match when={tab() === "users" && user().is_admin}>
            <Users />
          </Match>
          <Match when={tab() === "server" && user().is_admin}>
            <ServerAdmin />
          </Match>
          <Match when={tab() === "about"}>
            <About />
          </Match>
        </Switch>
      </main>
      {/* Menus on this page (the user list); the reader mounts its own. */}
      <MenuHost />
    </div>
  );
}
