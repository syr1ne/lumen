import { createEffect, createSignal, Show } from "solid-js";
import { Icon } from "../../components/Icon";
import { t } from "../../i18n";
import { imageSrc } from "./media";

const [gallery, setGallery] = createSignal<{ images: string[]; index: number }>();

/** Opens the lightbox on `images`, starting at `index`. */
export function openLightbox(images: string[], index = 0): void {
  if (images.length > 0) setGallery({ images, index: Math.min(index, images.length - 1) });
}

/**
 * Full-window image viewer: arrows move, a click zooms, Esc closes. A modal
 * <dialog>, so focus moves in, stays in and goes back when it closes.
 */
export function Lightbox() {
  const [zoomed, setZoomed] = createSignal(false);
  const close = () => {
    setGallery(undefined);
    setZoomed(false);
  };
  const step = (d: number) => {
    const g = gallery();
    if (!g) return;
    setZoomed(false);
    setGallery({ ...g, index: (g.index + d + g.images.length) % g.images.length });
  };
  let ref: HTMLDialogElement | undefined;
  createEffect(() => {
    if (!ref) return;
    if (gallery() && !ref.open) ref.showModal();
    if (!gallery() && ref.open) ref.close();
  });
  const onKey = (e: KeyboardEvent) => {
    if (e.key === "ArrowRight") step(1);
    else if (e.key === "ArrowLeft") step(-1);
    else return;
    e.preventDefault();
  };
  return (
    <dialog ref={ref} class="lightbox" aria-label={t("lightbox.label")} onClose={close} onKeyDown={onKey}>
      <Show when={gallery()}>
        {(g) => (
          <>
            <button
              type="button"
              class="lightbox-close icon-button"
              aria-label={t("action.close")}
              onClick={close}
            >
              <Icon name="x" />
            </button>
            <Show when={g().images.length > 1}>
              <button
                type="button"
                class="lightbox-prev icon-button"
                aria-label={t("lightbox.previous")}
                onClick={() => step(-1)}
              >
                <Icon name="back" />
              </button>
              <button
                type="button"
                class="lightbox-next icon-button"
                aria-label={t("lightbox.next")}
                onClick={() => step(1)}
              >
                <Icon name="chevron" />
              </button>
              <span class="lightbox-count">
                {g().index + 1} / {g().images.length}
              </span>
            </Show>
            <div class="lightbox-stage" classList={{ zoomed: zoomed() }}>
              <button
                type="button"
                class="lightbox-image"
                aria-label={zoomed() ? t("lightbox.zoom_out") : t("lightbox.zoom_in")}
                onClick={() => setZoomed(!zoomed())}
              >
                <img src={imageSrc(g().images[g().index] ?? "")} alt="" referrerpolicy="no-referrer" />
              </button>
            </div>
          </>
        )}
      </Show>
    </dialog>
  );
}
