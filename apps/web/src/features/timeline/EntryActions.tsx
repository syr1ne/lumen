// Star, read later and read / unread for one entry, on list rows (shown on
// hover or keyboard focus, with quick look), tiles (the same, over the
// picture) and Social cards (always shown, with "open the original").

import { useQueryClient } from "@tanstack/solid-query";
import { Show } from "solid-js";
import type { EntrySummary } from "../../api/client";
import { type EntryFlag, toggleEntryFlag } from "../../api/queries";
import { Icon } from "../../components/Icon";
import { toastError } from "../../components/Toasts";
import { t } from "../../i18n";
import { safeUrl } from "../../lib/html";
import { setQuickLook } from "../reader/peek";

export function EntryActions(props: {
  entry: EntrySummary;
  /** `hover`: over a row or tile; `bar`: a row of cells under a Social post. */
  variant: "hover" | "bar";
}) {
  const qc = useQueryClient();
  const flip = (flag: EntryFlag) => void toggleEntryFlag(qc, props.entry, flag).catch(toastError);
  const original = () => (props.variant === "bar" ? safeUrl(props.entry.url) : undefined);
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
      <Show when={props.variant === "hover"}>
        <button
          type="button"
          class="entry-action"
          aria-label={t("command.quick_look")}
          title={t("reader.quick_look_key")}
          onClick={() => setQuickLook(props.entry.id)}
        >
          <Icon name="eye" size={16} />
        </button>
      </Show>
      <Show when={original()}>
        {(href) => (
          <a
            class="entry-action"
            href={href()}
            target="_blank"
            rel="noopener noreferrer"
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
