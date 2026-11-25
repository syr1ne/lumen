# ADR 0007: Milestone 4: rules, collections, notifications, integrations and sources

- Status: accepted
- Date: 2026-11-25

## Rules

- **Stored in the existing `actions` table** with a new `trigger` column (`new_entry` or `starred`). Scope (all or a folder subtree), conditions (OR of AND groups) and operations are JSON columns, typed in `lumen-types::rules`.
- **Compiled once, cached per trigger.** Regexes are compiled when rules load; the cache is cleared on any rule change. Invalid rules can't be saved (the same validator runs in the API and the editor's test), and a broken row is skipped with a warning rather than failing ingest.
- **Where they run.** Rewrites change incoming entries *before* they're stored, so search and dedupe see the rewritten text. Everything else runs on newly inserted entries: state changes in one transaction, full text through the job queue, notifications stored and pushed over SSE, webhooks as queued jobs with retries. "When starred" rules run in the background after `POST /api/entries/state`. "Run on existing" applies only state changes (read, star, read later, hide, open mode, full text) to the newest 5,000 entries; notifications, webhooks and rewrites are for new entries only, so a backfill can't spam anyone.
- **Hide keeps the entry.** Blocked entries get `hidden = 1`: they never appear in lists or counts and aren't announced as new, but stay searchable and can be un-hidden by editing the rule and running it again later.
- **Open modes.** "Fetch full text" and "Open the website" set `entries.open_mode`; the reader applies it once per entry per session so the user can switch back.
- **Concurrency.** `updated_at` doubles as the version. A save with a stale version gets 409; the editor offers "Load the latest" or "Save mine anyway" (which omits the version).
- **Webhook payload** is `{entry, feed, view}` with `view` as the numeric view, matching the shape other readers use, so existing receivers work.

## Inboxes

- Each inbox has a random 192-bit secret, sent as `X-Lumen-Secret` (or a Bearer token) and compared in constant time. Unknown handles and wrong secrets both answer 401, so handles can't be discovered.
- Items are sanitised like feed HTML (plain text becomes paragraphs), deduplicated by `guid` (or URL, or a hash), and go through the same rules as feed entries.
- Inbox entries can be deleted; feed entries can't, because the next refresh would bring them back (hide them with a rule instead).
- The email side (IMAP polling) is a separate step.

## Lists and public pages

- A list is a set of feed ids across folders with its own timeline (`list_id` on `/api/entries`, `Scope::List`) and unread count.
- Public pages are opt-in per list and read-only: an HTML page with Open Graph tags plus RSS, JSON Feed and OPML, rendered server-side with everything escaped. They are the only pages besides inbox webhooks meant to bypass a reverse proxy's login; the README shows how to expose just those paths.
- Following someone else's public list means subscribing to its RSS (one feed) or importing its OPML. There are no remote list subscriptions with sync, since there's no shared service between Lumen instances.

## Smart folders

- Saved queries: unread only, age, view, folder subtree and full-text words narrow the SQL; rule conditions (which may include regexes) are then evaluated in Rust with the rules engine. Pages are filled by scanning in timeline order (at most 5,000 rows per request), so paging stays keyset-based. A full page may report a next cursor whose page turns out empty.

## Web bundle

The rules editor and the collection dialogs pushed the first-load bundle past the 600 KB budget. With the user's agreement the budget is now 800 KB (docs/PERFORMANCE.md); splitting can be revisited in M7.

## Notification channels and secrets

- **Stored credentials are encrypted** (AES-256-GCM, random nonce per value). The key is `DATA_DIR/secret.key`, created on first start with mode 0600, or `LUMEN_SECRET_KEY`. It lives outside the database, so a copied `lumen.db` doesn't reveal tokens. The API never returns secrets; forms show "saved (type to replace)".
- **Channels:** ntfy, Gotify, Telegram, a generic webhook, and Web Push per browser. Delivery runs in background tasks; each channel keeps its last success or error, and "Send test" reports problems directly.
- **Web Push is implemented in-house** (RFC 8291 `aes128gcm` encryption, RFC 8292 VAPID with ES256) on the RustCrypto crates, to keep the static musl build free of OpenSSL and avoid a third-party push relay. The VAPID key pair is generated once and stored encrypted. A 404/410 from the push service disables that browser's channel. Encryption is tested with a receiver-side round trip using the RFC's example keys; delivery through a real browser push service can't be tested offline.

## Integrations

- One catalogue in `lumen-types` (fields, which are secret, which are required) drives the server's validation and the settings forms, so adding a service is one table entry plus its sender.
- Senders run on the server with the media HTTP client and a 25-second timeout; errors name the service and hint at the usual cause (token, address). When a service returns a link to the saved item, the toast offers "View".
- Obsidian and URL-scheme custom integrations are rendered on the server but opened by the browser (the server can't launch apps). Writing straight into an Obsidian vault folder comes with the desktop app (M6).
- Custom HTTP templates escape placeholders for their position: percent-encoding in URLs, JSON string escaping in JSON bodies, newlines removed in headers. `javascript:`, `data:`, `vbscript:` and `file:` schemes are refused.

## Sources: RSSHub, page to feed, email

- **RSSHub instances:** the primary instance plus an ordered list of fallbacks, each with an optional access key. RSSHub feeds are stored by route, so subscribing and every refresh try the instances in order. Addresses with credentials, a query or a fragment are refused (the key has its own field).
- **Route catalogue:** downloaded from the primary instance's `/api/namespace`, parsed into a flat list (parameters from the path plus their metadata), cached in memory for 12 hours and searched on the server, because the full list is several megabytes.
- **Page to feed** stores its CSS selectors in the feed's settings and runs them on every refresh in place of the feed parser. Charset comes from the setting, the `Content-Type` or the page's `<meta charset>`.
- **Email inboxes** poll IMAP over TLS (rustls with the platform certificate store) every 5 minutes, fetching by UID with UIDVALIDITY tracked. Messages go through the same path as webhook items. Plain IMAP is only allowed to localhost. A built-in SMTP listener is deliberately out of scope (decided with the project owner on 2026-11-25): it would expose a port to the internet and run a mail server inside Lumen. Mailbox polling covers newsletters; anyone who wants push delivery can point an email-to-webhook service at an inbox webhook.

## Spotlight and the feed manager

- Spotlight rules live in `UiSettings` and are applied in the browser with the native `RegExp`, which avoids shipping a regex engine in the WASM bundle. List rows render highlighted segments; HTML (social posts, the reader) is highlighted by wrapping matches in text nodes, skipping `code`, `pre`, `script` and `style`.
- The feed manager reads the tree plus `GET /api/feeds/stats` (entries, posts per week over 30 days, latest entry) and applies bulk operations through `POST /api/feeds/bulk`, which gained `set_interval`.

## Bundle size

M4's screens took the first-load bundle to about 793 KB gzipped, just under the 800 KB budget (CI allows 819,200 bytes). Before M5 the budget was raised to 1.2 MB (the alternative was code splitting with Leptos `#[lazy]`); see docs/PERFORMANCE.md.
