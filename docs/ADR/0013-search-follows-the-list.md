# ADR 0013: Search follows the list on screen

- Status: accepted
- Date: 2026-11-26

## Context

The search box searched the whole library wherever it was used. Searching while
a feed (say xyz.com), a folder (xyz.com and abc.com), Starred, Read later or
History was open still returned matches from everywhere. The owner asked for
search to cover only the list on screen, with the whole library one deliberate
step away: open Everything, then search.

## Decisions

- **The list is the scope.** A search narrows the open list (`source`) instead
  of replacing it, so the sidebar keeps the feed or folder selected and Escape,
  or an empty search, returns to that list rather than to All. Everything
  searches the whole library. All articles searches the articles view,
  respecting "Hide from timeline", exactly as the list shows it.
- **Same narrowing as the list, on the server.** `GET /api/search` and
  `GET /api/ai/semantic/search` take the parameters of `GET /api/entries`
  (`feed_id`, `folder_id` with sub-folders, `view`, `list_id`, `inbox_id`,
  `smart_id`, `filter`). The database applies them with the same code that
  builds the timeline (`Db::push_listing`), so a search can't see entries
  that the list doesn't. With none of them, the whole library is searched, so
  existing clients (the CLI, AI tools, chat mentions) behave as before.
- **The list's own toggles don't apply.** Unread-only, sort and the Shorts
  filter are hidden while results are shown (results are ranked by relevance),
  so they don't silently filter the results either.
- **Smart folders** are evaluated by the rules engine, not SQL, so the engine
  resolves them to their newest 500 matching members, which are then ranked.
  For search by meaning, the folder's newest 500 entries are the candidates.
- **Addresses.** A search is part of the list's address:
  `/articles/feed/3/search/rust`, `/starred/search/rust`,
  `/everything/search/rust`. Older `/search/{q}` links search All articles.
  The address is parsed from the end, so search words such as "entry" or
  "search" can't be mistaken for its parts.
- **What follows from that.** Mark all as read (Shift+A) marks only the
  results shown, as smart folders already did, never the whole feed behind
  them. New entries arriving over the event stream don't reload or interrupt
  results. ⌘K offers "Search {list} for …" first and "Search everything for
  …" second, and a search with no matches in a list offers "Search
  everything".
- **Hardening.** Search text is capped at 500 characters (refused by the
  server, trimmed by the web app). It still reaches SQLite only as a quoted
  FTS5 query in a bound parameter, and every scope is also limited to the
  signed-in user's entries.
