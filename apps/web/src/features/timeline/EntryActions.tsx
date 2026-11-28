// Star, read later and read / unread for one entry, on list rows, tiles and
// Social posts: shown on hover or keyboard focus, with quick look (and
// "open the original" on Social posts, always shown on touch screens there).

import { useQueryClient } from "@tanstack/solid-query";
import { Show } from "solid-js";
import type { EntrySummary } from "../../api/client";
import { type EntryFlag, toggleEntryFlag } from "../../api/queries";
import { Icon } from "../../components/Icon";
import { toastError } from "../../components/Toasts";
import { t } from "../../i18n";
import { safeUrl } from "../../lib/html";
import { guardLink, openExternal } from "../reader/links";
import { setQuickLook } from "../reader/peek";

export function EntryActions(props: {
  entry: EntrySummary;
  /** Over a row, tile or post, shown on hover or keyboard focus. */
  variant: "hover";
  /** Adds "open the original". */
  original?: boolean;
}) {
  const qc = useQueryClient();
  const flip = (flag: EntryFlag) => void toggleEntryFlag(qc, props.entry, flag).catch(toastError);
  const original = () => (props.original ? safeUrl(props.entry.url) : undefined);
  return (
    <div class="entry-actions" data-variant={props.variant}>
      <button
        type="button"
        class="entry-action"
        aria-pressed={!!props.entry.starred_at}
        aria-label={t("entry.star")}
        title={t("entry.star")}
        onClick={() => flip("starred")}
      >
        <Icon name="star" size={16} filled={!!props.entry.starred_at} />
      </button>
      <button
        type="button"
        class="entry-action"
        aria-pressed={!!props.entry.read_later_at}
        aria-label={t("entry.read_later")}
        title={t("entry.read_later")}
        onClick={() => flip("read_later")}
      >
        <Icon name="bookmark" size={16} filled={!!props.entry.read_later_at} />
      </button>
      <button
        type="button"
        class="entry-action"
        aria-pressed={!!props.entry.read_at}
        aria-label={t("entry.read_short")}
        title={props.entry.read_at ? t("entry.mark_unread") : t("entry.mark_read")}
        onClick={() => flip("read")}
      >
        <Icon name={props.entry.read_at ? "check" : "circle"} size={16} />
      </button>
      <button
        type="button"
        class="entry-action"
        aria-label={t("command.quick_look")}
        title={t("reader.quick_look_key")}
        onClick={() => setQuickLook(props.entry.id)}
      >
        <Icon name="eye" size={16} />
      </button>
      <Show when={original()}>
        {(href) => (
          <a
            class="entry-action"
            href={href()}
            target="_blank"
            rel="noopener noreferrer"
            onClick={guardLink}
            aria-label={t("entry.open_original")}
            title={t("entry.open_original")}
          >
            <Icon name="external" size={16} />
          </a>
        )}
      </Show>
    </div>
  );
}

/** Star, read later and "open the original" as toolbar icon buttons (quick look, lightbox). */
export function EntryFlagButtons(props: { entry: EntrySummary }) {
  const qc = useQueryClient();
  const flip = (flag: EntryFlag) => void toggleEntryFlag(qc, props.entry, flag).catch(toastError);
  return (
    <>
      <button
        type="button"
        class="icon-button"
        aria-pressed={!!props.entry.starred_at}
        aria-label={props.entry.starred_at ? t("entry.unstar") : t("entry.star")}
        title={props.entry.starred_at ? t("entry.unstar") : t("entry.star")}
        onClick={() => flip("starred")}
      >
        <Icon name="star" filled={!!props.entry.starred_at} />
      </button>
      <button
        type="button"
        class="icon-button"
        aria-pressed={!!props.entry.read_later_at}
        aria-label={props.entry.read_later_at ? t("entry.remove_later") : t("entry.read_later")}
        title={props.entry.read_later_at ? t("entry.remove_later") : t("entry.read_later")}
        onClick={() => flip("read_later")}
      >
        <Icon name="bookmark" filled={!!props.entry.read_later_at} />
      </button>
      <Show when={safeUrl(props.entry.url)}>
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
  );
}
