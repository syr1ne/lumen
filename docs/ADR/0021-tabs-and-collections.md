# ADR 0021: The tabs and the sidebar's collections are one filter

- Status: accepted
- Date: 2026-11-28
- Amends: [ADR 0018](0018-categories-and-hidden-feeds.md) (categories and
  hidden feeds)

## Context

ADR 0018 made the six views a strip of tabs (All, then the categories) and
kept Starred, Read later, History and Highlights at the top of the sidebar,
outside the tabs. The two didn't affect each other: Starred showed every
starred entry from every category whichever tab was active, and the tab
stayed as it was. The owner asked (2026-11-28) for them to work as one
filter: the tab picks the category, the sidebar picks the collection, so
Starred on Articles is the starred articles, not the starred videos or
pictures.

## Decision

- **Everything.** The strip's first tab, "All", is called **Everything**.
- **The sidebar's All.** The collections section starts with **All**:
  every entry of the tab, with no collection. A category tab opens with
  All current; Starred, Read later, History and Highlights follow it.
- **Tab × collection.** On a category tab, a collection lists only that
  category's entries; on Everything, every category's, as before. Choosing
  another tab keeps the collection (Starred on Articles, then Videos, is
  the starred videos), and a feed or folder chosen in the sidebar still
  shows its category's tab. The keys `g s`, `g l`, `g h` and `g n` and the
  number keys follow the same rule.
- **Addresses.** A collection on Everything keeps its address (`/starred`,
  `/later`, `/history`, `/highlights`), so links and bookmarks keep their
  meaning; within a category it is `/view/<n>/<collection>`, e.g.
  `/view/0/starred`. The Hidden tab has no collections: its All is the
  hidden feeds' list, and its collection links lead to Everything's.
- **Layouts.** A category's collection uses that category's layout:
  starred videos are a grid with no reader column, and Pictures lists only
  entries with a picture, as on the tab itself.
- **The server.** `GET /api/v1/entries` already takes `view` with
  `starred`, `read_later` and `history`. `GET /api/v1/highlights` takes
  `view` too: only highlights in entries of the user's subscriptions of
  that category (an entry of a feed they no longer follow has no category
  and shows only on Everything). The Highlights view's feed filter lists
  that category's feeds.

## Consequences

- Clicking Starred on a category tab no longer shows every starred entry;
  Everything › Starred does.
- The tab strip's links depend on the open collection, and the sidebar's
  links on the tab.
- The Notifications category stays for now; the owner chose to leave it
  out of this change.
