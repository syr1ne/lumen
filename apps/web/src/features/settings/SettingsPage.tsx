// Settings: one tab per area; each tab lives in its own file here. A search
// above them finds a section on any tab by its heading or the settings in
// it (search.ts), and opens it.

import { A, useNavigate, useParams } from "@solidjs/router";
import {
  createComputed,
  createEffect,
  createMemo,
  createSignal,
  For,
  lazy,
  Match,
  on,
  onCleanup,
  Show,
  Switch,
} from "solid-js";
import { isDesktop } from "../../api/transport";
import { Icon } from "../../components/Icon";
import { MenuHost } from "../../components/Menu";
import { t } from "../../i18n";
import { WAVES } from "../../lib/boxyWave";
import { swapWave } from "../../lib/boxyWave/solid";
import { reduceMotion } from "../../lib/prefs";
import { useUser } from "../auth/AuthGate";
import { Account } from "./Account";
import { Appearance } from "./Appearance";
import { DesktopSettings } from "./DesktopSettings";
import { Devices } from "./Devices";
import { LibrarySettings } from "./LibrarySettings";
import { type SettingsHit, searchSettings } from "./search";
import { TABS } from "./tabs";

/** Whether a key press is typing (so `/` doesn't jump to the search). */
const typing = (el: EventTarget | null) =>
  el instanceof HTMLElement && (el.isContentEditable || /^(INPUT|TEXTAREA|SELECT)$/.test(el.tagName));

const Shortcuts = lazy(() => import("./Shortcuts"));
// The rule editor and its import/export: only opened to change rules.
const RulesSettings = lazy(() => import("../rules/RulesSettings"));
// Admin pages: only admins open them, and rarely.
const ServerAdmin = lazy(() => import("./ServerAdmin"));
const Users = lazy(() => import("./Users"));
const About = lazy(() => import("./About"));
// Notification permission, push and its devices: rarely opened.
const Notifications = lazy(() => import("./Notifications"));

export function SettingsPage() {
  const params = useParams<{ tab?: string }>();
  const user = useUser();
  const navigate = useNavigate();
  const tab = () => params.tab ?? "account";
  const tabs = () => TABS.filter((x) => (!x.admin || user().is_admin) && (!x.desktop || isDesktop()));
  let content: HTMLDivElement | undefined;
  let input: HTMLInputElement | undefined;
  let nav: HTMLElement | undefined;
  // On phones the tabs are one row that scrolls sideways: bring the open one
  // into view (centred), so a tab opened from a link or a search isn't off
  // the edge. The row doesn't scroll on wider screens, so this does nothing.
  createEffect(
    on(tab, (id) => {
      // By its address: the router marks the Back link (to "/") active too.
      const item = nav?.querySelector<HTMLElement>(`a[href="/settings/${id}"]`);
      if (!nav || !item || nav.scrollWidth <= nav.clientWidth) return;
      const box = nav.getBoundingClientRect();
      const at = item.getBoundingClientRect();
      nav.scrollLeft += at.left - box.left - (box.width - at.width) / 2;
    }),
  );
  // Another section: the old one leaves as ash while the new one settles in
  // (once a lazily loaded one has arrived). Before the page changes.
  createComputed(
    on(
      tab,
      () =>
        swapWave(content, "settings", WAVES.quick, { ready: () => (content?.childElementCount ?? 0) > 0 }),
      {
        defer: true,
      },
    ),
  );

  const [query, setQuery] = createSignal("");
  const searching = () => query().trim() !== "";
  const hits = createMemo(() =>
    searchSettings(
      query(),
      t,
      tabs().map((x) => x.id),
    ),
  );
  /** The heading of the section a result opens, until it is on screen. */
  const [target, setTarget] = createSignal<string>();
  const open = (hit: SettingsHit | undefined) => {
    if (!hit) return;
    setQuery("");
    setTarget(hit.title);
    if (hit.tab !== tab()) navigate(`/settings/${hit.tab}`);
  };
  // Scroll to the section once its tab (maybe loaded lazily) shows it, mark
  // it for a moment and move the focus to its heading.
  createEffect(
    on([target, tab], ([title]) => {
      if (!title) return;
      const started = performance.now();
      let frame = 0;
      const find = () => {
        const heading = [...(content?.querySelectorAll<HTMLElement>(".settings-section h2") ?? [])].find(
          (h) => h.textContent?.trim().startsWith(title),
        );
        const section = heading?.closest<HTMLElement>(".settings-section");
        if (heading && section) {
          setTarget(undefined);
          const smooth = !reduceMotion() && !matchMedia("(prefers-reduced-motion: reduce)").matches;
          section.scrollIntoView({ block: "start", behavior: smooth ? "smooth" : "auto" });
          heading.tabIndex = -1;
          heading.focus({ preventScroll: true });
          section.classList.add("found");
          setTimeout(() => section.classList.remove("found"), 1600);
          return;
        }
        if (performance.now() - started < 3000) frame = requestAnimationFrame(find);
        else setTarget(undefined);
      };
      frame = requestAnimationFrame(find);
      onCleanup(() => cancelAnimationFrame(frame));
    }),
  );
  // `/` searches, as it does in the reader.
  const onKey = (e: KeyboardEvent) => {
    if (e.key !== "/" || e.metaKey || e.ctrlKey || e.altKey || typing(e.target)) return;
    e.preventDefault();
    input?.focus();
  };
  document.addEventListener("keydown", onKey);
  onCleanup(() => document.removeEventListener("keydown", onKey));
  return (
    <div class="settings-page">
      <nav ref={nav} class="settings-nav" aria-label={t("nav.settings")}>
        <A href="/" class="nav-item">
          <Icon name="back" />
          <span class="nav-label">{t("settings.back")}</span>
        </A>
        <For each={tabs()}>
          {(x) => (
            <A href={`/settings/${x.id}`} class="nav-item" classList={{ active: tab() === x.id }}>
              <span class="nav-label">{t(x.label)}</span>
            </A>
          )}
        </For>
      </nav>
      <main class="settings-main">
        <search class="settings-search">
          <Icon name="search" size={16} />
          <input
            ref={input}
            type="search"
            value={query()}
            placeholder={t("settings.search")}
            aria-label={t("settings.search")}
            autocomplete="off"
            onInput={(e) => setQuery(e.currentTarget.value)}
            onKeyDown={(e) => {
              if (e.key === "Escape" && query()) {
                e.preventDefault();
                setQuery("");
              } else if (e.key === "Enter") {
                e.preventDefault();
                open(hits()[0]);
              }
            }}
          />
          <Show when={query()}>
            <button
              type="button"
              class="search-clear"
              aria-label={t("settings.search_clear")}
              title={t("settings.search_clear")}
              onClick={() => {
                setQuery("");
                input?.focus();
              }}
            >
              <Icon name="x" size={14} />
            </button>
          </Show>
        </search>
        <Show when={searching()}>
          <Show
            when={hits().length > 0}
            fallback={<p class="settings-empty">{t("settings.search_none", { q: query().trim() })}</p>}
          >
            <ul class="settings-results" aria-label={t("settings.search_results")}>
              <For each={hits()}>
                {(hit) => (
                  <li>
                    <button type="button" onClick={() => open(hit)}>
                      <span class="result-where">{hit.tabLabel}</span>
                      <span class="result-title">{hit.title}</span>
                      <Show when={hit.match}>
                        <span class="result-match">{hit.match}</span>
                      </Show>
                    </button>
                  </li>
                )}
              </For>
            </ul>
          </Show>
        </Show>
        {/* The tab stays mounted while searching, so a result on it opens at once. */}
        <div class="settings-content" ref={content} hidden={searching()}>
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
        </div>
      </main>
      {/* Menus on this page (the user list); the reader mounts its own. */}
      <MenuHost />
    </div>
  );
}
