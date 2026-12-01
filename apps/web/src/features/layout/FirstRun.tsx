// Bookkeeping once the reader opens (legacy about.rs:38-96): "Lumen was
// updated" after a server upgrade, and the welcome hints retired for
// accounts that already follow feeds.

import { createEffect, createSignal, onCleanup } from "solid-js";
import { useLibrary, useMeta } from "../../api/queries";
import { toast } from "../../components/Toasts";
import { t } from "../../i18n";
import { RELEASES } from "../../lib/about";
import { seenVersion, setSeenVersion, setWelcomeDone, welcomeDone } from "../../lib/prefs";
import { openNow } from "../reader/links";

/**
 * What to do about a server version: note it quietly the first time
 * (nothing to compare with), announce it when it changed.
 */
export function versionNews(seen: string, current: string | undefined): "none" | "record" | "announce" {
  if (!current || current === seen) return "none";
  return seen ? "announce" : "record";
}

/** How long to wait for the account's preferences to arrive before comparing. */
const SETTLE_MS = 4000;

export function FirstRun() {
  const meta = useMeta();
  const library = useLibrary();
  // Compared once the account's synced preferences have had time to load,
  // so another device's "seen" counts.
  const [settled, setSettled] = createSignal(false);
  const timer = setTimeout(() => setSettled(true), SETTLE_MS);
  onCleanup(() => clearTimeout(timer));
  createEffect(() => {
    const current = meta.data?.server_version;
    if (!settled() || !current) return;
    const news = versionNews(seenVersion(), current);
    if (news === "none") return;
    setSeenVersion(current);
    if (news === "announce")
      toast({
        title: t("about.updated", { version: current }),
        action: () => openNow(RELEASES),
        actionLabel: t("about.whats_new"),
      });
  });
  // An account that already follows feeds doesn't need the first-run hints.
  createEffect(() => {
    if (!welcomeDone() && (library.data?.subscriptions.length ?? 0) > 0) setWelcomeDone(true);
  });
  return null;
}
