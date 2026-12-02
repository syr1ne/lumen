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
  fetch_failed: "error.fetch_failed",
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
};

export function errorText(e: unknown): string {
  if (e instanceof ApiError) {
    const key = BY_CODE[e.code];
    if (key) return t(key);
    const withDetail = WITH_DETAIL[e.code];
    if (withDetail) return t(withDetail, { detail: e.message || e.code });
    // Validation messages (422) are specific; the detail is the server's
    // (English) text inside a translated sentence.
    if (e.status === 422 && e.message) return t("error.invalid", { detail: e.message });
  }
  return t("error.generic");
}
