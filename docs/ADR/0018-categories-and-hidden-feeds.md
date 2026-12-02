# ADR 0018: Categories, per-category folders and hidden feeds

- Status: accepted
- Date: 2026-11-27
- Builds on: [ADR 0005](0005-views-and-media.md) (views and media),
  [ADR 0014](0014-rebuild-architecture.md), [ADR 0017](0017-remove-lists-and-smart-folders.md)

## Context

The owner reworked how the library is organised (2026-11-27):

- The six views (Articles, Social, Pictures, Videos, Audio, Notifications)
  sat in a strip of tabs, while the sidebar listed one tree of folders that
  mixed feeds of every view, and "All" was a sidebar row. Folders had a
  "default view for new feeds" only.
- "Hide from the All timelines" left a feed out of All but kept it
  everywhere else, which is not what people use it for: they want some
  feeds out of sight entirely, behind a password.
- Pictures and Videos used the three-pane layout of text lists, which
  wastes the reader column on a grid of tiles (Folo shows them full width).

## Decision

### Categories

- The views are called **categories** everywhere people see them. The
  server keeps the `view_type` field name.
- The tab strip is **All** (every feed that isn't hidden), then the six
  categories in the order and with the visibility people choose in
  Settings › Appearance. A category hidden there is hidden everywhere: in
  the strip and in the sidebar (its entries still count in All).
  Starred, Read later, History and Highlights stay at the top of the
  sidebar; they aren't tabs.
- The sidebar lists **category groups** under "Subscriptions", styled
  like its section headers. They open and close like folders and show
  unread counts; they can't be renamed or deleted, only hidden in
  Settings. The All tab lists every shown group; a category tab only its
  own. Choosing a feed or a folder shows its category's tab. Expand all,
  collapse all and New folder are on every tab; on All, the new-folder
  window asks which category (the last one chosen first).

### Folders belong to one category

- `folders.category` (0 to 5, required) replaces `folders.default_view`.
  A folder holds only feeds of its category; subfolders have their
  parent's. Deferred constraint triggers check it when a transaction
  commits (SQLSTATE `LU001`, mapped to 422), so a folder's category and its
  feeds can change together; the store refuses such changes first with a
  clearer message.
- Subscribing or moving a feed into a folder of another category is a 422.
  Changing a feed's category without naming a folder moves it out of a
  folder of another category, to the top level of its new category.
  Changing a top-level folder's category takes its subfolders and feeds
  along; a subfolder's can't change on its own.
- **Migration 0017** gives each existing top-level folder tree the category
  most of its feeds have; a tie goes to the first tied category (so no folder is left empty); a tree without feeds takes
  its default view, else Articles. Every feed of another category moves to
  a copy of its folder path in its own category (same name, place and
  settings; made once per category and reused), so a folder of articles and
  videos becomes two folders with the same name.
- OPML import makes the file's folders per category in the same way, as
  the feeds inside need them.

### The add-feed window

The category comes above the folder. Its select has the six categories and
**All categories**: with a category, the folder select lists that
category's folders; with All, every folder (grouped by category), and the
chosen folder decides the category; with All and no folder, the feed takes
the category the preview suggests (Articles without one). It starts on the
current tab's category, or the suggestion on the All tab. The "hide from
All" checkbox is replaced by **Hide**.

### Hidden feeds

- `subscriptions.hidden` and `folders.hidden` replace `hide_from_all`
  (migration 0017 sets `hidden` where `hide_from_all` was true). A hidden
  folder hides its subfolders and every feed inside. Feeds and folders are
  hidden from the add-feed window or their menu (Hide); Unhide is offered
  only while unlocked.
- **The server enforces it.** Unless the session unlocked hidden feeds,
  they are left out of every answer: the library, entries (All, the
  categories, starred, read later, history, search), single entries and
  what hangs off them (highlights, playback, full text, transcripts are
  404), unread counts (and so the tray and Dock badge), mark-read, stats,
  refresh, the playback and highlight listings, the OPML and feed previews,
  the OPML and data exports; changes to hidden feeds or folders are 404.
  Rules' "notify me" (live and push) never fires for a hidden feed, locked
  or not: a notification can't know whether the screen showing it is
  unlocked.
- **Unlocking** is per session: `POST /api/v1/account/hidden/unlock` with a
  password marks the session unlocked (`sessions.hidden_until`) until
  `POST /api/v1/account/hidden/lock`, sign-out (the session ends) or ten
  minutes without a request: each authenticated request while unlocked
  starts the window again, and an expired one is locked on the server. A
  client flag is never trusted. Wrong passwords count against the sign-in
  rate limits.
- **The password** is the account password by default. The owner can set a
  separate one in Settings › Account › Hidden feeds (stored with the same
  Argon2id hasher, at least 10 characters), change it or remove it (back
  to the account password); each change needs the password that unlocks
  them now and locks every other session.
- **The Hidden tab.** While unlocked, a Hidden tab follows the categories
  in the strip, with a lock button (since ADR 0021, in the sidebar's foot). Its sidebar lists the hidden feeds by
  category, with the folders they are in, in the same groups. Hidden
  entries appear only there (`GET /entries?hidden_feeds=true`), never in
  All or the category tabs, even while unlocked. A hidden feed opens in its
  category's layout. While locked, the only trace is the way to unlock
  them: a lock cell at the end of the strip and the Settings section.
- **The client** locks after ten minutes without input, keeps the server's
  window open while someone is active, and forgets every query that could
  hold hidden data when they lock. A new tab or a restarted app starts
  locked unless the tab that unlocked them is still open. The service
  worker never keeps an answer that may hold hidden feeds
  (`x-lumen-hidden: unlocked`, or asked with `hidden_feeds` /
  `include_hidden`). The data and OPML exports include hidden feeds only
  when asked (`include_hidden`), which needs an unlocked session.

### Pictures and Videos

In the Pictures and Videos categories, and for a feed or folder of either
(hidden ones too), the grid takes the whole area beside the sidebar; there
is no reader column in any layout. A picture opens the lightbox with its
title, feed, star, read later, original page and full entry; a video plays
in the lightbox's player; the full entry opens in quick look over the grid,
which keeps its scroll position.

### Social

Social works the same way, as in Folo (owner request, 2026-11-27): no
reader column; the posts are one centred column (at most 680px) read
whole in the list, with the author's picture (else the feed's) and name,
the time, the text ("Show more" when long) and the pictures (one keeps its
shape; two to four in a 16:9 grid). The actions (star, read later, read,
quick look, original) show at the post's corner on hover, and under it on
touch screens; the name opens the full entry in quick look over the list.
The other categories keep the three-pane layout.

## Consequences

- `hide_from_all` and `default_view` are gone from the API (subscriptions,
  folders, bulk `set_hide_from_all`, restore snapshots) and the database.
  `hidden`, `category`, bulk `set_hidden`, `include_hidden`,
  `hidden_feeds` and the `/account/hidden` routes are new. The data
  export's version is 3.
- Existing mixed folders are split by the migration; people see a folder
  name once per category it held.
- A feed hidden only through "hide from All" before the upgrade becomes
  hidden: it vanishes until unlocked.
- A hidden feed's address still counts as followed when subscribing to it
  again while locked (409), and the feed preview says it isn't followed:
  the subscription itself can't be denied without letting a duplicate in.
- Live events never carry hidden feeds' titles or entries; since lu-c7j a
  session with them locked doesn't get events naming a hidden feed or its
  entries at all (the stream is filtered per session).
- Opening Lumen in a second tab while another holds hidden feeds unlocked
  shares that unlock (the cookie session is the same); a new run of the app
  after the last tab closed starts locked.
