// Settings: one tab per area; each tab lives in its own file here. A search
// above them finds a section on any tab by its heading or the settings in
// it (search.ts), and opens it.
//
// Phones: no controls at the top. /settings is a list of the sections, one
// opens full width, and a bar in the thumb corner (the sidebar's side) holds
// Back and the search, whose field opens above the bar.

import { A, useLocation, useNavigate, useParams } from "@solidjs/router";
import {
  createComputed,
  createEffect,
  createMemo,
  createSignal,
  For,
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
import { lazyPart } from "../../lib/lazyPart";
import { isPhone, reduceMotion, sidebarSide } from "../../lib/prefs";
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

const Shortcuts = lazyPart(() => import("./Shortcuts"));
// The rule editor and its import/export: only opened to change rules.
const RulesSettings = lazyPart(() => import("../rules/RulesSettings"));
// Admin pages: only admins open them, and rarely.
const ServerAdmin = lazyPart(() => import("./ServerAdmin"));
const Users = lazyPart(() => import("./Users"));
const About = lazyPart(() => import("./About"));
// Notification permission, push and its devices: rarely opened.
const Notifications = lazyPart(() => import("./Notifications"));

/** Moved here from the list of sections, so Back returns to it in history. */
type FromList = { fromList?: boolean } | null | undefined;

/**
 * While a phone's on-screen keyboard is up: the part of the page it leaves
 * visible (iOS keeps the layout viewport and slides the page under the
 * keyboard), so the page can shrink to it and keep the search field and its
 * bar in view. Undefined otherwise (or when zoomed in).
 */
function keyboardViewport(): () => { top: number; height: number } | undefined {
  const [box, setBox] = createSignal<{ top: number; height: number }>();
  const vv = typeof window === "undefined" ? undefined : window.visualViewport;
  if (!vv) return box;
  const update = () => {
    const covered = window.innerHeight - vv.height;
    setBox(
      isPhone() && Math.abs(vv.scale - 1) < 0.01 && covered > 120
        ? { top: Math.round(vv.offsetTop), height: Math.round(vv.height) }
        : undefined,
    );
  };
  vv.addEventListener("resize", update);
  vv.addEventListener("scroll", update);
  onCleanup(() => {
    vv.removeEventListener("resize", update);
    vv.removeEventListener("scroll", update);
  });
  return box;
}

export function SettingsPage() {
  const params = useParams<{ tab?: string }>();
  const user = useUser();
  const navigate = useNavigate();
  const location = useLocation<FromList>();
  const tab = () => params.tab ?? "account";
  const tabs = () => TABS.filter((x) => (!x.admin || user().is_admin) && (!x.desktop || isDesktop()));
  /** A phone at /settings: the list of sections instead of one. */
  const listing = () => isPhone() && !params.tab;
  /** The section on screen (none while a phone lists them). */
  const section = () => (listing() ? undefined : tab());
  /** A phone's search field (above its bottom bar) is open. */
  const [searchOpen, setSearchOpen] = createSignal(false);
  const keyboard = keyboardViewport();
  let content: HTMLDivElement | undefined;
  let input: HTMLInputElement | undefined;
  let nav: HTMLElement | undefined;
  let main: HTMLElement | undefined;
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
  // (Not to or from a phone's list: there is no old or new section then.)
  createComputed(
    on(
      section,
      (now, before) =>
        now &&
        before &&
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
    if (isPhone()) {
      // Down goes the keyboard, and the field with it.
      input?.blur();
      setSearchOpen(false);
      // From the list: Back returns to it. From a section: this one takes its
      // place, so Back still goes where that one's would have.
      if (listing()) navigate(`/settings/${hit.tab}`, { state: { fromList: true } });
      else if (hit.tab !== tab())
        navigate(`/settings/${hit.tab}`, { replace: true, state: location.state ?? undefined });
    } else if (hit.tab !== tab()) navigate(`/settings/${hit.tab}`);
  };
  /** A phone's bar: opens the search field (and the keyboard), or closes it. */
  const toggleSearch = () => {
    if (searchOpen()) {
      setQuery("");
      setSearchOpen(false);
      return;
    }
    setSearchOpen(true);
    // In the tap itself, or iOS won't bring up the keyboard.
    input?.focus();
  };
  /** A phone's Back from a section: to the list it came from, or up to it. */
  const backToList = () => {
    setQuery("");
    setSearchOpen(false);
    if (location.state?.fromList) history.back();
    else navigate("/settings", { replace: true });
  };
  // A phone shows one thing at a time (the list or a section): each opens
  // at its top, not where the last one was scrolled to.
  createEffect(
    on(
      section,
      () => {
        if (isPhone() && main) main.scrollTop = 0;
      },
      { defer: true },
    ),
  );
  // Wider than a phone (turned sideways): no bottom bar, the field is on top.
  createEffect(on(isPhone, (phone) => phone || setSearchOpen(false), { defer: true }));
  // Scroll to the section once its tab (maybe loaded lazily) shows it, mark
  // it for a moment and move the focus to its heading.
  createEffect(
    on([target, section], ([title]) => {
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
    if (isPhone()) setSearchOpen(true);
    input?.focus();
  };
  document.addEventListener("keydown", onKey);
  onCleanup(() => document.removeEventListener("keydown", onKey));
  const searchBox = () => (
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
          } else if (e.key === "Escape" && searchOpen()) {
            e.preventDefault();
            setSearchOpen(false);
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
  );
  const sectionLabel = () => {
    const id = section();
    const x = id ? tabs().find((x) => x.id === id) : undefined;
    return x ? t(x.label) : t("nav.settings");
  };
  return (
    <div
      class="settings-page"
      data-side={sidebarSide()}
      data-keyboard={keyboard() ? "" : undefined}
      style={
        keyboard()
          ? { "--vv-top": `${keyboard()?.top}px`, "--vv-height": `${keyboard()?.height}px` }
          : undefined
      }
    >
      <Show when={!isPhone()}>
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
      </Show>
      <main ref={main} class="settings-main" classList={{ searching: searching() }}>
        <Show when={!isPhone()}>{searchBox()}</Show>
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
        <Show when={listing() && !searching()}>
          <ul class="settings-index" aria-label={t("nav.settings")}>
            <For each={tabs()}>
              {(x) => (
                <li>
                  <A href={`/settings/${x.id}`} state={{ fromList: true }} class="settings-index-row">
                    <Icon name={x.icon} size={20} />
                    <span class="nav-label">{t(x.label)}</span>
                    <Icon name="chevron" size={16} />
                  </A>
                </li>
              )}
            </For>
          </ul>
        </Show>
        {/* The tab stays mounted while searching, so a result on it opens at once. */}
        <div class="settings-content" ref={content} hidden={searching() || listing()}>
          <Switch>
            <Match when={section() === "account"}>
              <Account />
            </Match>
            <Match when={section() === "devices"}>
              <Devices />
            </Match>
            <Match when={section() === "appearance"}>
              <Appearance />
            </Match>
            <Match when={section() === "library"}>
              <LibrarySettings />
            </Match>
            <Match when={section() === "rules"}>
              <RulesSettings />
            </Match>
            <Match when={section() === "notifications"}>
              <Notifications />
            </Match>
            <Match when={section() === "shortcuts"}>
              <Shortcuts />
            </Match>
            <Match when={section() === "desktop" && isDesktop()}>
              <DesktopSettings />
            </Match>
            <Match when={section() === "users" && user().is_admin}>
              <Users />
            </Match>
            <Match when={section() === "server" && user().is_admin}>
              <ServerAdmin />
            </Match>
            <Match when={section() === "about"}>
              <About />
            </Match>
          </Switch>
        </div>
      </main>
      {/* Phones: the search field and the bar, in the thumb corner. */}
      <Show when={isPhone()}>
        <div class="settings-dock">
          <Show when={searchOpen()}>{searchBox()}</Show>
          <nav class="settings-bar" aria-label={t("nav.settings")}>
            <Show
              when={listing()}
              fallback={
                <button
                  type="button"
                  class="cell"
                  aria-label={t("settings.back_to_all")}
                  onClick={backToList}
                >
                  <Icon name="back" size={18} />
                  <span aria-hidden="true">{t("action.back")}</span>
                </button>
              }
            >
              <A href="/" end class="cell" aria-label={t("settings.back")}>
                <Icon name="back" size={18} />
                <span aria-hidden="true">{t("action.back")}</span>
              </A>
            </Show>
            <button
              type="button"
              class="cell"
              aria-pressed={searchOpen()}
              aria-label={searchOpen() ? t("action.close") : t("settings.search")}
              onClick={toggleSearch}
            >
              <Icon name={searchOpen() ? "x" : "search"} size={18} />
              <span aria-hidden="true">{searchOpen() ? t("action.close") : t("layout.search")}</span>
            </button>
            <h1 class="settings-bar-title">{sectionLabel()}</h1>
          </nav>
        </div>
      </Show>
      {/* Menus on this page (the user list); the reader mounts its own. */}
      <MenuHost />
    </div>
  );
}
