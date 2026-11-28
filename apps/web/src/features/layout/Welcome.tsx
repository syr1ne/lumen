// First-run hints for a new account (legacy about.rs:98-189, the welcome
// tour): where feeds come from (add, Discover, OPML, a few starter feeds),
// the keyboard, the look and when things count as read. Not a modal: it
// sits in the empty list until it is dismissed (a synced preference) or
// the library gets its first feed. Settings › About opens it again.

import { useNavigate } from "@solidjs/router";
import { useQueryClient } from "@tanstack/solid-query";
import { createSignal, For, type JSX } from "solid-js";
import { api, unwrap } from "../../api/client";
import { keys, rememberFeedTitle } from "../../api/queries";
import { Dialog } from "../../components/Dialog";
import { Icon, type IconName } from "../../components/Icon";
import { toast } from "../../components/Toasts";
import { type Key, t } from "../../i18n";
import {
  markReadOnOpen,
  markReadOnRender,
  markReadOnScroll,
  setMarkReadOnOpen,
  setMarkReadOnRender,
  setMarkReadOnScroll,
  setTheme,
  setWelcomeDone,
  type Theme,
  theme,
} from "../../lib/prefs";
import { displayKeys } from "../../lib/shortcuts";
import { setAddFeedOpen, setDiscover, setHelpOpen, setWelcomeOpen, welcomeOpen } from "./ui";

/** Public, general-interest feeds offered to start with (legacy about.rs:14-36). */
export const STARTER_FEEDS: readonly { name: string; url: string }[] = [
  { name: "Hacker News: front page", url: "https://hnrss.org/frontpage" },
  { name: "NASA Image of the Day", url: "https://www.nasa.gov/feeds/iotd-feed/" },
  { name: "BBC News: World", url: "https://feeds.bbci.co.uk/news/world/rss.xml" },
  { name: "Ars Technica", url: "https://feeds.arstechnica.com/arstechnica/index" },
  { name: "The Verge", url: "https://www.theverge.com/rss/index.xml" },
  { name: "xkcd", url: "https://xkcd.com/atom.xml" },
  { name: "Smashing Magazine", url: "https://www.smashingmagazine.com/feed/" },
  { name: "Rust Blog", url: "https://blog.rust-lang.org/feed.xml" },
];

export type ReadStyle = "open" | "scroll" | "screen";

const STYLE_LABELS: Record<ReadStyle, Key> = {
  open: "welcome.read_open",
  scroll: "welcome.read_scroll",
  screen: "welcome.read_screen",
};
const THEME_LABELS: Record<Theme, Key> = {
  light: "settings.theme_light",
  dark: "settings.theme_dark",
  system: "settings.theme_system",
};

/** The mark-read preferences for each reading style (legacy about.rs:128-134). */
export function readStylePrefs(style: ReadStyle): { open: boolean; scroll: boolean; render: boolean } {
  return { open: true, scroll: style !== "open", render: style === "screen" };
}

/** The style the current preferences match, if any. */
export function currentReadStyle(open: boolean, scroll: boolean, render: boolean): ReadStyle | undefined {
  if (!open) return undefined;
  if (!scroll) return render ? undefined : "open";
  return render ? "screen" : "scroll";
}

function Step(props: { icon: IconName; title: string; hint: string; onClick: () => void }) {
  return (
    <button type="button" class="cell welcome-step" onClick={() => props.onClick()}>
      <Icon name={props.icon} size={18} />
      <span class="welcome-step-text">
        <strong>{props.title}</strong>
        <span class="muted">{props.hint}</span>
      </span>
    </button>
  );
}

function Section(props: { title: string; children: JSX.Element }) {
  return (
    <section class="welcome-section">
      <h3 class="label">{props.title}</h3>
      {props.children}
    </section>
  );
}

/** The hints themselves. `onDone` closes them for good. */
function WelcomeHints(props: { onDone: () => void }) {
  const qc = useQueryClient();
  const navigate = useNavigate();
  const [picked, setPicked] = createSignal<ReadonlySet<string>>(new Set());
  const [busy, setBusy] = createSignal(false);
  const toggle = (url: string, on: boolean) => {
    const next = new Set(picked());
    if (on) next.add(url);
    else next.delete(url);
    setPicked(next);
  };
  // One at a time: a handful of feeds, and each queues its first fetch.
  const follow = async () => {
    if (busy()) return;
    setBusy(true);
    let ok = 0;
    for (const feed of STARTER_FEEDS.filter((f) => picked().has(f.url))) {
      try {
        const sub = await unwrap(api.POST("/api/v1/subscriptions", { body: { url: feed.url } }));
        rememberFeedTitle(sub.feed_id, feed.name);
        ok++;
      } catch {
        // Counted below; one failing site doesn't stop the others.
      }
    }
    setBusy(false);
    await qc.invalidateQueries({ queryKey: keys.library });
    const failed = picked().size - ok;
    toast({
      title: t("welcome.followed", { n: ok }),
      body: failed > 0 ? t("welcome.follow_failed", { n: failed }) : undefined,
    });
    if (ok > 0) props.onDone();
  };
  const style = () => currentReadStyle(markReadOnOpen(), markReadOnScroll(), markReadOnRender());
  const setStyle = (s: ReadStyle) => {
    const p = readStylePrefs(s);
    setMarkReadOnOpen(p.open);
    setMarkReadOnScroll(p.scroll);
    setMarkReadOnRender(p.render);
  };
  return (
    <div class="welcome stack">
      <p class="muted">{t("welcome.body", { palette: displayKeys("mod+k") })}</p>
      <div class="welcome-steps">
        <Step
          icon="plus"
          title={t("feed.add")}
          hint={t("welcome.add_hint")}
          onClick={() => {
            setWelcomeOpen(false);
            setAddFeedOpen(true);
          }}
        />
        <Step
          icon="search"
          title={t("discover.title")}
          hint={t("welcome.discover_hint")}
          onClick={() => {
            setWelcomeOpen(false);
            setDiscover({ tab: "rsshub" });
          }}
        />
        <Step
          icon="download"
          title={t("settings.opml_import")}
          hint={t("welcome.opml_hint")}
          onClick={() => {
            setWelcomeOpen(false);
            navigate("/settings/library");
          }}
        />
        <Step
          icon="keyboard"
          title={t("shortcuts.title")}
          hint={t("welcome.keys_hint", { key: "?" })}
          onClick={() => {
            setWelcomeOpen(false);
            setHelpOpen(true);
          }}
        />
      </div>
      <Section title={t("welcome.starter")}>
        <div class="welcome-starters">
          <For each={STARTER_FEEDS}>
            {(feed) => (
              <label class="check">
                <input
                  type="checkbox"
                  checked={picked().has(feed.url)}
                  onChange={(e) => toggle(feed.url, e.currentTarget.checked)}
                />
                {feed.name}
              </label>
            )}
          </For>
        </div>
        <div class="row">
          <button
            type="button"
            class="button primary"
            disabled={picked().size === 0 || busy()}
            onClick={() => void follow()}
          >
            {busy() ? t("status.loading") : t("welcome.follow", { n: picked().size })}
          </button>
        </div>
      </Section>
      <Section title={t("welcome.look")}>
        <div class="cells welcome-choices">
          <For each={["light", "dark", "system"] as const}>
            {(choice) => (
              <button
                type="button"
                class="cell"
                aria-pressed={theme() === choice}
                onClick={() => setTheme(choice)}
              >
                <Icon name={choice === "light" ? "sun" : choice === "dark" ? "moon" : "monitor"} size={16} />
                {t(THEME_LABELS[choice])}
              </button>
            )}
          </For>
        </div>
      </Section>
      <Section title={t("welcome.read_style")}>
        <div class="cells welcome-choices vertical">
          <For each={["open", "scroll", "screen"] as const}>
            {(choice) => (
              <button
                type="button"
                class="cell"
                aria-pressed={style() === choice}
                onClick={() => setStyle(choice)}
              >
                {t(STYLE_LABELS[choice])}
              </button>
            )}
          </For>
        </div>
        <p class="muted small">{t("welcome.read_later_hint")}</p>
      </Section>
      <div class="row welcome-done">
        <button type="button" class="button" onClick={() => props.onDone()}>
          {t("welcome.done")}
        </button>
      </div>
    </div>
  );
}

/** In the empty list of a new account. */
export function WelcomePanel(props: { ref?: (el: HTMLElement) => void }) {
  return (
    <section ref={(el) => props.ref?.(el)} class="welcome-panel" aria-labelledby="welcome-title">
      <h2 id="welcome-title">{t("welcome.title")}</h2>
      <WelcomeHints onDone={() => setWelcomeDone(true)} />
    </section>
  );
}

/** Opened again from Settings › About. */
export function WelcomeDialog() {
  const close = () => {
    setWelcomeOpen(false);
    setWelcomeDone(true);
  };
  return (
    <Dialog open={welcomeOpen()} onClose={close} title={t("welcome.title")} class="welcome-dialog">
      <WelcomeHints onDone={close} />
    </Dialog>
  );
}
