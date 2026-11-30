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

### Tabs remember where they were left

The owner asked (2026-11-28) for each tab to come back where it was left:

- A category tab, and the Hidden tab, remember the feed or folder last
  chosen in them; choosing the tab again opens it. Its All (the sidebar's
  All, or clicking the tab already open) forgets it. Everything always
  opens on All, and the collections don't change what is remembered (an
  open collection still carries over to the next tab, as above).
- A remembered feed or folder that is gone, hidden, shown again or now in
  another category isn't opened: the tab opens on All.
- Choosing a tab opens that tab, even from Everything on the feed it was
  left on (fixed 2026-11-30: it showed the feed inside Everything). The
  strip's cell and its key put the chosen tab in the history state
  (`state.ts` `tabNavigation`, `tabFromState`), which the reader trusts
  over "the tab it was chosen on"; when only the tab changes (the feed is
  already open), the history step is replaced, so Back still leaves it.
  Sidebar links carry none: a feed chosen in Everything's sidebar stays on
  Everything.
- The open tab is kept too, so a reload stays in it instead of falling
  back to Everything.
- Both live in sessionStorage (`features/layout/memory.ts`): this browser
  tab only, kept across a reload, never synced. The Hidden tab's is
  forgotten when hidden feeds lock.

### The Hidden tab works like Everything

The owner asked (2026-11-28) for the Hidden tab to behave as Everything
does, listing only the categories that hold hidden feeds:

- **Its collections.** Its sidebar has All, Starred, Read later, History
  and Highlights of the hidden feeds only (`/hidden/starred`, …; entries
  with `hidden_feeds=true`). `GET /highlights?hidden_feeds=true` lists
  hidden feeds' highlights (unlocked only, 403 `hidden_locked` otherwise),
  and without it the list leaves them out, unlocked or not, as entry lists
  always did. A feed shown again joins the regular lists.
- **Its groups and drags.** Category names open and close their group,
  and feeds and folders drag as on Everything, between categories too.
  What moves stays hidden: a row that would leave every hidden folder
  without its own mark gets one in the same change (a feed in the same
  request as its move; a folder before it moves). Only hidden rows drag:
  a folder shown there only for the hidden feeds inside would take its
  other feeds along. Undo takes the mark off again only once the row is
  back inside its hidden folder.
- **The lock** moves from the tab strip to the sidebar's foot, in place
  of Import and export (still in Settings › Library and the palette):
  a closed lock asks for the password and opens the Hidden tab; unlocked,
  an open lock on the accent colour locks them again.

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
