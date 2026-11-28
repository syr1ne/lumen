import { createQuery, useQueryClient } from "@tanstack/solid-query";
import { createEffect, createMemo, createSignal, For, type JSX, Match, on, Show, Switch } from "solid-js";
import { api, unwrap } from "../../api/client";
import { fetchEntry, keys, setEntryState, toggleEntryFlag } from "../../api/queries";
import { FormStatus } from "../../components/FormStatus";
import { Icon, type IconName } from "../../components/Icon";
import { openMenu } from "../../components/Menu";
import { ScrollHint, scrollHints } from "../../components/ScrollHints";
import { Spinner } from "../../components/Spinner";
import { toast, toastError } from "../../components/Toasts";
import { t } from "../../i18n";
import { boxyWave, isWaving, WAVES, waveEnabled, waveTrigger } from "../../lib/boxyWave";
import { createPresence } from "../../lib/boxyWave/solid";
import { errorText } from "../../lib/errors";
import { safeUrl, textParagraph } from "../../lib/html";
import { autoHideToolbar, inlineStyles, markReadOnOpen } from "../../lib/prefs";
import { provideCommand } from "../commands/handlers";
import { AskAi } from "../layout/Chrome";
import type { ReaderState } from "../layout/state";
import { prepareHtml } from "../media/article";
import { takeOpenMode, WebsiteNotice } from "../rules/openMode";
import { Article } from "./Article";
import { copyMenu, openGallery, printArticle, shareEntry } from "./actions";
import { type Heading, TOC_MIN } from "./extras";
// In the main bundle: a lazy load would drop the first keys typed after ⌘F.
import FindBar from "./FindBar";
import { guardLink } from "./links";
import { READER_TOOLS, shownTools } from "./tools";

const WIDE = new Set(READER_TOOLS.filter((x) => x.wide).map((x) => x.id));

/** An icon cell of the toolbar. */
function ToolButton(props: {
  label: string;
  icon: IconName;
  onClick: (e: MouseEvent & { currentTarget: HTMLButtonElement }) => void;
  pressed?: boolean | undefined;
  filled?: boolean | undefined;
  disabled?: boolean | undefined;
  /** "menu" when it opens one. */
  popup?: "menu" | undefined;
}): JSX.Element {
  return (
    <button
      type="button"
      class="icon-button"
      aria-pressed={props.pressed}
      aria-haspopup={props.popup}
      aria-label={props.label}
      title={props.label}
      disabled={props.disabled}
      onClick={(e) => props.onClick(e)}
    >
      <Icon name={props.icon} filled={props.filled ?? false} />
    </button>
  );
}

export function Reader(props: { state: ReaderState; step: (delta: number) => void }) {
  const qc = useQueryClient();
  const query = createQuery(() => ({
    queryKey: keys.entry(props.state.selectedId() ?? 0),
    queryFn: () => fetchEntry(props.state.selectedId() ?? 0),
    enabled: props.state.selectedId() !== undefined,
  }));
  const [scroller, setScroller] = createSignal<HTMLDivElement>();
  const [article, setArticle] = createSignal<HTMLElement>();
  const [body, setBody] = createSignal<HTMLDivElement>();
  const [headings, setHeadings] = createSignal<Heading[]>([]);
  const [tocOpen, setTocOpen] = createSignal(false);
  const [findOpen, setFindOpen] = createSignal(false);
  const [findFocus, setFindFocus] = createSignal(0);
  const [barHidden, setBarHidden] = createSignal(false);
  // The find bar pushes the article down: it stays in place until its ash is gone.
  const findBar = createPresence(() => findOpen() && !!query.data, "find-bar", WAVES.quickSmall);
  const leadTools = createMemo(() => shownTools().filter((id) => WIDE.has(id)));
  const iconTools = createMemo(() => shownTools().filter((id) => !WIDE.has(id)));
  // Full text: shown instead of the feed's text once fetched; per opening.
  const [showFull, setShowFull] = createSignal(false);
  const [fullBusy, setFullBusy] = createSignal(false);
  const [fullError, setFullError] = createSignal<string>();
  createEffect(
    on(
      () => props.state.selectedId(),
      () => {
        setShowFull(false);
        setFullError(undefined);
        setTocOpen(false);
        setBarHidden(false);
      },
    ),
  );
  // The article's HTML as a string, so the body is only replaced when the
  // text itself changes (not when the entry is starred or refetched):
  // embedded videos keep playing and selections survive.
  const html = createMemo(() => {
    const e = query.data;
    if (!e) return "";
    return prepareHtml(
      (showFull() ? e.content_full : null) ?? e.content_html ?? (e.summary ? textParagraph(e.summary) : ""),
      { inlineStyles: inlineStyles() },
    );
  });
  const loadFull = async (id: number) => {
    if (query.data?.content_full) {
      setShowFull(true);
      return;
    }
    setFullBusy(true);
    setFullError(undefined);
    try {
      const entry = await unwrap(api.POST("/api/v1/entries/{id}/fulltext", { params: { path: { id } } }));
      qc.setQueryData(keys.entry(id), entry);
      setShowFull(true);
    } catch (err) {
      setFullError(t("reader.full_text_failed", { detail: errorText(err) }));
    } finally {
      setFullBusy(false);
    }
  };
  const toggleFull = () => {
    const e = query.data;
    if (!e?.url || fullBusy()) return;
    if (showFull()) setShowFull(false);
    else void loadFull(e.id);
  };

  /** The open entry, or a note that there is none. */
  const needOpen = () => {
    const e = query.data;
    if (!e) toast({ title: t("command.select_entry_first") });
    return e;
  };
  const openFind = () => {
    if (!needOpen()) return;
    if (findOpen()) setFindFocus((n) => n + 1);
    else setFindOpen(true);
  };
  const toggleToc = () => {
    if (!needOpen()) return;
    if (headings().length < TOC_MIN) {
      toast({ title: t("reader.no_contents") });
      return;
    }
    const next = !tocOpen();
    setTocOpen(next);
    if (next) article()?.querySelector(".toc")?.scrollIntoView({ block: "nearest" });
  };
  const gallery = () => {
    const e = needOpen();
    if (e) openGallery(body(), e);
  };
  const print = () => {
    if (needOpen()) printArticle(article());
  };

  // Keys and palette commands that need the article on screen.
  provideCommand("entry.full_text", toggleFull);
  provideCommand("reader.find", openFind);
  provideCommand("entry.toc", toggleToc);
  provideCommand("entry.gallery", gallery);
  provideCommand("entry.print", print);

  // A rule can ask to open an entry in full text or on its website.
  const [website, setWebsite] = createSignal(false);
  // The open entry's id: effects keyed on it run once per opening, not on
  // every refetch of the entry (which made a scrolled article jump to the top
  // and undid "mark as unread").
  const openId = createMemo(() => query.data?.id);
  createEffect(
    on(openId, () => {
      setWebsite(false);
      const entry = query.data;
      if (!entry) return;
      const mode = takeOpenMode(entry);
      if (mode === "full_text") void loadFull(entry.id);
      else if (mode === "website") setWebsite(true);
    }),
  );

  // Opening an unread entry marks it read (a setting), once per opening.
  createEffect(
    on(openId, (id) => {
      scroller()?.scrollTo({ top: 0 });
      const entry = query.data;
      if (id !== undefined && entry && !entry.read_at && markReadOnOpen()) {
        void setEntryState(qc, [id], { read: true }).catch(() => {});
      }
    }),
  );

  // An opened article comes in with the pixel dissolve (lib/boxyWave). Any
  // scroll, key or tap shows it at once: reading comes first. Articles
  // opened in quick succession (j j j) show at once.
  createEffect(
    on(openId, (id) => {
      if (id === undefined || !waveEnabled()) return;
      // After this update's other effects, so the body and the scroll position are in place.
      queueMicrotask(() => {
        const el = article();
        if (!el?.isConnected || openId() !== id) return;
        const run = waveTrigger("article");
        // The narrow layout's pane switch already brings the whole reader in.
        if (!run.animate || isWaving(el)) return;
        const stop = new AbortController();
        run.signal.addEventListener("abort", () => stop.abort(), { once: true });
        for (const type of ["wheel", "touchstart", "pointerdown", "keydown"])
          addEventListener(type, () => stop.abort(), { capture: true, passive: true, signal: stop.signal });
        // Its own rise (from transparent) would hide it from the capture and move it under the blocks.
        const inner = el.querySelector<HTMLElement>(":scope > .article");
        inner?.classList.add("waving");
        void boxyWave(el, "appear", { ...WAVES.article, signal: stop.signal }).finally(() => {
          stop.abort();
          inner?.classList.remove("waving");
        });
      });
    }),
  );

  // Auto-hide (a setting): the toolbar slides away while scrolling down.
  let lastTop = 0;
  const onScroll = (e: Event) => {
    const top = (e.currentTarget as HTMLElement).scrollTop;
    if (!autoHideToolbar() || findOpen()) {
      if (barHidden()) setBarHidden(false);
      lastTop = top;
      return;
    }
    if (Math.abs(top - lastTop) > 8) {
      setBarHidden(top > lastTop && top > 80);
      lastTop = top;
    }
  };

  return (
    <section class="reader" aria-label={t("reader.label")} data-bar-hidden={barHidden() ? "" : undefined}>
      <Show
        when={props.state.selectedId() !== undefined}
        fallback={
          <div class="pane-center muted">
            <p>{t("reader.nothing_open")}</p>
          </div>
        }
      >
        <header class="pane-head reader-tools" ref={scrollHints}>
          <ScrollHint side="start" />
          <button
            type="button"
            class="icon-button only-narrow-reader"
            aria-label={t("action.back")}
            onClick={() => props.state.close()}
          >
            <Icon name="back" />
          </button>
          <Show when={leadTools().length > 0}>
            <div class="tool-group lead not-narrow">
              <For each={leadTools()}>
                {(id) => (
                  <Switch>
                    <Match when={id === "ai"}>
                      <AskAi />
                    </Match>
                    <Match when={id === "full_text" && query.data?.url}>
                      <button
                        type="button"
                        class="cell"
                        aria-pressed={showFull()}
                        aria-busy={fullBusy()}
                        disabled={fullBusy()}
                        onClick={toggleFull}
                      >
                        <Show when={fullBusy()} fallback={<Icon name="text" size={16} />}>
                          <Spinner label={t("status.loading")} />
                        </Show>
                        {showFull() ? t("reader.show_feed_text") : t("reader.show_full_text")}
                      </button>
                    </Match>
                  </Switch>
                )}
              </For>
            </div>
          </Show>
          <Show when={query.data}>
            {(e) => (
              <div class="tool-group">
                <For each={iconTools()}>
                  {(id) => (
                    <Switch>
                      <Match when={id === "prev"}>
                        <ToolButton
                          label={t("reader.prev_entry")}
                          icon="back"
                          onClick={() => props.step(-1)}
                        />
                      </Match>
                      <Match when={id === "next"}>
                        <ToolButton
                          label={t("reader.next_entry")}
                          icon="chevron"
                          onClick={() => props.step(1)}
                        />
                      </Match>
                      <Match when={id === "read"}>
                        <ToolButton
                          label={e().read_at ? t("entry.mark_unread") : t("entry.mark_read")}
                          icon={e().read_at ? "circle" : "check"}
                          pressed={!!e().read_at}
                          onClick={() => void toggleEntryFlag(qc, e(), "read").catch(toastError)}
                        />
                      </Match>
                      <Match when={id === "star"}>
                        <ToolButton
                          label={e().starred_at ? t("entry.unstar") : t("entry.star")}
                          icon="star"
                          filled={!!e().starred_at}
                          pressed={!!e().starred_at}
                          onClick={() => void toggleEntryFlag(qc, e(), "starred").catch(toastError)}
                        />
                      </Match>
                      <Match when={id === "later"}>
                        <ToolButton
                          label={e().read_later_at ? t("entry.remove_later") : t("entry.read_later")}
                          icon="bookmark"
                          filled={!!e().read_later_at}
                          pressed={!!e().read_later_at}
                          onClick={() => void toggleEntryFlag(qc, e(), "read_later").catch(toastError)}
                        />
                      </Match>
                      <Match when={id === "find"}>
                        <ToolButton
                          label={t("reader.find_key")}
                          icon="search"
                          pressed={findOpen()}
                          onClick={() => (findOpen() ? setFindOpen(false) : openFind())}
                        />
                      </Match>
                      <Match when={id === "toc"}>
                        <ToolButton
                          label={t("reader.contents")}
                          icon="toc"
                          pressed={tocOpen()}
                          disabled={headings().length < TOC_MIN}
                          onClick={toggleToc}
                        />
                      </Match>
                      <Match when={id === "gallery"}>
                        <ToolButton label={t("reader.gallery_key")} icon="image" onClick={gallery} />
                      </Match>
                      <Match when={id === "copy"}>
                        <ToolButton
                          label={t("reader.copy")}
                          icon="link"
                          popup="menu"
                          onClick={(ev) =>
                            openMenu(
                              copyMenu(e()),
                              ev.currentTarget.getBoundingClientRect(),
                              ev.currentTarget,
                            )
                          }
                        />
                      </Match>
                      <Match when={id === "share"}>
                        <ToolButton
                          label={t("media.share")}
                          icon="share"
                          disabled={!safeUrl(e().url)}
                          onClick={() => void shareEntry(e())}
                        />
                      </Match>
                      <Match when={id === "print"}>
                        <ToolButton label={t("reader.print")} icon="print" onClick={print} />
                      </Match>
                      <Match when={id === "open" && safeUrl(e().url)}>
                        {(url) => (
                          <a
                            class="icon-button"
                            href={url()}
                            target="_blank"
                            rel="noopener noreferrer"
                            onClick={guardLink}
                            aria-label={t("entry.open_original")}
                            title={t("entry.open_original")}
                          >
                            <Icon name="external" />
                          </a>
                        )}
                      </Match>
                    </Switch>
                  )}
                </For>
              </div>
            )}
          </Show>
          <ScrollHint side="end" />
        </header>
        <Show when={findBar.shown()}>
          <FindBar
            ref={findBar.ref}
            root={body}
            scroller={scroller}
            version={html}
            focusSignal={findFocus}
            onClose={() => {
              setFindOpen(false);
              scroller()?.focus({ preventScroll: true });
            }}
          />
        </Show>
        <div class="reader-scroll" ref={setScroller} tabIndex={-1} onScroll={onScroll}>
          <Show when={query.isPending}>
            <div class="pane-center">
              <Spinner label={t("status.loading")} />
            </div>
          </Show>
          <Show when={query.isError}>
            <div class="pane-center">
              <p role="alert">{errorText(query.error)}</p>
            </div>
          </Show>
          <Show when={query.data}>
            {(e) => (
              <div class="article-wrap" ref={setArticle}>
                <Article
                  entry={e()}
                  html={html()}
                  full={showFull()}
                  scroller={scroller}
                  tocOpen={tocOpen}
                  setTocOpen={setTocOpen}
                  onBody={setBody}
                  onHeadings={setHeadings}
                  onNext={() => props.step(1)}
                  annotate
                  onWantFull={() => {
                    if (!showFull()) void loadFull(e().id);
                  }}
                >
                  <Show when={website()}>
                    <WebsiteNotice url={e().url} onDismiss={() => setWebsite(false)} />
                  </Show>
                  <Show when={e().url}>
                    <button
                      type="button"
                      class="toggle only-narrow-reader"
                      aria-pressed={showFull()}
                      disabled={fullBusy()}
                      onClick={toggleFull}
                    >
                      <Icon name="text" size={14} />
                      {showFull() ? t("reader.show_feed_text") : t("reader.show_full_text")}
                    </button>
                  </Show>
                  <FormStatus error={fullError()} />
                </Article>
              </div>
            )}
          </Show>
        </div>
      </Show>
    </section>
  );
}
