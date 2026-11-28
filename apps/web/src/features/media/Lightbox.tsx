// The media viewer: images (zoom with buttons, keys, the wheel, a trackpad
// or touch pinch, a double click; drag to pan), videos and video players.
// Swipe or use the arrows to move between slides. A modal <dialog>, so
// focus moves in, stays in and goes back when it closes. Loaded on first use
// (gallery.tsx hosts it).

import { useQueryClient } from "@tanstack/solid-query";
import { createEffect, createSignal, Match, on, onCleanup, onMount, Show, Switch } from "solid-js";
import { toggleEntryFlag } from "../../api/queries";
import { isDesktop } from "../../api/transport";
import { Icon } from "../../components/Icon";
import { toastError } from "../../components/Toasts";
import { t } from "../../i18n";
import { boxyWave, WAVES, waveTrigger } from "../../lib/boxyWave";
import { safeUrl } from "../../lib/html";
import { autoplayVideo } from "../../lib/prefs";
import { uiZoom } from "../../lib/uiZoom";
import { focusOwnsKey } from "../reader/extras";
import { guardLink, openExternal } from "../reader/links";
import { closeLightbox, copyLink, gallery, type Slide, shareLink, slideEntry, stepLightbox } from "./gallery";
import { imageSrc } from "./media";
import {
  FIT,
  isFit,
  pan,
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
 * The image's download address: through the server, which names it as an
 * attachment. None in the desktop app: its web view can't follow a download
 * link, the shell's `lumen-image:` scheme serves pictures to show, and its
 * save-to-Downloads (`save_export`) takes only files the page makes.
 */
function downloadUrl(original: string): string | undefined {
  if (isDesktop() || !/^https?:/i.test(original)) return undefined;
  return `/api/v1/proxy/image?url=${encodeURIComponent(original)}&download=true`;
}

export default function Lightbox(props: { onOpenEntry: (id: number) => void; onSeen: (id: number) => void }) {
  const qc = useQueryClient();
  let dialog: HTMLDialogElement | undefined;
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
  // stepping shows them at once (kept until the next step or closing).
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
        img.src = imageSrc(n.src);
        return img;
      });
  });
  onCleanup(() => {
    for (const img of preloads) img.removeAttribute("src");
  });

  const close = closeLightbox;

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
      const step = swipeStep(e.clientX - start.x, e.clientY - start.y, !isFit(zoom()));
      if (step !== 0) {
        gestured = true;
        stepLightbox(step);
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

  return (
    <dialog
      ref={dialog}
      class="lightbox"
      aria-label={t("lightbox.label")}
      onClose={closeLightbox}
      onCancel={(e) => {
        // Escape: unmounted the usual way, so it goes with the dissolve.
        e.preventDefault();
        closeLightbox();
      }}
      onKeyDown={onKey}
    >
      <Show when={slide()}>
        {(s) => (
          <>
            <header class="lb-bar">
              <span class="lb-count label">
                <Show when={count() > 1}>
                  {index() + 1} / {count()}
                </Show>
              </span>
              <span class="lb-caption">
                <span class="lb-title">{s().caption ?? ""}</span>
                <Show when={s().feed}>{(feed) => <span class="lb-feed label">{feed()}</span>}</Show>
              </span>
              <div class="lb-actions cells">
                <Show when={isImage()}>
                  <button
                    type="button"
                    class="icon-button lb-zoom-step"
                    aria-label={t("lightbox.zoom_out")}
                    title={t("lightbox.zoom_out_key")}
                    disabled={isFit(zoom())}
                    onClick={() => zoomStep(-1)}
                  >
                    <Icon name="zoom-out" />
                  </button>
                  <button
                    type="button"
                    class="lb-zoom-level cell"
                    aria-label={t("lightbox.fit")}
                    title={t("lightbox.fit_key")}
                    onClick={() => zoomStep(0)}
                  >
                    <span aria-live="polite">{Math.round(zoom().scale * 100)}%</span>
                  </button>
                  <button
                    type="button"
                    class="icon-button lb-zoom-step"
                    aria-label={t("lightbox.zoom_in")}
                    title={t("lightbox.zoom_in_key")}
                    disabled={zoom().scale >= ZOOM_MAX}
                    onClick={() => zoomStep(1)}
                  >
                    <Icon name="zoom-in" />
                  </button>
                </Show>
                <Show when={entry()}>
                  {(e) => (
                    <>
                      <button
                        type="button"
                        class="icon-button"
                        aria-pressed={!!e().starred_at}
                        aria-label={e().starred_at ? t("entry.unstar") : t("entry.star")}
                        title={e().starred_at ? t("entry.unstar") : t("entry.star")}
                        onClick={() => void toggleEntryFlag(qc, e(), "starred").catch(toastError)}
                      >
                        <Icon name="star" filled={!!e().starred_at} />
                      </button>
                      <button
                        type="button"
                        class="icon-button"
                        aria-pressed={!!e().read_later_at}
                        aria-label={e().read_later_at ? t("entry.remove_later") : t("entry.read_later")}
                        title={e().read_later_at ? t("entry.remove_later") : t("entry.read_later")}
                        onClick={() => void toggleEntryFlag(qc, e(), "read_later").catch(toastError)}
                      >
                        <Icon name="bookmark" filled={!!e().read_later_at} />
                      </button>
                      <Show when={safeUrl(e().url)}>
                        {(url) => (
                          <button
                            type="button"
                            class="icon-button"
                            aria-label={t("entry.open_original")}
                            title={t("entry.open_original")}
                            onClick={() => openExternal(url())}
                          >
                            <Icon name="external" />
                          </button>
                        )}
                      </Show>
                    </>
                  )}
                </Show>
                <Show when={s().entryId}>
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
                <Show when={safeUrl(s().src)}>
                  {(url) => (
                    <>
                      <a
                        class="icon-button"
                        href={url()}
                        target="_blank"
                        rel="noopener noreferrer"
                        onClick={guardLink}
                        aria-label={t("lightbox.open_original")}
                        title={t("lightbox.open_original")}
                      >
                        <Icon name="image" />
                      </a>
                      <Show when={isImage() && downloadUrl(url())}>
                        {(href) => (
                          <a
                            class="icon-button"
                            href={href()}
                            download=""
                            aria-label={t("lightbox.download")}
                            title={t("lightbox.download")}
                          >
                            <Icon name="download" />
                          </a>
                        )}
                      </Show>
                      <button
                        type="button"
                        class="icon-button"
                        aria-label={t("media.copy_link")}
                        title={t("media.copy_link")}
                        onClick={() => void copyLink(url())}
                      >
                        <Icon name="link" />
                      </button>
                      <button
                        type="button"
                        class="icon-button"
                        aria-label={t("media.share")}
                        title={t("media.share")}
                        onClick={() => void shareLink(url(), s().caption)}
                      >
                        <Icon name="share" />
                      </button>
                    </>
                  )}
                </Show>
              </div>
              <button
                type="button"
                class="icon-button lb-close"
                aria-label={t("action.close")}
                title={t("lightbox.close_key")}
                onClick={close}
              >
                <Icon name="x" />
              </button>
            </header>
            <Show when={index() > 0}>
              <button
                type="button"
                class="lb-nav prev icon-button"
                aria-label={t("lightbox.previous")}
                onClick={() => stepLightbox(-1)}
              >
                <Icon name="back" />
              </button>
            </Show>
            <Show when={index() < count() - 1}>
              <button
                type="button"
                class="lb-nav next icon-button"
                aria-label={t("lightbox.next")}
                onClick={() => stepLightbox(1)}
              >
                <Icon name="chevron" />
              </button>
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
                    autoplay={autoplayVideo()}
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
          </>
        )}
      </Show>
    </dialog>
  );
}

/** One image: the preview first, then the full one; a failed load offers Retry. */
function ImageSlide(props: { slide: Slide; zoom: Zoom; ref: (el: HTMLDivElement) => void }) {
  const [loaded, setLoaded] = createSignal(false);
  const [failed, setFailed] = createSignal(false);
  const [attempt, setAttempt] = createSignal(0);
  createEffect(
    on(
      () => props.slide.src,
      () => {
        setLoaded(false);
        setFailed(false);
        setAttempt(0);
      },
    ),
  );
  const src = () => {
    const base = imageSrc(props.slide.src);
    const n = attempt();
    return n === 0 ? base : `${base}${base.includes("?") ? "&" : "?"}_r=${n}`;
  };
  return (
    <>
      <div class="lb-image" ref={props.ref} style={{ transform: transform(props.zoom) }}>
        <Show when={props.slide.preview && !loaded()}>
          <img class="lb-low" src={imageSrc(props.slide.preview ?? "")} alt="" referrerpolicy="no-referrer" />
        </Show>
        <Show when={!failed()}>
          <img
            class="lb-full"
            classList={{ ready: loaded() }}
            src={src()}
            alt={props.slide.caption ?? ""}
            draggable={false}
            referrerpolicy="no-referrer"
            onLoad={() => setLoaded(true)}
            onError={() => setFailed(true)}
          />
        </Show>
      </div>
      <Show when={failed()}>
        <div class="lb-error" role="alert">
          <p>{props.slide.preview ? t("lightbox.load_failed_preview") : t("lightbox.load_failed")}</p>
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
