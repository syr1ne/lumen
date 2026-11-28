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
  the starred videos). The keys `g s`, `g l`, `g h` and `g n` and the
  number keys follow the same rule.
- **The tab stays.** A feed or folder chosen in the sidebar keeps the tab
  it was chosen on when that tab holds it: Everything holds every feed and
  folder, a category tab its own (this replaces ADR 0018's "choosing a
  feed or a folder shows its category's tab"). Opened from elsewhere
  (the command palette on another category's tab), it shows its
  category's tab. It still opens in its category's layout. A category's
  name in the Everything sidebar opens and closes its group; only the tab
  strip switches categories.
- **Folders open from their name.** Folders have no chevron: the first
  click on a folder shows its entries and opens it, a click while its
  entries show closes it (and opens it again), and its icon is a folder
  drawn open or closed. On a phone the drawer stays open when the click
  opened the folder. Category groups on Everything keep their chevron.
- **Drag between categories.** On Everything a feed or folder dragged into
  another category's group (its header, a folder or next to a row) takes
  that category; a folder takes its subfolders and every feed inside
  along. It happens at once, with "Moved to Videos" and Undo (and ⌘Z). The
  server moves a folder and changes its category in one request:
  `PATCH /folders/{id}` with `parent_id` and `category` together
  (`Store::move_folder_to_category`, one transaction); a feed sends
  `folder_id` and `view_type` together.
- **Addresses.** A collection on Everything keeps its address (`/starred`,
  `/later`, `/history`, `/highlights`), so links and bookmarks keep their
  meaning; within a category it is `/view/<n>/<collection>`, e.g.
  `/view/0/starred`. The Hidden tab has no collections: its All is the
  hidden feeds' list, and its collection links lead to Everything's.
- **The sidebar on a category tab.** The tab already names the category,
  so its group has no header there: its folders and feeds stand under
  Subscriptions, always open. Everything keeps a header per category.
  Folders take the feed rows' size and font (a little bolder), and every
  row's chevron sits in an 18 px gutter, so a folder's icon lines up with
  the feeds beside it and with All and Starred.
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

- A list's first page now waits for this device's state change being sent
  at that moment (at most 1.5 s), so a star followed at once by Starred
  isn't missed: the narrower, per-category lists made that race visible.

- Clicking Starred on a category tab no longer shows every starred entry;
  Everything › Starred does.
- The tab strip's links depend on the open collection, and the sidebar's
  links on the tab.
- The Notifications category stays for now; the owner chose to leave it
  out of this change.
