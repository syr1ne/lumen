// The media viewer: images (zoom with buttons, keys, the wheel, a trackpad
// or touch pinch, a double click; drag to pan), videos and video players.
// Swipe or use the arrows to move between slides. A modal <dialog>, so
// focus moves in, stays in and goes back when it closes. Loaded on first use
// (gallery.tsx hosts it).

import { createEffect, createSignal, Match, on, onCleanup, onMount, Show, Switch } from "solid-js";
import { isDesktop } from "../../api/transport";
import { Icon } from "../../components/Icon";
import { modalOpened } from "../../components/modal";
import { t } from "../../i18n";
import { boxyWave, WAVES, waveTrigger } from "../../lib/boxyWave";
import { safeUrl } from "../../lib/html";
import { sidebarSide } from "../../lib/prefs";
import { saveImage } from "../../lib/save";
import { uiZoom } from "../../lib/uiZoom";
import { focusOwnsKey } from "../reader/extras";
import { guardLink } from "../reader/links";
import { EntryFlagButtons } from "../timeline/EntryActions";
import { closeLightbox, copyLink, gallery, type Slide, shareLink, slideEntry, stepLightbox } from "./gallery";
import { imageSrc, previewSrc, screenWidthPx, viewSrc, viewWidth } from "./media";
import {
  FIT,
  isFit,
  pan,
  swipeClose,
  swipeStep,
  transform,
  wheelFactor,
  ZOOM_DOUBLE,
  ZOOM_MAX,
  ZOOM_STEP,
  type Zoom,
  zoomAt,
} from "./zoom";

/**
 * Where the viewer's controls go in one bar at the bottom: phones, and
 * phones held sideways (short, touch only). Never a desktop window.
 */
const COMPACT_QUERY = "(max-width: 700px), (hover: none) and (pointer: coarse) and (max-height: 500px)";

/**
 * The image's download address: the original through the server, which
 * names it as an attachment. The desktop app's web view can't follow a
 * download link: there the button asks the shell (`saveImage`).
 */
function downloadUrl(original: string): string {
  return `/api/v1/proxy/image?url=${encodeURIComponent(original)}&download=true`;
}

export default function Lightbox(props: { onOpenEntry: (id: number) => void; onSeen: (id: number) => void }) {
  let dialog: HTMLDialogElement | undefined;
  let toastHost: HTMLDivElement | undefined;
  let frame: HTMLDivElement | undefined;
  const [zoom, setZoom] = createSignal<Zoom>(FIT);
  const slide = (): Slide | undefined => {
    const g = gallery();
    return g?.slides[g.index];
  };
  /** The slide's entry, for its star, read later and original page. */
  const entry = () => slideEntry(slide()?.entryId);
  const count = () => gallery()?.slides.length ?? 0;
  const index = () => gallery()?.index ?? 0;
  const isImage = () => slide()?.kind === "image";

  // It comes and goes with the pixel dissolve (lib/boxyWave), a little
  // longer than dialogs: it fills the window.
  onMount(() => {
    if (!dialog || dialog.open) return;
    const run = waveTrigger("viewer");
    dialog.classList.toggle("waving", run.animate);
    dialog.showModal();
    if (toastHost) onCleanup(modalOpened(toastHost));
    if (run.animate) void boxyWave(dialog, "appear", { ...WAVES.viewerIn, signal: run.signal });
  });
  // Closed from elsewhere (or unmounted): close the dialog so focus goes
  // back. Cleanups run before Solid removes the nodes, so the dissolve can
  // still capture it.
  onCleanup(() => {
    if (!dialog?.open) return;
    const run = waveTrigger("viewer");
    if (run.animate) void boxyWave(dialog, "disappear", { ...WAVES.viewerOut, signal: run.signal });
    dialog.close();
  });
  // Each slide opens fitted, and counts as seen.
  createEffect(
    on(slide, (s) => {
      setZoom(FIT);
      if (s?.entryId !== undefined) props.onSeen(s.entryId);
    }),
  );

  // The pictures before and after this one load in the background, so
  // stepping shows them at once (kept until the next step or closing): the
  // same screen-sized copies the slide asks for.
  let preloads: HTMLImageElement[] = [];
  createEffect(() => {
    const g = gallery();
    if (!g) return;
    preloads = [g.slides[g.index + 1], g.slides[g.index - 1]]
      .filter((n): n is Slide => n?.kind === "image")
      .map((n) => {
        const img = new Image();
        img.referrerPolicy = "no-referrer";
        img.decoding = "async";
        img.src = viewSrc(n.src);
        return img;
      });
  });
  onCleanup(() => {
    for (const img of preloads) img.removeAttribute("src");
  });

  const close = closeLightbox;
  /** The desktop app is saving a picture to Downloads. */
  const [saving, setSaving] = createSignal(false);

  /**
   * The fitted image's size (in the app's CSS pixels, which the transform
   * uses), its on-screen centre (window pixels, like pointers) and how many
   * window pixels a CSS pixel is (the interface size).
   */
  const box = () => {
    const r = frame?.getBoundingClientRect();
    if (!r) return undefined;
    const z = zoom();
    const k = uiZoom(dialog);
    return {
      w: r.width / z.scale / k,
      h: r.height / z.scale / k,
      cx: r.left + r.width / 2,
      cy: r.top + r.height / 2,
      k,
    };
  };
  /** Zooms by `factor` at a pointer (window pixels), else at the centre. */
  const zoomBy = (factor: number, at?: { x: number; y: number }) => {
    const b = box();
    if (!b || !isImage()) return;
    const px = at ? (at.x - b.cx) / b.k : 0;
    const py = at ? (at.y - b.cy) / b.k : 0;
    setZoom(zoomAt(zoom(), factor, px, py, b.w, b.h));
  };
  /** Pans by a pointer's movement (window pixels). */
  const panBy = (dx: number, dy: number) => {
    const b = box();
    if (b) setZoom(pan(zoom(), dx / b.k, dy / b.k, b.w, b.h));
  };
  const zoomStep = (dir: -1 | 0 | 1) => {
    if (dir === 0) setZoom(FIT);
    else zoomBy(dir > 0 ? ZOOM_STEP : 1 / ZOOM_STEP);
  };

  const onKey = (e: KeyboardEvent) => {
    if (e.metaKey || e.ctrlKey || e.altKey) return;
    // Keys belong to a video's own controls; Space presses a focused button.
    if (focusOwnsKey(e.target, e.key)) return;
    switch (e.key) {
      case "ArrowRight":
      case "j":
      case "l":
      case " ":
        stepLightbox(1);
        break;
      case "ArrowLeft":
      case "k":
      case "h":
        stepLightbox(-1);
        break;
      case "+":
      case "=":
        zoomStep(1);
        break;
      case "-":
      case "_":
        zoomStep(-1);
        break;
      case "0":
        zoomStep(0);
        break;
      default:
        return;
    }
    e.preventDefault();
  };

  // Pointers: one drags a zoomed image, two pinch; a quick sideways touch
  // swipe changes slides.
  const pointers = new Map<number, { x: number; y: number }>();
  let start: { x: number; y: number; type: string } | undefined;
  let pinch: number | undefined;
  let gestured = false;
  const onPointerDown = (e: PointerEvent) => {
    pointers.set(e.pointerId, { x: e.clientX, y: e.clientY });
    if (pointers.size === 1) {
      start = { x: e.clientX, y: e.clientY, type: e.pointerType };
      gestured = false;
    }
    if (isImage() && (pointers.size >= 2 || !isFit(zoom()))) {
      (e.currentTarget as Element).setPointerCapture?.(e.pointerId);
      e.preventDefault();
    }
  };
  const onPointerMove = (e: PointerEvent) => {
    const prev = pointers.get(e.pointerId);
    if (!prev) return;
    pointers.set(e.pointerId, { x: e.clientX, y: e.clientY });
    if (pointers.size >= 2 && isImage()) {
      const [a, b] = [...pointers.values()];
      if (!a || !b) return;
      const d = Math.max(1, Math.hypot(a.x - b.x, a.y - b.y));
      if (pinch !== undefined) zoomBy(d / pinch, { x: (a.x + b.x) / 2, y: (a.y + b.y) / 2 });
      pinch = d;
      gestured = true;
    } else if (!isFit(zoom())) {
      panBy(e.clientX - prev.x, e.clientY - prev.y);
      gestured = true;
    }
  };
  const onPointerUp = (e: PointerEvent) => {
    pointers.delete(e.pointerId);
    if (pointers.size < 2) pinch = undefined;
    if (pointers.size === 0 && start && !gestured && start.type !== "mouse") {
      const dx = e.clientX - start.x;
      const dy = e.clientY - start.y;
      const step = swipeStep(dx, dy, !isFit(zoom()));
      if (step !== 0) {
        gestured = true;
        stepLightbox(step);
      } else if (swipeClose(dx, dy, !isFit(zoom()))) {
        gestured = true;
        close();
      }
    }
    if (pointers.size === 0) start = undefined;
  };
  const onStageClick = (e: MouseEvent) => {
    // The end of a drag, pinch or swipe isn't a click.
    if (gestured) {
      gestured = false;
      return;
    }
    // A click beside the image closes a fitted one.
    if (e.target === e.currentTarget && isFit(zoom())) close();
  };

  // Wheel and trackpad pinch zoom at the pointer. Added by hand: the
  // listener must not be passive.
  const onWheel = (e: WheelEvent) => {
    if (!isImage()) return;
    e.preventDefault();
    zoomBy(wheelFactor(e.deltaY, e.deltaMode, e.ctrlKey), { x: e.clientX, y: e.clientY });
  };
  let stage: HTMLElement | undefined;
  onMount(() => stage?.addEventListener("wheel", onWheel, { passive: false }));
  onCleanup(() => stage?.removeEventListener("wheel", onWheel));

  // Phones (and phones held sideways): every control in one bar at the
  // bottom, gathered toward the thumb (the layout's side), the close button
  // in that corner. Swiping down closes.
  const [compact, setCompact] = createSignal(false);
  onMount(() => {
    if (typeof matchMedia !== "function") return;
    const query = matchMedia(COMPACT_QUERY);
    setCompact(query.matches);
    const change = (e: MediaQueryListEvent) => setCompact(e.matches);
    query.addEventListener?.("change", change);
    onCleanup(() => query.removeEventListener?.("change", change));
  });
  const left = () => sidebarSide() === "left";
  // The image's room is the window less the bar, whose height varies
  // (wrapped rows, the home indicator's inset).
  const observeBar = (el: HTMLElement) => {
    if (typeof ResizeObserver !== "function") return;
    const observer = new ResizeObserver(() => dialog?.style.setProperty("--lb-bar", `${el.offsetHeight}px`));
    observer.observe(el);
    onCleanup(() => {
      observer.disconnect();
      dialog?.style.removeProperty("--lb-bar");
    });
  };

  // The controls, laid out by the desktop header or the phone bar.
  const zoomStepButton = (dir: -1 | 1) => (
    <button
      type="button"
      class="icon-button lb-zoom-step"
      aria-label={dir < 0 ? t("lightbox.zoom_out") : t("lightbox.zoom_in")}
      title={dir < 0 ? t("lightbox.zoom_out_key") : t("lightbox.zoom_in_key")}
      disabled={dir < 0 ? isFit(zoom()) : zoom().scale >= ZOOM_MAX}
      onClick={() => zoomStep(dir)}
    >
      <Icon name={dir < 0 ? "zoom-out" : "zoom-in"} />
    </button>
  );
  const zoomLevelButton = () => (
    <button
      type="button"
      class="lb-zoom-level cell"
      aria-label={t("lightbox.fit")}
      title={t("lightbox.fit_key")}
      onClick={() => zoomStep(0)}
    >
      <span aria-live="polite">{Math.round(zoom().scale * 100)}%</span>
    </button>
  );
  const entryButtons = (s: Slide) => (
    <>
      <Show when={entry()}>{(e) => <EntryFlagButtons entry={e()} />}</Show>
      <Show when={s.entryId}>
        {(id) => (
          <button
            type="button"
            class="icon-button"
            aria-label={t("lightbox.open_entry")}
            title={t("lightbox.open_entry")}
            onClick={() => {
              const entry = id();
              close();
              props.onOpenEntry(entry);
            }}
          >
            <Icon name="article" />
          </button>
        )}
      </Show>
    </>
  );
  const openFileLink = (url: string) => (
    <a
      class="icon-button"
      href={url}
      target="_blank"
      rel="noopener noreferrer"
      onClick={guardLink}
      aria-label={t("lightbox.open_original")}
      title={t("lightbox.open_original")}
    >
      <Icon name="image" />
    </a>
  );
  const shareButtons = (url: string, s: Slide) => (
    <>
      <button
        type="button"
        class="icon-button"
        aria-label={t("media.copy_link")}
        title={t("media.copy_link")}
        onClick={() => void copyLink(url)}
      >
        <Icon name="link" />
      </button>
      <button
        type="button"
        class="icon-button"
        aria-label={t("media.share")}
        title={t("media.share")}
        onClick={() => void shareLink(url, s.caption)}
      >
        <Icon name="share" />
      </button>
    </>
  );
  const downloadButton = (url: string) => (
    <Show when={isImage() && /^https?:/i.test(url)}>
      <Show
        when={isDesktop()}
        fallback={
          <a
            class="icon-button lb-download"
            href={downloadUrl(url)}
            download=""
            aria-label={t("lightbox.download")}
            title={t("lightbox.download")}
          >
            <Icon name="download" />
          </a>
        }
      >
        <button
          type="button"
          class="icon-button lb-download"
          aria-label={t("lightbox.download")}
          title={t("lightbox.download")}
          disabled={saving()}
          aria-busy={saving()}
          onClick={() => {
            setSaving(true);
            void saveImage(url).finally(() => setSaving(false));
          }}
        >
          <Icon name="download" />
        </button>
      </Show>
    </Show>
  );
  const closeButton = () => (
    <button
      type="button"
      class="icon-button lb-close"
      aria-label={t("action.close")}
      title={t("lightbox.close_key")}
      onClick={close}
    >
      <Icon name="x" />
    </button>
  );
  /** Previous and next; in the phone bar always both (disabled at the ends), so nothing moves. */
  const stepButton = (dir: -1 | 1, docked: boolean) => (
    <button
      type="button"
      class={docked ? "icon-button lb-step" : `lb-nav ${dir < 0 ? "prev" : "next"} icon-button`}
      aria-label={dir < 0 ? t("lightbox.previous") : t("lightbox.next")}
      disabled={dir < 0 ? index() <= 0 : index() >= count() - 1}
      onClick={() => stepLightbox(dir)}
    >
      <Icon name={dir < 0 ? "back" : "chevron"} />
    </button>
  );
  const counter = () => (
    <span class="lb-count label">
      <Show when={count() > 1}>
        {index() + 1} / {count()}
      </Show>
    </span>
  );
  const caption = (s: Slide) => (
    <span class="lb-caption">
      <span class="lb-title">{s.caption ?? ""}</span>
      <Show when={s.feed}>{(feed) => <span class="lb-feed label">{feed()}</span>}</Show>
    </span>
  );

  return (
    <dialog
      ref={dialog}
      class="lightbox"
      classList={{ compact: compact() }}
      aria-label={t("lightbox.label")}
      onClose={closeLightbox}
      onCancel={(e) => {
        // Escape: unmounted the usual way, so it goes with the dissolve.
        e.preventDefault();
        closeLightbox();
      }}
      onKeyDown={onKey}
    >
      {/* Toasts, while this is the topmost modal (before the slide: the dock stays last). */}
      <div ref={toastHost} class="toast-host" />
      <Show when={slide()}>
        {(s) => (
          <>
            <Show when={!compact()}>
              <header class="lb-bar">
                {counter()}
                {caption(s())}
                <div class="lb-actions cells">
                  <Show when={isImage()}>
                    {zoomStepButton(-1)}
                    {zoomLevelButton()}
                    {zoomStepButton(1)}
                  </Show>
                  {entryButtons(s())}
                  <Show when={safeUrl(s().src)}>
                    {(url) => (
                      <>
                        {openFileLink(url())}
                        {downloadButton(url())}
                        {shareButtons(url(), s())}
                      </>
                    )}
                  </Show>
                </div>
                {closeButton()}
              </header>
              <Show when={index() > 0}>{stepButton(-1, false)}</Show>
              <Show when={index() < count() - 1}>{stepButton(1, false)}</Show>
            </Show>
            {/* The dialog opens with the focus here, not on its first button,
                so Space steps until a button is chosen with Tab. */}
            {/* biome-ignore lint/a11y/useKeyWithClickEvents: keys are the dialog's (arrows, + − 0, Esc). */}
            <figure
              ref={stage}
              class="lb-stage"
              tabIndex={-1}
              autofocus
              classList={{ zoomed: !isFit(zoom()) }}
              onPointerDown={onPointerDown}
              onPointerMove={onPointerMove}
              onPointerUp={onPointerUp}
              onPointerCancel={onPointerUp}
              onClick={onStageClick}
              onDblClick={(e) => {
                if (!isImage()) return;
                if (isFit(zoom())) zoomBy(ZOOM_DOUBLE, { x: e.clientX, y: e.clientY });
                else setZoom(FIT);
              }}
            >
              <Switch>
                <Match when={s().kind === "image"}>
                  <ImageSlide slide={s()} zoom={zoom()} ref={(el) => (frame = el)} />
                </Match>
                <Match when={s().kind === "video"}>
                  {/* biome-ignore lint/a11y/useMediaCaption: feeds don't provide caption tracks for their videos. */}
                  <video
                    class="lb-video"
                    src={s().src}
                    poster={s().preview ? imageSrc(s().preview ?? "") : undefined}
                    controls
                    playsinline
                    preload="metadata"
                    autoplay
                  />
                </Match>
                <Match when={s().kind === "embed"}>
                  <div class="lb-embed">
                    <iframe
                      src={s().src}
                      title={s().caption || t("video.player")}
                      allow="autoplay; encrypted-media; picture-in-picture; fullscreen"
                      referrerpolicy="strict-origin-when-cross-origin"
                      sandbox="allow-scripts allow-same-origin allow-popups allow-presentation"
                      allowfullscreen
                    />
                  </div>
                </Match>
              </Switch>
            </figure>
            <Show when={compact()}>
              <footer ref={observeBar} class="lb-bar lb-dock" classList={{ left: left() }}>
                <div class="lb-info">
                  {counter()}
                  {caption(s())}
                  <Show when={isImage()}>{zoomLevelButton()}</Show>
                </div>
                <div class="lb-tools cells">
                  {entryButtons(s())}
                  <Show when={safeUrl(s().src)}>
                    {(url) => (
                      <>
                        {openFileLink(url())}
                        {shareButtons(url(), s())}
                      </>
                    )}
                  </Show>
                </div>
                <div class="lb-main cells">
                  {/* Mirrored for the left hand: Close in the corner, then Download, then the steps. */}
                  <Show when={left()}>
                    {closeButton()}
                    <Show when={safeUrl(s().src)}>{(url) => downloadButton(url())}</Show>
                  </Show>
                  <Show when={count() > 1}>
                    {stepButton(-1, true)}
                    {stepButton(1, true)}
                  </Show>
                  <Show when={!left()}>
                    <Show when={safeUrl(s().src)}>{(url) => downloadButton(url())}</Show>
                    {closeButton()}
                  </Show>
                </div>
              </footer>
            </Show>
          </>
        )}
      </Show>
    </dialog>
  );
}

/**
 * Waits until a loaded picture is decoded, so it is shown in one frame (a
 * large one would otherwise be decoded while it is painted, and the swap
 * stutters). Resolves false when the picture changed meanwhile.
 */
async function decoded(img: HTMLImageElement): Promise<boolean> {
  const src = img.currentSrc || img.src;
  await img.decode().catch(() => {});
  return img.isConnected && (img.currentSrc || img.src) === src;
}

/**
 * One image, in up to three layers that all take the same place on screen:
 * the preview (blurred, stretched to the picture's shape, so nothing moves
 * when it goes), then the screen-sized copy (`viewSrc`) once decoded, and
 * the original on top once zoomed in past the copy's own pixels. A failed
 * copy falls back to the original; a failed original offers Retry.
 */
function ImageSlide(props: { slide: Slide; zoom: Zoom; ref: (el: HTMLDivElement) => void }) {
  /** The copy's width, for this window. */
  const width = viewWidth(screenWidthPx());
  const [shown, setShown] = createSignal(false);
  const [failed, setFailed] = createSignal(false);
  const [attempt, setAttempt] = createSignal(0);
  /** The copy failed: the original instead. */
  const [whole, setWhole] = createSignal(false);
  /** The picture's shape (width / height), from the preview. */
  const [ratio, setRatio] = createSignal<number>();
  /** Zoomed in past the copy's pixels: the original goes on top. */
  const [deep, setDeep] = createSignal(false);
  const [deepShown, setDeepShown] = createSignal(false);
  /** The original failed to load on top: the copy stays. */
  let deepFailed = false;
  let full: HTMLImageElement | undefined;
  createEffect(
    on(
      () => props.slide.src,
      () => {
        setShown(false);
        setFailed(false);
        setAttempt(0);
        setWhole(false);
        setRatio(undefined);
        setDeep(false);
        setDeepShown(false);
        deepFailed = false;
      },
    ),
  );
  const original = () => imageSrc(props.slide.src);
  const preview = () => previewSrc(props.slide);
  const src = () => {
    const base = whole() ? original() : viewSrc(props.slide.src, width);
    const n = attempt();
    return n === 0 ? base : `${base}${base.includes("?") ? "&" : "?"}_r=${n}`;
  };
  // Zoomed past what the copy has (its pixels against the device pixels it
  // covers now): the original, unless the copy is the original already (a
  // picture no wider than the copy comes as it is).
  createEffect(() => {
    const z = props.zoom;
    if (deep() || deepFailed || !shown() || isFit(z) || whole() || !full) return;
    if (viewSrc(props.slide.src, width) === original() || full.naturalWidth < width) return;
    const covered = full.getBoundingClientRect().width * (devicePixelRatio || 1);
    if (covered > full.naturalWidth * 1.1) setDeep(true);
  });
  return (
    <>
      <div class="lb-image" ref={props.ref} style={{ transform: transform(props.zoom) }}>
        <Show when={preview() && !shown() ? preview() : undefined}>
          {(p) => (
            <img
              class="lb-low"
              classList={{ fit: ratio() !== undefined }}
              style={ratio() ? { "--lb-ratio": String(ratio()) } : undefined}
              src={p()}
              alt=""
              referrerpolicy="no-referrer"
              onLoad={(e) => {
                const img = e.currentTarget;
                if (img.naturalWidth > 1 && img.naturalHeight > 1)
                  setRatio(img.naturalWidth / img.naturalHeight);
              }}
            />
          )}
        </Show>
        <Show when={!failed()}>
          <img
            ref={full}
            class="lb-full"
            classList={{ ready: shown() }}
            src={src()}
            alt={props.slide.caption ?? ""}
            draggable={false}
            referrerpolicy="no-referrer"
            onLoad={(e) => {
              const img = e.currentTarget;
              // Its exact shape (the preview's is rounded to a few pixels), so
              // the preview already has the picture's size when they swap.
              if (img.naturalWidth > 1 && img.naturalHeight > 1)
                setRatio(img.naturalWidth / img.naturalHeight);
              void decoded(img).then((same) => same && setShown(true));
            }}
            onError={() => {
              if (!whole() && viewSrc(props.slide.src, width) !== original()) setWhole(true);
              else setFailed(true);
            }}
          />
        </Show>
        <Show when={deep() && !failed()}>
          <img
            class="lb-deep"
            classList={{ ready: deepShown() }}
            src={original()}
            alt=""
            draggable={false}
            referrerpolicy="no-referrer"
            onLoad={(e) => {
              const img = e.currentTarget;
              void decoded(img).then((same) => same && setDeepShown(true));
            }}
            onError={() => {
              deepFailed = true;
              setDeep(false);
            }}
          />
        </Show>
      </div>
      <Show when={failed()}>
        <div class="lb-error" role="alert">
          <p>
            {/* The preview is showing only once it has loaded (its shape known). */}
            {preview() && ratio() !== undefined
              ? t("lightbox.load_failed_preview")
              : t("lightbox.load_failed")}
          </p>
          <button
            type="button"
            class="button"
            onClick={() => {
              setFailed(false);
              setAttempt(attempt() + 1);
            }}
          >
            {t("action.retry")}
          </button>
        </div>
      </Show>
    </>
  );
}
