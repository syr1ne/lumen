// An entry's right-click menu in the list (legacy overlays.rs:180-273):
// open it, quick look, play, its pictures, the flags, mark above / below,
// the browser, copying, and going to its feed. Legacy's AI items wait for
// Phase 5; "Save to…" and deleting entries went with inboxes (ADR 0015).

import type { QueryClient } from "@tanstack/solid-query";
import type { EntrySummary } from "../../api/client";
import { toggleEntryFlag } from "../../api/queries";
import type { MenuEntry, MenuSpec } from "../../components/Menu";
import { toastError } from "../../components/Toasts";
import { t } from "../../i18n";
import { safeUrl } from "../../lib/html";
import { audioOf, imagesOf } from "../media/media";
import { episode, playFromList, playing, toggle as togglePlayer } from "../media/player";
import { copyEntry, openGallery } from "../reader/actions";
import { openExternal } from "../reader/links";
import { setQuickLook } from "../reader/peek";

export interface EntryMenuContext {
  qc: QueryClient;
  open: (id: number) => void;
  /** Goes to the entry's feed (and keeps it open there). */
  goToFeed: (e: EntrySummary) => void;
  /** The list plays audio (its entries don't carry their enclosures). */
  audio: boolean;
  /** Marks everything above or below it read (lists only). */
  markRelative?: ((id: number, above: boolean) => void) | undefined;
}

const SEP: MenuEntry = { kind: "separator" };

export function entryMenu(ctx: EntryMenuContext, e: EntrySummary): MenuSpec {
  const flag = (f: "read" | "starred" | "read_later") => () =>
    void toggleEntryFlag(ctx.qc, e, f).catch(toastError);
  const isPlaying = () => playing() && episode()?.entryId === e.id;
  const items: MenuEntry[] = [
    { label: t("command.open_entry"), icon: "article", run: () => ctx.open(e.id) },
    { label: t("command.quick_look"), icon: "eye", run: () => setQuickLook(e.id) },
  ];
  if (ctx.audio || audioOf(e) || episode()?.entryId === e.id)
    items.push({
      label: isPlaying() ? t("player.pause") : t("player.play_episode"),
      icon: isPlaying() ? "pause" : "play",
      run: () => (episode()?.entryId === e.id ? togglePlayer() : void playFromList(ctx.qc, e)),
    });
  if (imagesOf(e).length > 0)
    items.push({ label: t("command.gallery"), icon: "image", run: () => openGallery(undefined, e) });
  items.push(
    SEP,
    {
      label: e.starred_at ? t("entry.unstar") : t("entry.star"),
      icon: "star",
      run: flag("starred"),
    },
    {
      label: e.read_later_at ? t("entry.remove_later") : t("entry.read_later"),
      icon: "bookmark",
      run: flag("read_later"),
    },
    {
      label: e.read_at ? t("entry.mark_unread") : t("entry.mark_read"),
      icon: "check",
      run: flag("read"),
    },
  );
  const mark = ctx.markRelative;
  if (mark)
    items.push(
      { label: t("command.mark_above_read"), run: () => mark(e.id, true) },
      { label: t("command.mark_below_read"), run: () => mark(e.id, false) },
    );
  const url = safeUrl(e.url);
  items.push(
    SEP,
    {
      label: t("command.open_original"),
      icon: "external",
      disabled: !url,
      run: () => openExternal(url),
    },
    {
      label: t("command.copy_link"),
      icon: "link",
      disabled: !url,
      run: () => void copyEntry(e, "link"),
    },
    { label: t("command.copy_title"), icon: "text", run: () => void copyEntry(e, "title") },
    SEP,
    {
      label: t("entry.go_to_feed", { feed: e.feed_title }),
      icon: "rss",
      run: () => ctx.goToFeed(e),
    },
  );
  return { label: e.title?.trim() || t("entry.untitled"), items };
}
