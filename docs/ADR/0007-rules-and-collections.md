# ADR 0007: Rules, inboxes, lists and smart folders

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
