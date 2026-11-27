# ADR 0016: Page to feed on shared feeds

- Status: accepted
- Date: 2026-11-27
- Builds on: [ADR 0014](0014-rebuild-architecture.md) (feeds are stored once),
  [ADR 0015](0015-rules-and-lists-on-shared-feeds.md)

## Context

Legacy "page to feed" (`scrape.rs`) turned a web page without a feed into
entries with CSS selectors. Its selectors lived in the feed's settings, which
worked because every feed belonged to one library. In the rebuild a feed row
and its entries are shared by everyone who follows the same address, and the
refresher fetches each row once. Two people can point different selectors at
the same page and expect different entries, so the page address alone can't
be the feed's key, and one person's selectors must never change what another
person sees.

## Decisions

- **The selectors are part of the feed's identity.** A page-to-feed feed is a
  normal `feeds` row whose URL is `scrape://<hash>`, the hash being SHA-256 of
  the page address and the (trimmed) configuration. Its page and
  configuration live in `feed_scrapes` (migration 0011), one row per feed,
  written once and never changed. People who scrape the same page the same
  way share one feed and its entries, like any other feed; different
  selectors are a different feed.
- **No editing in place.** Changing the selectors means following the page
  again with the new ones (a new feed) and unsubscribing from the old one.
  Editing a shared row would change other people's entries.
- **Only through its own endpoint.** `POST /api/v1/scrape/subscribe` takes the
  page and configuration; `scrape://` addresses are refused by
  `POST /api/v1/subscriptions` and OPML import. Undoing an unsubscribe can
  follow a `scrape://` address again while its feed row exists.
- **Same pipeline, same limits.** The refresher fetches the page through the
  SSRF guard (conditional GET, at most 5 MB, the per-host limit), runs the
  selectors on a blocking thread and stores the items like feed entries:
  bodies are sanitised, links are `http(s)` only, at most 100 items a page.
  Per-feed intervals, pausing, rules and full text work as for any feed. A
  configuration that stops matching fails like a broken feed, with the reason
  in `last_error`.
- **Checked before use.** Selectors must parse, attribute names are plain
  names, the encoding must be a known label and each selector is at most 300
  characters. Previews (`POST /api/v1/scrape/preview`) store nothing and count
  against the per-account fetch limit with the other previews.
- **Lumen only.** OPML exports (yours and public lists') leave page-to-feed
  feeds out: other readers can't fetch `scrape://`.

## Consequences

- No per-user configuration table: the configuration is visible only to the
  people who already follow that exact feed, who sent the same selectors.
- A public list can contain a page-to-feed feed; following the list follows
  it, but its OPML doesn't list it, and the list page shows its `scrape://`
  address.
