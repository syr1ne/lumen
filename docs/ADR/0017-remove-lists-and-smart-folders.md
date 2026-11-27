# ADR 0017: Remove lists and smart folders

- Status: accepted
- Date: 2026-11-27
- Supersedes in part: [ADR 0015](0015-rules-and-lists-on-shared-feeds.md)
  (its "Smart folders" and "Lists" decisions and follow-ups)

## Context

The rebuild ported legacy lists (named sets of feeds with their own
timeline, optionally public with a share link, an address of the owner's
choosing, a picture and RSS / JSON Feed / OPML output) and smart folders
(saved queries: SQL narrowing plus rule conditions, with their own timeline
and approximate counts). The owner decided on 2026-11-27 to remove both
features completely, everywhere in the application.

## Decision

Lists and smart folders are removed from the server, the database, the web
client, the desktop shell and the documentation. Rules stay: they are a
separate feature, and they keep the conditions, the scanning
(`Store::scan_entries`, newest first, by feed or folder) and the editor
that smart folders shared with them.

Removed:

- **API:** `/api/v1/lists…`, `/api/v1/public/lists…` (page, `feed.xml`,
  `feed.json`, `opml`, `subscribe`), `/api/v1/smart-folders…` (including
  `counts`) and the `/l/{slug}/{file}` short links; `list_id` and
  `smart_folder_id` on `GET /api/v1/entries`; the `list` scope of
  `POST /api/v1/entries/mark-read`; `lists` in `GET /api/v1/library`;
  lists and smart folders in the data export (its `version` is now 2).
- **Server internals:** the store's lists module and smart folder queries,
  the list filter, the RSS / JSON Feed writer (`lumen-core::syndication`,
  used only by public lists), mapping a list page's address to its OPML,
  the public-page rate limit, and the unauthenticated `/api/v1/public/`
  prefix (no route outside the fixed sign-in set is reachable without an
  account any more). The orphan-feed sweep no longer keeps feeds that are
  only in a list.
- **Database:** migration `0016_remove_lists_and_smart_folders.sql` drops
  `smart_folders`, `list_feeds` and `lists` (with their indexes, the
  `custom_slug` / `image_url` columns and their constraints). Earlier
  migrations are left as they ran.
- **Web:** the sidebar sections, their dialogs and menus, the public list
  page (`/l/:slug`), the `/smart/:id` and `/list/:id` routes and scope
  kinds, Discover's "Follow a list" tab, palette items and commands, the
  service worker's caching of smart folder answers, styles, locale keys and
  tests. Old `/list/…` and `/smart/…` addresses land on All.

## Consequences

- Data in lists and smart folders is deleted by the migration. People who
  want to keep a list's feeds should export OPML (or the data export)
  before upgrading.
- Public list links (`/l/…`) and their feeds stop working.
- `docs/LEGACY-PARITY.md` marks the lists and smart folders rows as
  excluded under this decision.
