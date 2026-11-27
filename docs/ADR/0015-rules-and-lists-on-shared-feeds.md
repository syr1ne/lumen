# ADR 0015: Rules, smart folders and lists on shared feeds

> Superseded in part by [ADR 0017](0017-remove-lists-and-smart-folders.md): lists and smart folders were removed; the rules decisions stand.

- Status: accepted
- Date: 2026-11-27
- Builds on: [ADR 0007](0007-rules-and-collections.md) (legacy rules and
  collections), [ADR 0014](0014-rebuild-architecture.md)

## Context

In the legacy build every entry belonged to one library, so a rule could
change an entry directly: hide it, rewrite its text, mark it read. In the
rebuild a feed and its entries are stored once and shared by everyone who
follows the feed (ADR 0014). One person's rule must not change what another
person sees.

## Decisions

- **Rules are per user and act on that user's state.** Mark read, star,
  read later and hide write `entry_states` rows for the rule's owner only.
  Hiding sets `hidden_at`: the entry leaves that user's lists and unread
  counts but still opens by id, with a way to show it again.
- **Rewrites are applied when serving, never stored.** The shared entry
  keeps the feed's text; the API applies the user's rewrite rules (Rust
  `regex`, linear time, size-capped) to titles and content it returns to
  that user, and sanitises rewritten HTML again. Consequence: search finds
  the original text, not the rewritten one.
- **Notify is a live event** (`notify`) shown in the app, capped at ten per
  user per refresh. Push and desktop notifications build on it in Phase 6.
- **Rules run on new entries** during the refresh, once per subscriber that
  has rules; "run on existing" applies only state actions to the newest
  5,000 entries in scope, so a backfill never notifies anyone.
- **Smart folders** keep the legacy approach (SQL narrows, the rules engine
  filters while scanning in timeline order, at most 5,000 rows per page),
  with a separate counts endpoint that says when a count is approximate.
- **Lists** are per user. A public list exposes the feeds' own titles and
  recent entries, never the owner's names for them or any read state, and
  answers private and unknown links identically. Following a public list
  subscribes to each feed (or use its RSS or OPML from any reader).
- **Dropped from legacy:** webhooks and integration actions, the "when
  starred" trigger, inboxes.

## Follow-ups

- A feed that stays in a public list after everyone unsubscribed is no
  longer refreshed (the scheduler refreshes followed feeds only).
- Mark all as read for a list or smart folder marks what the client has
  loaded; a server-side scope would be exact.
