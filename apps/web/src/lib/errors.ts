// Server error codes → translated text. The server's English `message` is a
// fallback for logs; people see these.

import { ApiError } from "../api/client";
import { type Key, t } from "../i18n";

const BY_CODE: Record<string, Key> = {
  network: "error.server_unreachable",
  offline: "error.offline",
  bad_credentials: "error.bad_credentials",
  wrong_password: "account.wrong_password",
  rate_limited: "error.rate_limited",
  username_taken: "error.username_taken",
  invalid_invite: "error.invalid_invite",
  already_subscribed: "error.already_subscribed",
  feed_limit: "error.feed_limit",
  rsshub_disabled: "error.rsshub_disabled",
  not_a_feed: "error.not_a_feed",
  not_found: "error.not_found",
  unauthorized: "error.unauthorized",
  forbidden: "error.forbidden",
  hidden_locked: "error.hidden_locked",
  internal: "error.internal",
};

/**
 * Codes whose message is a short explanation from elsewhere (RSSHub's own
 * words: "Instagram user @x not found"), put inside a translated sentence.
 */
const WITH_DETAIL: Record<string, Key> = {
  rsshub_not_found: "error.rsshub_not_found",
  rsshub_needs_setup: "error.rsshub_needs_setup",
  rsshub_failed: "error.rsshub_failed",
  rsshub_blocked: "error.rsshub_blocked",
};

/**
 * Codes whose translated line is followed, on a line of its own, by the
 * server's reason ("HTTP 403 Forbidden", RSSHub's own words), so a typo
 * can be told from a site that refuses Lumen.
 */
const WITH_REASON: Record<string, Key> = {
  fetch_failed: "error.fetch_failed",
};

/** Longest reason shown under a translated line. */
const REASON_MAX = 200;

/** The server's reason, on one line, without its "couldn't fetch it:" lead-in. */
function reason(message: string): string {
  const text = message
    .replace(/^couldn't fetch it:\s*/i, "")
    .replace(/\s+/g, " ")
    .trim();
  return text.length > REASON_MAX ? `${text.slice(0, REASON_MAX - 1)}…` : text;
}

export function errorText(e: unknown): string {
  if (e instanceof ApiError) {
    const key = BY_CODE[e.code];
    if (key) return t(key);
    const withDetail = WITH_DETAIL[e.code];
    if (withDetail) return t(withDetail, { detail: e.message || e.code });
    const withReason = WITH_REASON[e.code];
    if (withReason) {
      const why = reason(e.message);
      return why ? `${t(withReason)}\n${why}` : t(withReason);
    }
    // Validation messages (422) are specific; the detail is the server's
    // (English) text inside a translated sentence.
    if (e.status === 422 && e.message) return t("error.invalid", { detail: e.message });
  }
  return t("error.generic");
}
