// Leaving an account on this device: signing out, or after deleting it.
// One place, so Settings › Account and the command palette (and the
// desktop menu, through it) forget the same things in the same order.

import type { QueryClient } from "@tanstack/solid-query";
import { api, unwrap } from "../../api/client";
import { pushSubscription, turnOffPushHere } from "../../lib/notify";
import { dropStateQueue } from "../../lib/offline/sync";
import { clearCachedAccountData } from "../../lib/offline/worker";
import { stop } from "../media/player";
import { announceAccount } from "./account";

type Navigate = (path: string, options: { replace: boolean }) => void;

/** Forgets what this page and the service worker hold for the account. */
function forgetHere(qc: QueryClient): void {
  clearCachedAccountData();
  qc.clear();
}

/**
 * Signs this device out. The episode playing closes first (its position is
 * saved while still signed in) and push stops while the server still knows
 * who asks; the cached answers are dropped after the session ended, so a
 * request that was still running can't leave a copy behind.
 */
export async function signOut(qc: QueryClient, navigate: Navigate): Promise<void> {
  stop();
  await turnOffPushHere().catch(() => {});
  clearCachedAccountData();
  await unwrap(api.POST("/api/v1/auth/logout")).catch(() => {});
  announceAccount(null);
  forgetHere(qc);
  navigate("/login", { replace: true });
}

/**
 * After the account was deleted: the session is gone, so only this device
 * is left to clean (the server dropped the push subscription and the
 * changes waiting to be sent have nowhere to go).
 */
export async function leaveDeletedAccount(
  qc: QueryClient,
  navigate: Navigate,
  userId: number,
): Promise<void> {
  stop();
  dropStateQueue(userId);
  announceAccount(null);
  await (await pushSubscription().catch(() => undefined))?.unsubscribe().catch(() => false);
  forgetHere(qc);
  navigate("/login", { replace: true });
}
