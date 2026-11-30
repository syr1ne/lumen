# Legacy feature parity

Every user-facing feature of the legacy frontend (`main`, tag `legacy-v0`) and its state on the rebuild. This is the checklist for the parity work: rows move to **present** as they land.

- **Legacy** = `origin/main`: `crates/web/src/**` (Leptos), `crates/web/sw.js`, `crates/desktop/**` (Tauri desktop + iOS), with `crates/web/src/api.rs` and the legacy server used only to understand behaviour.
- **Rebuild** = branch `rebuild` at commit `e947e77`: `apps/web/src/**`, `apps/desktop/src/**`, `apps/server/openapi.json`, `apps/web/locales/en.json`.
- **Batch B11 (push and offline)** moved the Phase 6 push, system-notification and offline-reading rows to present (instant first paint is partial: the tree paints from the device, the list and article still wait for the network). The ntfy, Gotify, Telegram and e-mail channels and channel secrets are excluded by the owner decision.
- **Batch B8 (accounts and admin)** moved the accounts/auth rows and most admin rows, including the Phase 6 user management, to present; the whole-database backup is excluded by the owner decision (`pg_dump` plus the per-user export).
- **Since this inventory:** the grid redesign (`f22183e`) added the view strip with per-view counts, the live/offline mark and the sidebar side toggle, so those three rows are now present. Batch B1 (keyboard and commands) moved 56 rows to present and updated the counts below. Batch B2 (timeline and views) moved 32 more to present (timeline, the commands that waited for its features, History, undo). Batch B4 (media) moved 44 rows to present (the player, transcripts, video, the lightbox, and their keys). Batch B3 (reader) moved 35 more (the reader's extras, quick look, the selection toolbar, the link warning, and their keys); the website view (`w`) is partial: it opens the browser, because both CSPs frame only video players.
- **Batch B13 (misc and the sweep)** moved 68 rows to present: legacy URL redirects, the crash screen, first-run hints, Settings › About, resizable panes, the reconnecting banner, error toasts, the entry right-click menu, lists in the feed menu, inline rename, re-fetch with a result, per-folder order and Pictures layout (migration 0015), compact notifications, card details, the reader's picture grid and the feed health list. Rows left are listed with their reasons in the rows themselves.
- **Owner decision 2026-11-27: lists and smart folders removed** ([ADR 0017](ADR/0017-remove-lists-and-smart-folders.md)). Their 42 rows (lists and public lists, smart folders, the sidebar sections, menus and palette items, following a shared list, the `/list/` and `/smart/` routes, `collections_changed`) moved to **excluded**, and the counts below were recounted. Rows that only mention lists or smart folders next to a feature that stays keep their status.
- **Owner decision 2026-11-27: categories and hidden feeds** ([ADR 0018](ADR/0018-categories-and-hidden-feeds.md)). The views are called categories; the strip is All, the categories, then Hidden while unlocked; every folder holds one category. "Hide from All" (feeds and folders, the add-feed checkbox) and a folder's "default view" are replaced by hidden feeds and the folder's category: those three rows moved to **excluded**, and the counts below were recounted. The view-filtered tree row moved from missing to present.
- **Statuses:**
  - **present**: the rebuild does it.
  - **partial**: the rebuild does part of it (the row says what's missing).
  - **missing**: not in the rebuild and no document drops it.
  - **excluded**: a blueprint or ADR line drops it (cited in the row). The drop list is `docs/REBUILD-BLUEPRINT.md:108-111`, repeated in `ADR 0014:53-54`; `ADR 0015:39-40` drops webhooks, integration actions, the "when starred" trigger and inboxes; ADR 0017 drops lists and smart folders.
  - **later (5)** or **later (6)**: blueprint §9 Phase 5 (AI, scheduled tasks, MCP, TTS; `REBUILD-BLUEPRINT.md:192-193`) or Phase 6 (push, offline cache, admin tools; `:194`).
  - **later (unscheduled)**: was drag-and-drop, which `docs/FEATURES.md` marked "later" with no phase; its four rows are now present (sidebar drag and drop, bead lu-aoh).
- **"Server on rebuild"** names the `/api/v1` endpoint that already supports a missing or partial row, says "no endpoint" when new API is needed, or says "n/a" / "client-only" when no server work is needed.
- **How "missing" was checked:** each claim was grepped in `apps/web/src`, `apps/desktop/src`, `apps/web/locales/en.json` and `apps/server/openapi.json` using synonyms. I re-checked a sample myself: Media Session, Vimeo, context menus, ErrorBoundary, IntersectionObserver, `navigator.share`, print, service worker, highlights, sort/history/undo, date groups and reading typography all have no hits.
- **Not in legacy, so no rows:** reading time (`git grep` for `reading.?time|min read` finds nothing) and swipe actions on list rows. The only touch swipe is in the lightbox (`components/media.rs:90-100`), which has its own row.
- **How rows are counted:** one row per user-facing capability. The keyboard section has one row per legacy command or binding even when the feature also has its own row elsewhere. A key is a separate thing to port: for example, full text has a reader button and the `f` key. Rows that the slice inventories listed twice were merged (94 dropped from 871).

## 1. Counts

| Status | Rows |
|---|---|
| present | 582 |
| partial | 16 |
| missing | 5 |
| excluded | 78 |
| later (Phase 5) | 94 |
| later (Phase 6) | 2 |
| **total** | **777** |

Leaving out excluded and later rows, the Phase 2-4 surface (plus the Phase 6 rows B8 and B11 ported, and drag and drop) is 603 rows: 582 present (97%), 16 partial (3%) and 5 missing (1%).

| Area | present | partial | missing | excluded | later |
|---|---|---|---|---|---|
| accounts/auth | 14 | – | – | – | – |
| sidebar/library (incl. feed manager, menus, edit dialogs) | 89 | 1 | – | 6 | 2 (5: 2) |
| subscribing & discovery | 32 | – | – | 4 | – |
| timeline/views | 62 | – | 1 | – | – |
| reader | 40 | 2 | – | – | – |
| media/player | 41 | 2 | – | – | – |
| search | 4 | – | 1 | – | – |
| rules/smart folders/collections | 41 | – | – | 40 | 2 (5) |
| highlights/annotations | 7 | – | – | – | – |
| AI | – | – | 1 | 1 | 80 (5) |
| notifications/push/offline (incl. live updates) | 25 | 3 | – | 8 | 2 (5) |
| settings/appearance | 32 | – | – | – | – |
| keyboard/commands/palette | 100 | 3 | – | 7 | 6 (5) |
| desktop shell | 31 | 1 | – | 2 | 1 (5) |
| integrations | – | – | – | 6 | – |
| admin | 17 | 3 | 2 | 1 | 2 (6) |
| misc (app shell, routing, onboarding, about, toasts) | 47 | 1 | – | 3 | 1 (5) |

**Server side of the 421 missing or partial rows (approximate, from the "Server on rebuild" column):**
- **About 104 need new API.** They are listed below.
- **About 94 already have the endpoint**, or the data is already in an existing response, so they are UI work only.
- **About 223 are client-only.** These are preferences, keys, menus and layout.

## Owner decisions (2026-11-27)

Port everything due in Phases 2-4 and Phase 6 now, in the grid redesign; AI (Phase 5) gets its button in place, disabled until Phase 5. For the items no document covered:

| Item | Decision |
|---|---|
| Highlights and notes | **Port** |
| Notification channels: ntfy, Gotify, Telegram, email | **Drop** (Web Push and desktop notifications only; webhooks stay excluded under ADR 0015) |
| AI podcast transcription | With **Phase 5** AI |
| Discovery tools: RSSHub route browser, page-to-feed scraping, OPML from a URL, add-feed and OPML import previews | **Port** |
| Server fetch settings in the UI (refresh, RSSHub and fallbacks, user agent, proxy, retention, image cache) | **Port** to Settings → Server, stored in the database; environment variables become the defaults |
| Custom public-list addresses | **Port** (superseded: lists were removed, see below) |
| Lists (including public lists) and smart folders | **Drop**: removed everywhere ([ADR 0017](ADR/0017-remove-lists-and-smart-folders.md)); rules stay |
| UI preferences | **Sync to the account**; theme override, phone layout side and custom CSS stay per device |
| Whole-database backup download | **Drop**: `pg_dump` for servers, plus the per-user export (Phase 6) |

## 2. Decisions the docs don't cover yet

These are legacy features that are neither kept nor dropped by the blueprint or the ADRs. I counted them as **missing**, but each one needs an owner decision.

1. **Highlights and notes** (7 rows; legacy `highlights.rs`, `reader.rs:613-697`). This was a full feature with server CRUD in legacy. **Decided: port. Done (B10).**
2. **Notification channels:** ntfy, Gotify, Telegram, email (`channels.rs:281-297`), plus a recent-notifications list. Blueprint §4 keeps only "Web Push (VAPID) … desktop notifications". I counted the webhook channel as excluded under ADR 0015:39-40, which is a judgment call.
3. **AI transcription of podcasts** (`reader.rs:457-476`). It isn't on the Phase 5 list ("summaries, translation, chat, semantic search … scheduled tasks, MCP, TTS"), so it is unscheduled.
4. **Discovery tools:**
   - the RSSHub route browser (`discover.rs`);
   - page-to-feed scraping (`scrape.rs`);
   - OPML import from a URL;
   - the add-feed preview;
   - the OPML import preview with selection.

   The blueprint keeps "discovery" without detail. None of these has an endpoint.
5. **Server fetch settings in the UI:** refresh intervals, RSSHub instance and fallbacks, user agent, proxy, retention, image cache. These are environment variables in the rebuild (`apps/server/README.md:39-46`). Retention and RSSHub fallbacks don't exist at all.
6. **Custom public-list slugs** (`collections.rs:412-418`). The rebuild only issues unguessable links (`docs/ARCHITECTURE.md:100`). Nothing explicitly drops custom slugs.
7. **UI preferences synced to the account** (legacy `PUT /api/settings/ui`). Rebuild preferences are per device (`apps/web/src/lib/prefs.ts`). Many of the missing settings rows are cheap if per-device is the intended design, and this needs deciding before they are ported.
8. **Whole-database backup download** (`settings.rs:1007-1011`). I counted it as later (6), admin tools, but blueprint §2 suggests `pg_dump` instead, so it may be dropped.

## 3. Biggest gaps by area (Phase 2-4 scope)

- **Library:**
  - no feed manager (16 rows: stats, filters, bulk move/view/interval/pause/unsubscribe);
  - no right-click menus or multi-select;
  - no expand/collapse-all, subscription sort, group-by-site or hide-read-feeds;
  - no folder/feed settings beyond name/folder/view: refresh interval, pause, full text on arrival, hide from All, folder icon/colour/default view/sort;
  - no refresh for a folder or for everything;
  - no undo for unsubscribe/delete or for mark-all.
- **Timeline (batch B2 closed most of this):**
  - no per-folder sort or pictures-layout overrides (folders have no such settings);
  - Notifications use the plain article row; no picture quick look, audio progress, video hover preview or blurhash;
  - no right-click entry menu.
- **Reader (batches B7 and B3 closed most of this):** left are the website view inside the reader (needs `frame-src` opened to every site: an owner decision), the Social layout and the Pictures / Social image grids in the reader, and highlights (done, batch B10).
- **Media (batch B4 closed most of this):** left are the list play cover with artwork, blurhash placeholders (the server never fills `blurhash`), the "+N" image grid, merging media items into an entry's gallery and hiding broken list images.
- **Settings:** the 24 appearance and reading settings landed with the preferences sync (batch B7). Left: the theme command's system-aware toggle and number keys following the view tab order (both in the keyboard batch's files) and the feed health list.
- **Keyboard (batch B1 closed most of this):**
  - the commands still missing wait for their features: feed manager, discover, move to folder, refresh all (no endpoint); copy link / title, share, print, find, quick look and the gallery key landed with batch B3, and `w` opens the browser;
  - `r` asks the server to fetch only in a feed or folder (no refresh-all endpoint).
- **Desktop:**
  - no native app menu (Settings `⌘,`, Add Feed `⌘N`, Refresh All, Reload, Always on Top, Help);
  - no tray "Refresh all";
  - **Start-at-login doesn't start hidden** (no `--hidden`);
  - no background update check;
  - no option to turn off the dock badge.
- **Accounts:** ~~no change-email, no delete-own-account, no API-token creation UI, and session user agents aren't turned into readable names.~~ **Done (B8).**

## 4. New API the missing and partial rows would need

Grouped from the "Server on rebuild" column; none of these exist in `apps/server/openapi.json`.

- **Entries:**
  - ~~a sort parameter; a read-history scope; `mark-read` returning ids with a list scope and above / below bounds~~ (done in B2: `order`, `history`, `ids`, `list`, `older_than` / `newer_than`);
  - search snippets;
  - playback position and played state.
- **Refresh (done in B5 and B13):** ~~refresh for a folder or for everything~~ (`POST /refresh`); ~~a cache-bypassing re-fetch that returns a result~~ (`?force=true` and the `feed_refreshed` event).
- **Subscription fields:** refresh interval, paused, fetch full text on arrival, hide from All, mute notifications (B11). Per-feed AI is Phase 5.
- **Folder fields:** icon, colour, default view, sort, interval, full text, hide from All, pictures layout (sort and pictures layout done in B13, migration 0015). Also a delete-folder-and-feeds mode, and (optionally) a server-side collapsed state.
- **Library:** feed stats (posts per week, latest entry) and bulk subscription operations.
- **Discovery (done in batch B6):** `POST /discover/preview`, `GET /rsshub/routes`, `POST /opml/preview` (file or URL) and `POST /opml/import` (include list), `GET /opml` options (folder, layout, rsshub), `POST /scrape/preview` and `/scrape/subscribe`.
- **Account:** ~~change email, delete own account, create an API token~~ (done, B8); account language is the synced UI language (B7). (The UI-settings resource exists now: `GET/PUT /api/v1/account/preferences`.)
- **Admin:** ~~fetch, RSSHub and retention settings in the API; RSSHub fallbacks; a retention job; an image disk cache.~~ **Done (B8):** `GET/PUT /api/v1/admin/settings/fetch`, `POST /api/v1/admin/image-cache/clear`.
- **Content:**
  - ~~highlights CRUD~~ (done, B10: `/api/v1/entries/{id}/highlights`, `/api/v1/highlights`);
  - a download option on the image proxy;
  - filling the `blurhash` that `parse.rs` declares but never sets;
  - ~~list image and JSON Feed;~~
  - ~~smart-folder search words;~~
  - ~~rule actions "fetch full text" and "open website instead";~~
  - ~~a rule test over recent entries ("matches N of the last M");~~
  - ~~rules import and export~~ (done in B9: `POST /rules/preview`, `GET /rules/export`, `POST /rules/import`, `PUT /lists/{id}/address`, `/public/lists/{slug}/feed.json`).
- **Notifications (if kept):** channel CRUD and a notifications history.

## 5. Improvement opportunities

Places where the legacy feature was weak and the port can do better. Most items cite the legacy code; a few also note a regression already in the rebuild.

1. **Undo restores stale snapshots.** Mark-all and mark above/below put back a list cloned before the action (`state.rs:1379, 1409, 1555, 1588`), which overwrites reads and stars made in between. Have `mark-read` return the changed ids and unmark only those. **Done (B2).**
2. **Deferred deletes can be lost.** Unsubscribe and folder delete committed only after a 6 s timer (`state.rs:497-504`), so closing the tab dropped them silently. Commit at once and restore on undo.
3. **Mark above/below mixes two orders.** The client goes by list index, the server by `published_at` (`state.rs:1541-1562`). Use the server's cursor key, `(sort_at, id)`. **Done (B2):** `older_than` / `newer_than` name the anchor entry and the server compares keys.
4. **Busy flags are cleared before the request finishes,** so a double click runs the action twice:
   - bulk feed actions (`feed_manager.rs:170-173`);
   - run rule on existing (`rules.rs:215-216`);
   - scrape follow (`scrape.rs:61`);
   - mailbox save (`collections.rs:705`).
5. **`window.confirm` and `window.prompt` are used everywhere**, and they fail in some web views:
   - `rules.rs` (×6) and `collections.rs` (×3);
   - the admin password prompt shows the new password as plain text (`auth.rs:480`). **Fixed (B8):** the server makes the password and it is shown once (`features/settings/Users.tsx`).

   The rebuild's `confirmAction` is the right replacement. It should also cover "run on existing" and "discard unsaved rule edits", which the rebuild currently skips. **Done for rules (B9):** run on existing and discarding rule edits ask with `confirmAction`.
6. **The condition editor needs typed inputs.** Legacy offered dropdowns for view and status, number inputs, and only the operators that apply to each field (`rules.rs:627-662`). The rebuild offers all 7 operators and a text box for every field (`ConditionEditor.tsx:78-90`), so mistakes only show up as a 422 on save. Port the typed inputs. **Done (B9):** per-field operators and inputs (`features/rules/conditions.ts`), and the live preview shows the server's reason (regexes are checked by Rust's engine) next to the row.
7. **Highlight anchoring is O(H·N·M)** (`highlights.rs:62-124`). If highlights return, build the normalized text buffer once. **Done (B10):** `features/highlights/anchor.ts` indexes the text once per pass, tries the stored offset first and searches with the native `indexOf`; marking is one sweep (500 highlights over a 2,000-paragraph article in the tests).
8. **The selection toolbar only reacts to `mouseup`** (`reader.rs:866`), so keyboard and touch selections never get it. Copy toasts also claim success without awaiting the clipboard (`util.rs:143-147`). **Fixed (B3):** it follows `selectionchange` (settling after pointer-up), sits after the text so Tab reaches it, goes below the selection on touch screens, and every copy toasts only once the clipboard accepted it.
9. **The external-link warning has gaps.** It only covers links in the article body (`reader.rs:254-266`), not the title, author or "Original post" links. Its state lives in a `thread_local`. **Fixed (B3):** one check (`features/reader/links.ts`) covers the body, title, author, the toolbar's and quick look's "Open the original" and `v` / `w`; the pending link is a signal.
10. **The offline queue loses data.** A 401 wipes queued read/star changes (`sw.js:106-108`), and any 4xx during replay drops the change (`sw.js:162`). The worker only serves the cached shell when `navigator.onLine` is false (`sw.js:216`). It should fall back to the cache whenever a fetch fails. Fix all three in Phase 6.
11. **Scheduled AI tasks store a fixed UTC offset** (`ai_settings.rs:721-724`), so they shift by an hour at DST. Store an IANA time zone. AI provider extra headers are stored in plain text, while MCP headers are encrypted (`ai_settings.rs:374` vs `:670`).
12. **Old bookmarks break.** Legacy URLs (`/pictures`, `/articles/feed/3/entry/42`, `…/search/x`; `router.rs:4-7`) now redirect to `/`. Add a small redirect for the legacy path forms. **Done (B13):** `features/layout/legacy.ts` maps them (with their search and open entry) to today's routes.
13. **Shortcut matching was hard-wired.**
    - `Shift+E` was advertised but never mapped (`commands.rs:498` vs `keys.rs`).
    - The palette listed every feed twice (`palette.rs:186-216, 405-424`).
    - Rebinding conflicts were saved anyway (`shortcuts.rs:176-185`).

    The rebuild's data-driven `ShortcutMatcher` (`shortcuts.ts`) is the right base. Add rebinding there, with swap/replace, and test that every registered key dispatches. **Done (B1):** one registry (`features/commands/registry.ts`), rebinding that never saves a clash, and a test that every binding dispatches.
14. **Custom CSS was synced to every device** (`appearance.rs:147-167`), so broken CSS broke all of them and "Reset this device" couldn't fix it. If custom CSS is ported, keep it per device or add a safe mode.
15. **A full-database backup downloaded over HTTP** (`settings.rs:1007-1011`) exported every account's data from the browser. Split it into `pg_dump` for whole-server backups and the per-user export planned for Phase 6. **Done (B8):** `GET /api/v1/account/export`; `pg_dump` in `apps/server/README.md`.
16. **The add-feed and OPML previews were better UX than the rebuild's blind subscribe or import.** Legacy showed entry count, posting rate and recent titles before following, and let you pick a subset of a 500-feed OPML file. A `preview` option on `POST /discover` and `POST /opml` would bring this back cheaply. **Done (B6):** `POST /discover/preview` and `POST /opml/preview` + `POST /opml/import` with an include list.
17. **Rebuild regressions found while comparing:**
    - **Mark all as read:** `Shift+A` uses `until = now` and does nothing in lists and smart folders, while the header button uses load time and handles both (`commands.ts:61-69` vs `Timeline.tsx:142-165`). **Fixed (B1):** both run one function.
    - **Browser history:** opening an entry pushes a history step (`state.ts:168`), so 20 presses of `j` need 20 presses of Back. Legacy replaced the step (`router.rs:182-190`). **Fixed (B1).**
    - **Theme toggle:** it flips only dark and light, so the first press does nothing for "system" users on a dark device (`commands.ts:79-83`; legacy `state.rs:162-175`). **Fixed (B1).**
    - **Palette and help keys:** `⌘K` and `?` can't close the dialogs they open, because `shortcuts.ts:87` drops every key while a dialog is open. **Fixed (B1):** a dialog's own toggle key gets through.
    - **Podcast position:** it is saved on a `% 5 === 0` check and never on pause or tab close, resume is set before metadata loads, and there is no audio `error` listener (`player.ts:44-76`). **Fixed (B4):** saved to the account on pause, seek, every 10 s and page hide; resume after `loadedmetadata`; error and buffering shown.
    - **Video:** an entry whose body already embeds a video gets a second player (`Reader.tsx:248-273`). **Fixed (B4):** `bodyHasVideo` (media.ts) skips the top player.
    - **Devices list:** it isn't refreshed after a password change signs the other devices out (`Account.tsx:57-67`). **Fixed (B8).**
    - **Smart folders:** edits made on another device don't refresh the smart-folder list, although the server sends `library_changed` (`events.ts:60-67`).
    - **New-entries pill:** it shows for a new entry in any feed, without a count, even though the event carries `feed_id` and `count` (`events.ts:72`). **Fixed (B2):** the pill counts arrivals for the list on screen since it loaded.
    - **Images:** favicons skip the image-proxy preference and have no `onError` fallback (`Sidebar.tsx:92-100`).
    - **Folder picker:** it offers a folder's own subfolders as its parent (`LibraryDialogs.tsx:389`).
    - **Crashes:** there is no ErrorBoundary or crash screen; legacy had one (`about.rs:257-288`). **Fixed (B13):** `components/CrashScreen.tsx` (Reload, Copy details, safe mode, Report).
18. **Improvements the rebuild already made; keep them:**
    - images are proxied before insertion (legacy contacted the original hosts first, `reader.rs:167-190`);
    - the reader body isn't re-rendered when an entry is starred or read;
    - social posts are virtualized;
    - smart-folder counts are shown, and marked when approximate;
    - shortcuts show the platform's modifier key;
    - the desktop token lives in the keychain and Rust holds the SSE stream for the badge;
    - tray labels are localized;
    - deep links that arrive before the page is ready are queued.

## 6. Inventory tables

Ordered as requested. "Legacy ref" paths are under `crates/web/src/` (or `crates/web/src/components/` for component files), or `crates/desktop/` for the desktop shell. Rebuild paths are under `apps/web/src/` unless they start with `apps/`.

### accounts/auth

Rows: present 14

#### Accounts

| Feature | Legacy ref | Status | Rebuild ref / what is missing | Server on rebuild |
|---|---|---|---|---|
| First-run setup screen: first account becomes admin ("Welcome to Lumen") | auth.rs:43-49, 95-108 | **present** | `features/auth/AuthPages.tsx:84-129` (SignUp in setup mode), `AuthGate.tsx:29-30` redirects to /signup when `setup_required` |  |
| Sign in with email + password, clear 401 message | auth.rs:72-91 | **present** | `AuthPages.tsx:33-82`; messages through `lib/errors.ts` |  |
| Sign up when the admin allows it, with "No account yet? / Have an account?" switch | auth.rs:144-152 | **present** | `AuthPages.tsx:74-78, 171-175`. The rebuild adds an invite code field for invite-only (`:160-165`) |  |
| New account: optional name, password + confirm, minimum-length hint | auth.rs:60-63, 114-135 | **present** | `AuthPages.tsx:94-97, 132-159` (10-character rule) |  |
| "Forgot your password? An admin can set a new one" note on sign-in | auth.rs:153-155 | **present** | `features/auth/AuthPages.tsx` (`auth.forgot_hint` under the form) |  |
| Sign-in screen in the device language before sign-in | i18n.rs:49-65, 87-91 | **present** | `i18n/index.ts:22-42` (saved locale, else `navigator.languages`) |  |
| Profile: edit display name | auth.rs:220-238, 293-297 | **present** | `features/settings/Account.tsx` `Profile` (`PATCH /api/v1/account`) |  |
| Change sign-in email (needs current password) | auth.rs:218-226, 298-307 | **present** | `features/settings/Account.tsx` `Email` (wrong password and taken email explained) | `POST /api/v1/account/email` |
| Sign out from Settings | auth.rs:23-30, 310 | **present** | `Account.tsx` `Leave` (also clears the query cache) |  |
| Change password; other sessions are signed out | auth.rs:239-256, 313-326 | **present** | `Account.tsx` `Password` (`POST /api/v1/account/password`); the rebuild adds a confirm field and refreshes the device list |  |
| Sessions list: browser and OS named from the user agent, "This session" badge, last used + created | auth.rs:161-191, 327-348 | **present** | `features/settings/Devices.tsx`, names from `lib/devices.ts` ("Chrome on macOS", "Lumen for Windows"; tested) | `GET /api/v1/account/sessions` |
| Sign out another session or revoke a token | auth.rs:271-278, 340-344 | **present** | `Devices.tsx` (`DELETE /api/v1/account/sessions/{id}`; revoking a token asks first) |  |
| Create a named API token for scripts, shown once, with Copy | auth.rs:257-270, 349-363 | **present** | `Devices.tsx` `NewToken` (name + password, shown once with Copy, listed apart under "API tokens"). Full access: the server has no scopes | `POST /api/v1/account/tokens` (session kind `token`, migration 0009) |
| Delete my account (password confirmation, deletes everything) | auth.rs:279-289, 365-378 | **present** | `Account.tsx` `Leave` (password, then `confirmAction`); the last admin is told to make another admin first | `POST /api/v1/account/delete` |

### sidebar/library

Rows: excluded 4, later-5 2, missing 1, partial 1, present 90

#### Tree, folders, feeds

| Feature | Legacy ref | Status | Rebuild ref / what is missing | Server on rebuild |
|---|---|---|---|---|
| Add-feed button in sidebar header (⌘N) | sidebar.rs:62-65 | **present** | features/library/Sidebar.tsx (button); keys `⌘N` and `n` (registry `app.add`) |  |
| Search/commands button in sidebar header (opens palette, ⌘K) | sidebar.rs:58-61 | **present** | Sidebar.tsx tool row: palette cell (grid redesign) | n/a (client) |
| View switcher (6 view tabs, icon, active state, view name label, number key in tooltip) | sidebar.rs:69-87; state.rs:1100-1121 `set_view` | **present** | The tab strip (`features/layout/Chrome.tsx` TabStrip: icon, label, active state, count, the number key in the tooltip): All, then the categories (the views, renamed by ADR 0018) in the chosen order, then Hidden while unlocked; `1`-`8` follow the strip's order (registry `view.tab1`…`view.tab8`). A feed or folder chosen in the sidebar shows its category's tab. Filtering the tree by view is its own row (below) | n/a |
| Per-view unread indicator on view tabs | sidebar.rs:72-81; state.rs:1974-1990 `unread_by_view` | **present** | Sidebar.tsx:176-181, 210 (shown as counts) |  |
| "All" = all entries of the current view, with view unread count | sidebar.rs:90-91; state.rs:934 | **present** | `/view/N` links with counts (Sidebar.tsx:204-213) |  |
| Starred / Read later collections | sidebar.rs:92-93; state.rs:940-941 | **present** | Sidebar.tsx:199-200; state.ts:59-62 |  |
| History collection (entries you read) | sidebar.rs:94; state.rs:942; timeline.rs:913 | **present** | `/history` (Sidebar.tsx nav row; layout/state.ts `history` scope), read entries most recently read first | `GET /api/v1/entries?history=true` |
| Everything (all views) with total unread count | sidebar.rs:95-96; state.rs:943 | **present** | The All tab `/` with its total (ADR 0018 moved it from the sidebar to the tab strip; the sidebar lists every category group there) |  |
| Lists in sidebar with unread counts; list timeline uses the list's view | state.rs:650-681, 825-828 | **excluded** | owner decision 2026-11-27: lists and smart folders removed (ADR 0017) | — |
| Smart folders in sidebar with unread counts | state.rs:650-681 | **excluded** | owner decision 2026-11-27: lists and smart folders removed (ADR 0017) | — |
| Inboxes (email) in sidebar / as a source | state.rs:32, 41, 674-677, 1130 | **excluded** | Blueprint §4 "Drop: email newsletters (IMAP, inbox webhooks)"; ADR 0015:39-40 "inboxes" |  |
| New folder (creates "New folder" and starts inline rename) | sidebar.rs:36-51, 102-104 | **present** | Different UX: NewFolderDialog with name + parent (Sidebar.tsx:264-273; LibraryDialogs.tsx:162-202) |  |
| Expand all / collapse all folders toggle (icon names next action; Shift+E / Shift+C) | sidebar.rs:105-122; state.rs:788-813 | **present** | features/library/Sidebar.tsx (Subscriptions header toggle names the next action) and the options menu (menus.ts `sidebarOptionsMenu`); `Shift+E`/`Shift+C` keys belong to the keyboard batch | n/a |
| Nested tree: folders, subfolders, feeds, indentation, ARIA tree roles/levels | sidebar.rs:126-135, 313-371 | **present** | Nested `<ul class="tree">` (Sidebar.tsx:121-168, 275-287); no `role=tree`/`treeitem`/`aria-level` semantics |  |
| Folder expand/collapse, saved on the server (follows you across devices) | state.rs:764-786 | **present** | `collapsedFolders` is a synced preference (lib/storage.ts `writePref`; B7 sync), so it follows you to other devices | `/api/v1/account/preferences` |
| Folder unread roll-up | state.rs:734-762, 1777-1784 | **present** | tree.ts:44-45 |  |
| View-filtered tree: only feeds of the current view, folders without such feeds hidden (empty folders shown), per-view folder counts | state.rs:1760-1784, 1876-1882, 1943-1955 | **present** | A category tab lists only its category's group (its folders, empty ones too, and feeds, with counts); every folder holds one category (ADR 0018; `features/library/Sidebar.tsx` `CategoryGroup`, `tree.ts` `categoryLibrary`) | `folders.category`, `view_type` |
| Feed favicon, proxied, with RSS-glyph fallback when it fails to load | sidebar.rs:227-229, 413-428 | **present** | features/library/Sidebar.tsx `Favicon`: `imageSrc()` (proxy preference) with an `onError` fallback to the RSS glyph | `GET /api/v1/proxy/image` exists |
| Failing-feed marker and tooltip ("Failing since {time} ago: {error}" / "Last refresh failed") | sidebar.rs:216-226, 326, 361 | **present** | Sidebar.tsx:89, 102-106 ("Last update failed: {error}"; no "since") |  |
| Unread count badges; setting to hide them (`show_unread_counts`) | sidebar.rs:194, 362, 402 | **present** | Sidebar options menu › Show unread counts (`showUnreadCounts`, synced; Sidebar.tsx `Count`, Chrome.tsx ViewStrip) (B13) | n/a |
| Subscription sort: manual, name A–Z / Z–A, most / fewest unread (folders and feeds) | state.rs:1786-1795, 1844-1867 | **present** | features/library/tree.ts `buildTree({sort})`: manual, name A–Z / Z–A, most / fewest unread, recently added; options menu, per device (sidebarState.ts) | n/a |
| Group feeds from the same website inside a folder (collapsible virtual group, "{n} feeds from {host}", summed unread) | state.rs:1894-1934; sidebar.rs:373-411 | **present** | features/library/tree.ts `groupBySite`, Sidebar.tsx `SiteGroupItem` (closed by default, summed unread) | n/a |
| Hide subscriptions/folders with nothing unread while "Unread" is on | state.rs:1791, 1830, 1881, 1950 | **present** | features/library/tree.ts `buildTree({hideRead})`: an options-menu toggle (not tied to the Unread filter); the open feed or folder stays visible | n/a |
| Click feed/folder opens its timeline; on phones it then shows the list | sidebar.rs:243-258; state.rs:1073-1075 | **present** | `<A href>` + `setDrawerOpen(false)` (Sidebar.tsx:85-91, 135-140) |  |
| Cmd/Ctrl-click multi-select of feeds/folders | sidebar.rs:244-251, 324 | **present** | features/library/Sidebar.tsx `selectOnClick` (⌘/Ctrl toggles, Shift selects a range), sidebarState.ts; a selection bar with Actions and Clear; Escape clears | `POST /api/v1/subscriptions/bulk` |
| Inline rename by double-click (Enter saves, Esc cancels, blur saves; empty feed name restores the feed's own title) | sidebar.rs:330, 356-360, 430-495 | **present** | Double-click a feed or folder (or Rename in its menu): Enter or leaving saves, Escape cancels, an empty feed name restores its own title (Sidebar.tsx `RenameField`, sidebarState `renaming`) (B13) | `PATCH /api/v1/subscriptions/{id}` (`title`), `PATCH /api/v1/folders/{id}` |
| Right-click context menu on feeds/folders (menu items live in overlays.rs, other slice) | sidebar.rs:296-303 | **present** | components/Menu.tsx (right-click, long-press, menu key / Shift+F10; roving focus; mirror-safe placement); features/library/menus.ts for feeds, folders, smart folders, lists and the selection | n/a |
| Drag and drop a feed/folder into a folder (middle of a folder row) | sidebar.rs:275-294, 507-525, 551-561 | **present** | features/library/dnd.ts `dropAt`/`planDrop`, Sidebar.tsx (mouse and trackpad; not in the Hidden tab). A folder of another category, or the folder itself or one inside it, takes no drop (as MoveDialog.tsx); a closed folder held over opens; shown at once, put back with the error if the server refuses (actions.ts `saveMoves`). The desktop app turns off Tauri's file-drop handler, which hid these drags from the page | `PATCH subscriptions/{id}` `folder_id` (bulk `move`), `PATCH folders/{id}` `parent_id` |
| Drag reorder before/after (top/bottom quarter), midpoint sort values | sidebar.rs:562-582, 600-636 | **present** | dnd.ts `zoneAt` (folder quarters, feed halves; a line before or after), `spread` (midpoints; feeds that share a sort value are renumbered). Only with the Manual sort; other sorts drop inside | `sort_order` on both PATCH bodies |
| Drag several selected items at once, keeping their order | sidebar.rs:260-273, 547-549 | **present** | dnd.ts `dragItems` (the selection in sidebar order), `planDrop` (rows inside a dragged folder move with it) | as above |
| "Drop here to move to the top level" zone | sidebar.rs:143-157 | **present** | Sidebar.tsx `root-drop` while dragging (each row's own category), and a category's header (that category's top level) | as above |
| Refuse moving a folder into itself or a subfolder (client message) | sidebar.rs:556-558, 572-575, 596-598; state.rs:2012-2016 | **present** | features/library/tree.ts `folderChoices(library, exclude)` leaves out the folder's whole subtree (edit dialog and MoveDialog.tsx); the server still refuses | server check exists |
| Empty-library hint with "add a feed" and "import OPML" links | sidebar.rs:136-142 | **present** | features/library/Sidebar.tsx: Add feed button and an Import OPML link to Settings → Library | `POST /api/v1/opml` exists |
| Keyboard tree cursor: feed/folder actions apply to the sidebar cursor, else the open feed/folder | state.rs:1674-1684; sidebar.rs:239, 254 | **present** | commands.ts `currentRow`: feed and folder commands (`e`, `o`, `⌘O`, `z`, `⌘⌫`) act on the sidebar cursor while the sidebar has the keyboard, else on the open feed or folder. |  |
| Unsubscribe with a 6-second undo window (row hidden at once, Undo/⌘Z cancels) | state.rs:479-505, 1602-1634 | **present** | features/library/actions.ts `unsubscribeWithUndo`: deleted at once, the toast's Undo re-subscribes with every setting (improvement §5 item 2) | `POST /api/v1/subscriptions/restore` |
| Leave the feed/folder's timeline when it's removed | state.rs:1608-1610, 1642-1644 | **present** | `navigate("/")` (LibraryDialogs.tsx:332, 408) |  |
| Delete folder with 6-second undo; choice "keep feeds" vs "delete feeds too" | state.rs:1636-1663 | **present** | features/library/actions.ts `deleteFolderWithUndo`: "Delete folder" (feeds to the top level) or "Delete folder and its feeds" (confirmed); Undo rebuilds the tree and puts the feeds back | `DELETE /api/v1/folders/{id}?unsubscribe=true`, `POST /api/v1/folders/restore` |
| Mark a feed or folder as read from the tree, "Marked {n} as read" with Undo | state.rs:1425-1462 | **present** | features/library/menus.ts → `markScopeRead` (features/timeline/actions.ts): "Marked {n} as read" with Undo, which marks exactly the returned ids unread | `POST /api/v1/entries/mark-read` returns `ids` |
| Refresh current feed / folder / everything, "Refreshing {n} feeds…" toast | state.rs:1464-1488 | **present** | features/library/actions.ts `refreshFeeds` / `refreshSubscription`: folder and feed menus, "Refresh everything" in the options menu, "Refreshing {n} feeds…" toast | `POST /api/v1/refresh` (202 with the count) |
| Re-fetch ignoring HTTP caches with result ("{n} new entries" / "Feed is up to date" / error) | state.rs:1803-1823 | **present** | Re-fetch (ignore cache) in the feed menu, the edit dialog, the palette and Settings › Library's feed health: `?force=true`, then a toast from the `feed_refreshed` event (library/actions.ts `refetchSubscription`) (B13) | `POST /api/v1/subscriptions/{id}/refresh?force=true` + `feed_refreshed` event |
| Coalesce bursts of live events into one tree reload | state.rs:709-723 | **present** | api/events.ts:58-75 (300 ms) |  |
| Library load failure reported (toast; offline flag) | state.rs:700-705 | **present** | features/library/Sidebar.tsx: an error line with Try again | n/a |

#### Feed manager

| Feature | Legacy ref | Status | Rebuild ref / what is missing | Server on rebuild |
|---|---|---|---|---|
| Feed manager dialog: every feed in one table (open from settings/palette; click a name to open its timeline) | feed_manager.rs:97-310, 290 | **present** | features/library/FeedManager.tsx (lazy-loaded): every subscription in a table; opened from the options menu and Settings → Library; a name opens its timeline | `GET /api/v1/library` |
| Text filter by name, address or folder; "{shown} of {total} feeds" | feed_manager.rs:115-128, 202-203, 306 | **present** | features/library/manager.ts `filterRows`, FeedManager.tsx | n/a |
| Sortable columns (feed, folder, view, added, per week, latest, status) with aria-sort | feed_manager.rs:137-161, 188-196, 265-271 | **present** | features/library/FeedManager.tsx (aria-sort), manager.ts | `GET /api/v1/subscriptions/stats` |
| Folder path column ("Parent › Child") | feed_manager.rs:39-59 | **present** | features/library/tree.ts `folderPath` | n/a |
| Feed stats: posts per week (30 days), latest entry | feed_manager.rs:106-113, 297-298 | **present** | features/library/manager.ts `managerRows`, FeedManager.tsx | `GET /api/v1/subscriptions/stats` |
| Row checkboxes, select-all-shown, "{n} selected" | feed_manager.rs:212-213, 258-264, 286-288 | **present** | features/library/FeedManager.tsx | n/a |
| Bulk move to folder / top level | feed_manager.rs:214-225 | **present** | features/library/FeedManager.tsx, MoveDialog.tsx | `POST /api/v1/subscriptions/bulk` `move` |
| Bulk change view | feed_manager.rs:226-233 | **present** | features/library/FeedManager.tsx | bulk `set_view` |
| Bulk refresh interval (Automatic, 15 min … 1 day) | feed_manager.rs:86-95, 234-242 | **present** | features/library/FeedManager.tsx (Automatic, 15 min … 1 day) | bulk `set_interval` |
| Bulk refresh now | feed_manager.rs:243 | **present** | features/library/FeedManager.tsx; selection menu | bulk `refresh` |
| Bulk pause / resume feeds | feed_manager.rs:244-245 | **present** | features/library/FeedManager.tsx; feed and selection menus | bulk `set_paused` |
| Bulk unsubscribe with confirmation ("Starred entries are kept") | feed_manager.rs:246-253 | **present** | features/library/FeedManager.tsx: confirmAction, then Undo in the toast | bulk `unsubscribe`, `POST /api/v1/subscriptions/restore` |
| Bulk result toast "{action}: {n} feeds" | feed_manager.rs:175-179 | **present** | features/library/FeedManager.tsx `run` (controls stay disabled until the server answers: improvement §5 item 4) | n/a |
| RSSHub chip on RSSHub feeds | feed_manager.rs:291 | **present** | features/library/FeedManager.tsx, LibraryDialogs.tsx (from the `rsshub://` address) | n/a |

#### Context menus and edit dialogs (overlays.rs, dialogs.rs)

| Feature | Legacy ref | Status | Rebuild ref / what is missing | Server on rebuild |
|---|---|---|---|---|
| Sidebar right-click menu, multi-selection: "{n} selected", Move to…, Mark all as read, Unsubscribe from N feeds | overlays.rs:68-93 | **present** | features/library/menus.ts `selectionMenu`: {n} selected, Move to…, Mark all as read, Refresh, Pause, Resume, Unsubscribe from N feeds (confirmed, with Undo) | `POST /api/v1/subscriptions/bulk` |
| Folder menu: Mark all as read | overlays.rs:97 | **present** | features/library/menus.ts `folderMenu` | `POST /api/v1/entries/mark-read` (folder) |
| Folder menu: Refresh (folder's feeds) | overlays.rs:98 | **present** | features/library/menus.ts `folderMenu` | `POST /api/v1/refresh` |
| Folder menu: Edit folder… | overlays.rs:99 | **present** | Pencil button, EditFolderDialog (LibraryDialogs.tsx:347-422) |  |
| Folder menu: Rename (inline in the tree) | overlays.rs:100 | **present** | menus.ts Rename → inline field (B13) | `PATCH /api/v1/folders/{id}` |
| Folder menu: New sub-folder (created, expanded, then inline rename) | overlays.rs:101-113 | **present** | features/library/menus.ts: opens New folder with the parent chosen, then expands it (a dialog instead of inline rename) | `POST /api/v1/folders` |
| Folder menu: Move to… | overlays.rs:114 | **present** | features/library/MoveDialog.tsx | PATCH folders |
| Feed menu: Mark all as read | overlays.rs:134 | **present** | features/library/menus.ts `feedMenu` |  |
| Feed menu: Refresh, and Re-fetch (ignore cache) | overlays.rs:135-136 | **present** | menus.ts "Refresh now" and "Re-fetch (ignore cache)" (with the result as a toast) (B13) | `POST /api/v1/subscriptions/{id}/refresh` (`force`) |
| Feed menu: Edit feed… | overlays.rs:137 | **present** | Pencil button, EditSubscriptionDialog (LibraryDialogs.tsx:204-345) |  |
| Feed menu: Rename (inline) | overlays.rs:138 | **present** | menus.ts Rename → inline field (B13) | `PATCH /api/v1/subscriptions/{id}` |
| Feed menu: Move to… | overlays.rs:139 | **present** | features/library/MoveDialog.tsx | PATCH subscriptions |
| Feed menu: Open website | overlays.rs:140 | **present** | features/library/menus.ts (through `safeUrl`) | data present in library |
| Feed menu: Open feed in browser | overlays.rs:141 | **present** | features/library/menus.ts (through `safeUrl`; not for `rsshub://`) |  |
| Feed menu: Copy feed URL (toast) | overlays.rs:142 | **present** | features/library/menus.ts `copyText` (the toast waits for the clipboard) | n/a |
| Feed menu: Copy feed ID (toast) | overlays.rs:143 | **present** | features/library/menus.ts | n/a |
| Feed menu: New list with this feed… (creates the list, then opens its editor) | overlays.rs:151-165 | **excluded** | owner decision 2026-11-27: lists and smart folders removed (ADR 0017) | — |
| Feed menu: Unsubscribe | overlays.rs:167 | **present** | features/library/menus.ts, with Undo |  |
| Entry right-click menu (Open, Quick look, Play/Pause episode, View images, Star, Read later, Mark read/unread, Save to…, AI Summarize/Translate/custom AI shortcuts, Mark above/below as read, Open in browser, Copy link, Copy title, Go to feed, Delete entry) | overlays.rs:180-273 | **present** | features/timeline/entryMenu.ts (B13): Open, Quick look, Play/Pause, View images, Star, Read later, Mark read/unread, Mark above/below as read, Open the original, Copy link, Copy title, Go to the feed. AI items wait for Phase 5; Save to and Delete entry went with inboxes (ADR 0015:39-40) | mark-above/below via `POST /api/v1/entries/state` |
| Go to feed from an entry | overlays.rs:248-250 | **present** | The reader's breadcrumb links the feed and its folders (reader/Article.tsx) | n/a |
| Modal shell: title, close button, backdrop click closes | overlays.rs:298-321 | **present** | Dialog.tsx:9-51, native `<dialog>` with focus trap |  |
| Edit feed: facts header (title, "Powered by RSSHub" chip, "Page to feed" chip, feed URL link, "Checked N ago", "moved from {url}", "Failing since {date}: {error}") | dialogs.rs:117-130 | **partial** | features/library/LibraryDialogs.tsx `FeedFacts`: address, RSSHub chip, "Page to feed" chip (B13), "Checked … ago", "Failing since {date}: {error}". No "moved from {url}": the server doesn't keep a feed's previous address | no previous-url field |
| Edit feed: custom name (placeholder is the feed's title) | dialogs.rs:132 | **present** | LibraryDialogs.tsx:254-257 |  |
| Edit feed: folder | dialogs.rs:133 | **present** | LibraryDialogs.tsx:258-261 |  |
| Edit feed: view | dialogs.rs:134-138 | **present** | LibraryDialogs.tsx:262-273 |  |
| Edit feed: refresh interval override (minutes; empty means automatic) | dialogs.rs:140-143 | **present** | features/library/LibraryDialogs.tsx `IntervalSelect` (presets; the inherit choice names the folder's value) | `refresh_interval_secs` on `PATCH /api/v1/subscriptions/{id}` |
| Edit feed: fetch full text for new entries (inherit / on / off) | dialogs.rs:144 | **present** | features/library/LibraryDialogs.tsx `TriState`; the refresh worker fetches it in the background (server/src/refresh.rs) | `full_text` |
| Edit feed: AI summary and AI translation (inherit / on / off) | dialogs.rs:145-146 | **later (5)** | Phase 5 | no endpoint |
| Edit feed: hide from the All timeline | dialogs.rs:147-148 | **excluded** | owner decision 2026-11-27: replaced by hidden feeds (ADR 0018: Hide / Unhide in the feed and folder menus, the Hidden tab, a server-enforced unlock) | `hidden` |
| Edit feed: mute notifications | dialogs.rs:149-150 | **present** | features/library/LibraryDialogs.tsx "Mute notifications from this feed"; the refresh skips notify (and push) for muted subscribers (server/src/refresh.rs); legacy stored the flag but never used it (B11) | `PATCH /api/v1/subscriptions/{id}` (`mute_notifications`) |
| Edit feed: pause refreshing | dialogs.rs:151-152 | **present** | features/library/LibraryDialogs.tsx; a pause mark in the sidebar | `paused`; the scheduler skips feeds every subscriber paused |
| Edit feed: Re-fetch and Unsubscribe buttons | dialogs.rs:153-157 | **present** | Refresh and Unsubscribe (with confirmation) (LibraryDialogs.tsx:291-337) |  |
| Edit folder: name and parent ("Inside", excluding its own sub-folders) | dialogs.rs:242-244, 31-49 | **present** | LibraryDialogs.tsx:383-390 (FolderSelect `exclude`) |  |
| Edit folder: emoji icon | dialogs.rs:243 | **present** | features/library/LibraryDialogs.tsx; shown in the sidebar | `icon` on `PATCH /api/v1/folders/{id}` |
| Edit folder: colour swatches (8 plus none) | dialogs.rs:165-167, 246-262 | **present** | features/library/LibraryDialogs.tsx `ColorSwatches` (radio inputs; colours are theme tokens in styles/library.css) | `color` |
| Edit folder: default view for new feeds (sub-folders inherit) | dialogs.rs:265-270 | **excluded** | owner decision 2026-11-27: replaced by the folder's category (ADR 0018): a folder holds only its category's feeds, subfolders have their parent's, and the add-feed window and the server take it from the folder | `category` |
| Edit folder: sort order (inherit / newest / oldest) | dialogs.rs:271-278 | **present** | LibraryDialogs.tsx `DisplaySelect` "Order of entries" (B13) | `entry_order` on folders (migration 0015) |
| Edit folder: refresh interval (inherits) | dialogs.rs:279-282 | **present** | features/library/LibraryDialogs.tsx | `refresh_interval_secs` (inherited) |
| Edit folder: fetch full text, hide from All (tri-state, inherited) | dialogs.rs:283, 286 | **present** | features/library/LibraryDialogs.tsx `TriState` (full text; hide from All became hiding the folder, ADR 0018) | `full_text` (inherited), `hidden` |
| Edit folder: AI summary / translation (tri-state) | dialogs.rs:284-285 | **later (5)** | Phase 5 | no endpoint |
| Edit folder: Pictures layout (inherit / masonry / square grid) | dialogs.rs:287-294 | **present** | LibraryDialogs.tsx `DisplaySelect` "Pictures layout" (B13) | `pictures_layout` on folders (migration 0015) |
| "Move to…" picker: filter folders, Top level, hides the moved folder's own sub-folders, moves several items, "Create and move" into a new folder, toast "Moved" | dialogs.rs:303-387 | **present** | features/library/MoveDialog.tsx: filter, top level, hides moved folders' subtrees, several items, "Create and move", "Moved {n}" toast | PATCH subscriptions/folders; `POST /api/v1/folders` |

### subscribing & discovery

Rows: excluded 3, present 33

#### Add feed, discover, OPML

| Feature | Legacy ref | Status | Rebuild ref / what is missing | Server on rebuild |
|---|---|---|---|---|
| Add feed: paste a site or feed URL, find its feeds | add_feed.rs:63-95 | **present** | `features/discover/AddFeed.tsx` `find` (`POST /api/v1/discover`; one feed goes straight to its preview) |  |
| Several feeds found: choose one | add_feed.rs:84-88, 151-164 | **present** | `features/discover/AddFeed.tsx` (a button per feed found, each opens its preview) |  |
| `rsshub://route` as the address | add_feed.rs:137, 148 | **present** | Server accepts it (`NewSubscriptionBody.url`); a clear error when RSSHub is off (`lib/errors.ts:15`) |  |
| Popular-site profiles map to feeds | (server side; not in these files) | **present** | Hint `locales/en.json:102`; server mapping (FEATURES.md:26) |  |
| A plain word searches RSSHub routes (opens Discover) | add_feed.rs:68-73 | **present** | `features/discover/AddFeed.tsx` `find` (`isSearchWord`, `features/discover/logic.ts`) opens Discover on the RSSHub tab with the word, when the server has an instance | `GET /api/v1/rsshub/routes` |
| Feed preview before following: image, title, site, entry count, about N a week, description, recent entries | add_feed.rs:47-61, 165-185 | **present** | `features/discover/AddFeed.tsx` (preview step: image, title, site, entry count, posts a week, description, 8 latest entries) | `POST /api/v1/discover/preview` (`lumen-api::discovery`; nothing stored) |
| "You already follow this feed" + Open it | add_feed.rs:186-192 | **present** | `AddFeed.tsx` (`subscribed_feed_id` → Open it) | `FeedPreview.subscribed_feed_id` |
| Custom name when subscribing | add_feed.rs:195-196 | **present** | Title field in the preview (`AddFeed.tsx`) | `POST /api/v1/subscriptions` `title` |
| Folder choice, preselecting the folder open in the sidebar | add_feed.rs:37-42, 197-206 | **changed** | `AddFeed.tsx`: new feeds start in no folder whatever is open (owner's choice, 2026-11-28); the folder can still be picked |  |
| View choice, defaulting to the view the feed suggests | add_feed.rs:53, 207-213 | **present** | The Category select above the folder (`features/discover/FollowFields.tsx`, ADR 0018): the tab's category, on All the suggested one (marked "suggested"); "All categories" lists every folder, and a folder then decides | `FeedPreview.suggested_view` (`lumen_core::suggest_view`) |
| Hide from the All timeline (still shown in the feed) | add_feed.rs:215-218 | **excluded** | owner decision 2026-11-27: replaced by the Hide toggle (hidden feeds, ADR 0018) in `AddFeed.tsx` and the page-to-feed follow | `POST /api/v1/subscriptions` `hidden` |
| After following: open the feed + "Following X" toast | add_feed.rs:116-123 | **present** | Navigates to `/feed/{id}` and toasts "Following {name}" (`AddFeed.tsx` `follow`) |  |
| Prefilled add-feed (from Discover / links) | add_feed.rs:97-102 | **present** | `features/layout/ui.ts` `addFeedInput`; desktop `feed:` / `lumen://` links (`App.tsx:66-83`); a prefilled address is looked up and previewed at once (`AddFeed.tsx`) |  |
| Discover dialog (RSSHub routes, follow a list, page to feed, inboxes tabs) | discover.rs:66-98 | **present** | `features/discover/Discover.tsx` (lazy): RSSHub routes, Follow a list, Page to feed; inboxes stay excluded; palette command `app.discover` |  |
| RSSHub route browser: search sites and routes (debounced) | discover.rs:101-134 | **present** | `Discover.tsx` `RsshubBrowser` (250 ms debounce) | `GET /api/v1/rsshub/routes` (catalogue cached 6 h per instance) |
| RSSHub route language filter (remembered) | discover.rs:26-33, 135-142 | **present** | `Discover.tsx`; remembered in the synced pref `discoverLang` (`lib/prefs.ts`) | `lang` query parameter |
| RSSHub category chips with counts, route count | discover.rs:148-161 | **present** | `Discover.tsx` (24 most common categories, "Routes: N, showing M") | `RouteSearch.categories`, `total` |
| Route parameter form: required / optional fields, option lists, defaults, descriptions, example, live `rsshub://` preview | discover.rs:35-64, 180-223 | **present** | `Discover.tsx` `RouteForm` + `fillRoute` (`features/discover/logic.ts`) | `RsshubRoute.params` |
| Route docs link + maintainers, "Preview and follow" | discover.rs:224-235 | **present** | `RouteForm` (docs link per category, maintainers; Preview and follow opens the add-feed preview) |  |
| "Browse RSSHub routes…" button in Settings > Feeds | settings.rs:794 | **present** | Settings › Library › Discover (`features/settings/LibrarySettings.tsx`), with "Page to feed…" |  |
| Follow a list by pasting its address: import all its feeds | discover.rs:240-276, 290-301 | **excluded** | owner decision 2026-11-27: lists and smart folders removed (ADR 0017) | — |
| Follow a list as one feed (its RSS) | discover.rs:277-287, 298-299 | **excluded** | owner decision 2026-11-27: lists and smart folders removed (ADR 0017) | — |
| Import an OPML file from a URL | discover.rs:252 (`api::fetch_opml`) | **present** | `OpmlImport.tsx` (address field in Settings › Library; Discover › Follow a list) | `POST /api/v1/opml/preview` `url` (5 MB cap, SSRF guard, rate limited) |
| Page to feed: CSS selectors (item, title, title attr, link, link attr, description, date, date attr, body HTML, encoding) | scrape.rs:15-35, 80-91 | **present** | Discover › Page to feed (`Discover.tsx` `PageToFeed`) | `lumen_core::scrape` (validated selectors, sanitised bodies, http(s) links, 100 items, 5 MB) |
| Page to feed: live preview of the items found | scrape.rs:36-45, 92-108 | **present** | `PageToFeed` Preview (first 30 items, count, page title) | `POST /api/v1/scrape/preview` (nothing stored) |
| Page to feed: follow the page | scrape.rs:46-72, 109-112 | **present** | `PageToFeed` follow form (name, folder, view); busy until the server answers (improvement §5 item 4) | `POST /api/v1/scrape/subscribe`: shared `scrape://` feed keyed by page and selectors, refreshed like any feed (ADR 0016, migration 0011) |
| Inboxes tab (webhook inboxes: list, manage, new) | discover.rs:82-93 | **excluded** | Blueprint §4 Drop "inbox webhooks" (REBUILD-BLUEPRINT.md:108); ADR 0015:39-40 "inboxes" |  |
| OPML import from a file | overlays.rs:383-413 (DataPanel in settings.rs:988) | **present** | `features/settings/LibrarySettings.tsx:18-41` (`POST /api/v1/opml`) |  |
| OPML import preview: tree, choose feeds (All / None / Matching filter), already-followed skipped, "N feeds, M new" | overlays.rs:415-499, 518-560 | **present** | `OpmlImport.tsx` (tree with per-folder checkboxes, All / None / Matching, filter; followed, repeated and unusable feeds marked and not choosable) | `POST /api/v1/opml/preview`, `POST /api/v1/opml/import` `include` |
| Import report | overlays.rs:430-434 | **present** | `LibrarySettings.tsx:42-59` (added / existing / failed list, more detail than legacy) |  |
| "How to export from another reader" guides | overlays.rs:463-466 | **present** | Settings › Library "How to export from another reader" (Feedly, Inoreader, NetNewsWire, Miniflux, FreshRSS); also `docs/MIGRATING.md` |  |
| Fetch the imported feeds in the background | overlays.rs:437 | **present** | Done by the server (MIGRATING.md:10-11) |  |
| OPML export (download) | overlays.rs:445-452, 512 | **present** | `LibrarySettings.tsx:60-82` (download link; the desktop app saves to Downloads) |  |
| Export structure: nested folders / one folder per view / no folders | overlays.rs:503-507 | **present** | Settings › Library export options (`LibrarySettings.tsx`, `features/discover/exportLink.ts`) | `GET /api/v1/opml?layout=folders|views|flat` |
| Write RSSHub routes as full URLs (toggle) | overlays.rs:508-511 | **present** | Settings › Library export options (on by default) | `GET /api/v1/opml?rsshub=url|route` |
| Export one folder (right-click a folder) | overlays.rs:513 | **present** | Folder menu › Export OPML (`features/library/menus.ts`); also the export options' folder choice; the desktop app saves to Downloads | `GET /api/v1/opml?folder={id}` |

### timeline/views

Rows: missing 1, present 62

#### Timeline and views

| Feature | Legacy ref | Status | Rebuild ref / what is missing | Server on rebuild |
|---|---|---|---|---|
| Pane title: name of the list (per-view "All articles", feed, folder, list, smart folder) | timeline.rs:45-86 | **present** | layout/state.ts:91-110; Timeline.tsx:183-187 |  |
| Title while searching: "“{query}” in {list}" | timeline.rs:88-94 | **present** | "“{q}” in {list}" (features/timeline/Timeline.tsx header) | |
| Layout per view: rows (Articles, Audio, Notifications), grid (Videos), grid or masonry (Pictures), flowing posts (Social) | timeline.rs:1-12, 104-119, 380-406 | **present** | Rows/grids/social cards and masonry Pictures (features/timeline/Timeline.tsx, Cards.tsx); Notifications are compact rows (Cards.tsx `Row compact`, B13) | n/a |
| Which layout: collections/search/Everything use rows; lists use their view; smart folders use their query's view; feeds/folders the current view | state.rs:817-848 | **present** | layout/state.ts `scopeView`: smart folders their query's view; a folder whose feeds are all one view uses that view, a mixed folder rows (`folderView`, B13). Legacy used the current view mode, which the rebuild's routes don't have | n/a |
| Virtualised list (only boxes near the viewport rendered) | timeline.rs:7-11, 160-252, 577-594 | **present** | TanStack Virtual (Timeline.tsx:97-110); Social is virtualised too (legacy wasn't) |  |
| Infinite scroll with keyset pages; duplicates dropped | timeline.rs:490-508; state.rs:1044-1071 | **present** | Timeline.tsx:112-121; queries.ts:64-84 |  |
| Stale page loads discarded when the list changes | state.rs:266-267, 968-1042 (`list_gen`) | **present** | Query keys per filter (Timeline.tsx:61-66) |  |
| Scroll back to top when the list is replaced | timeline.rs:441-450 | **present** | Timeline.tsx:122-129 |  |
| Keep the selected entry in view during keyboard navigation | timeline.rs:452-482 | **present** | Timeline.tsx:130-140 |  |
| Pane width measured (ResizeObserver); grid columns follow it | timeline.rs:144-149, 417-439 | **present** | Timeline.tsx:50-55, 75-83 |  |
| Date group headers (Today / Yesterday / weekday / date) in rows and Social; off during search (`group_by_date`) | timeline.rs:254-302, 408-415, 746-785 | **present** | features/timeline/grouping.ts `dayGroup` / `timelineItems`; virtualised headers in Timeline.tsx; setting + `timeline.group_date` command; History groups by read time | |
| Loading placeholder on first load (skeleton rows) | timeline.rs:736-740 | **present** | Spinner instead (Timeline.tsx:243-247) |  |
| Load failure shown | state.rs:1036-1039 | **present** | Inline error + Retry (Timeline.tsx:248-255) |  |
| Empty states: Starred ("Press S…"), Read later ("Press B…"), History, "All caught up.", no feeds ("Press ⌘K to add your first feed, or import an OPML file."), "No matches in {list}." | timeline.rs:897-922 | **present** | Per scope in features/timeline/Timeline.tsx `emptyText` (starred, read later, history, no feeds, all caught up, no matches) | |
| "Search everything" button when a list search finds nothing | timeline.rs:900-905, 926-930 | **present** | features/timeline/Timeline.tsx (empty search results outside All) | |
| Phone back button to subscriptions | timeline.rs:616-618 | **present** | Menu button opens the drawer (Timeline.tsx:175-182) |  |
| All / Unread filter, remembered | timeline.rs:647-651; state.rs:587-591 | **present** | Timeline.tsx:215-223; lib/prefs.ts:31 (per device) |  |
| Filter, sort, mark-all and refresh hidden in Starred/Read later/History/search | timeline.rs:596-602, 647 | **present** | Timeline.tsx:208-214 |  |
| Sort newest/oldest toggle (saved) | timeline.rs:603-608, 652-657; state.rs:959-960 | **present** | Header button and `timeline.sort` command; `sortOrder` pref (synced); hidden in collections and search | `GET /api/v1/entries?order=oldest` (keyset cursor both ways, smart folders too) |
| Per-folder sort override (also for feeds inside) | state.rs:604-620 | **present** | layout/state.ts `effectiveOrder`: the nearest folder's `entry_order` wins for it, its subfolders and the feeds inside; the sort button and command say when a folder decides (timeline/display.ts) (B13) | `entry_order` on folders (migration 0015) |
| Mark all as read button (Shift+A) for view/feed/folder/list/inbox | timeline.rs:666-668; state.rs:1123-1133, 1355-1423 | **present** | features/timeline/actions.ts `markAll`: server scope incl. lists, bounded by load time; smart folders and searches mark what is loaded | `POST /api/v1/entries/mark-read` (`list` scope) |
| Mark all in smart folders / search results marks what's loaded; "Already all read" toast | state.rs:1356-1373, 1392 | **present** | features/timeline/actions.ts `markAll` (loaded entries); "Already all read" toast | |
| "Marked {n} as read" toast with Undo (restores list and counts) | state.rs:1392-1416, 1572-1593 | **present** | features/timeline/actions.ts + lib/undo.ts: Undo marks exactly the ids the server returned unread (improvement §5.1) | `POST /api/v1/entries/mark-read` returns `ids` |
| Optimistic mark-all with rollback on failure | state.rs:1379-1384, 1417-1420 | **present** | features/timeline/actions.ts: loaded entries turn read at once; on failure the server's state is refetched | |
| Mark above / below as read (sort-aware, undo) | state.rs:1535-1600 | **present** | features/timeline/actions.ts `markRelative`, commands `entry.read_above` / `entry.read_below`; by the server's `(sort_at, id)` key, sort-aware (improvement §5.3), with Undo | `POST /api/v1/entries/mark-read` `newer_than` / `older_than` |
| Refresh button (R) for the current feed/folder/all | timeline.rs:669-671; state.rs:1464-1471 | **present** | Refresh button in the list's header and `r`: the feed, the folder (with subfolders) or every feed (library/actions.ts `refreshScope`) (B13) | `POST /api/v1/subscriptions/{id}/refresh`, `POST /api/v1/refresh` |
| "{n} new entries" pill that reloads the list | timeline.rs:696-700; state.rs:268, 1530-1533 | **present** | Counts `entries_added` events for the list on screen since it loaded (features/timeline/grouping.ts `newCount`); smart folders show it without a number | `entries_added` carries `feed_id` and `count` |
| Pictures: grid vs masonry toggle; folders can override | timeline.rs:627-631; state.rs:861-883 | **present** | Header toggle, setting and `timeline.masonry`; a folder's `pictures_layout` wins (timeline/display.ts `effectiveMasonry`) (B13) | `pictures_layout` on folders (migration 0015) |
| Pictures: images-only toggle (hide captions) | timeline.rs:632-637; views.rs:230-235 | **present** | Captions (title, feed, time) on tiles; "Pictures only" setting hides them (features/timeline/TimelineSettings.tsx) | |
| Videos: show/hide YouTube Shorts toggle, saved | timeline.rs:639-646; state.rs:593-602, 962-963 | **present** | Timeline.tsx:69-72, 197-207; prefs.ts:35 (client-side filter) |  |
| Article row: feed name, relative time (full date on hover), title (description fallback), excerpt, thumbnail | timeline.rs:787-895 | **present** | features/timeline/Cards.tsx (full date in the time's tooltip) | |
| Broken thumbnail hidden | timeline.rs:886-891 | **present** | features/timeline/Cards.tsx `onError` | |
| Starred and read-later flags on rows | timeline.rs:861-862 | **present** | features/timeline/Cards.tsx `Meta` | |
| Hover actions on rows: star (S), read later (B), mark read/unread (M) | views.rs:54-71; timeline.rs:892 | **present** | features/timeline/EntryActions.tsx on rows and tiles: shown on hover and keyboard focus, 36 px, labelled toggle buttons | `POST /api/v1/entries/state` |
| Right-click entry menu (items in overlays.rs, other slice) | views.rs:45-52 | **present** | features/timeline/entryMenu.ts on every list card (B13) | n/a |
| Mark read on hover after a delay (`mark_read_on_hover`, `hover_delay_ms`, real hover only) | timeline.rs:819-839 | **present** | features/timeline/Timeline.tsx (real mouse only; `markReadOnHover`, `hoverDelayMs` prefs) | |
| Mark read when scrolled past (`mark_read_on_scroll`), batched, counts adjusted | timeline.rs:510-575; state.rs:1490-1528 | **present** | features/timeline/Timeline.tsx sweep + grouping.ts `entriesToMark`, batched, counts adjusted (`markReadOnScroll`) | |
| Mark read once fully on screen in Social/Pictures (`mark_read_on_render`) | timeline.rs:510-575 | **present** | Same sweep (`markReadOnRender`) | |
| Click opens the entry in the reader | state.rs:885-895 | **present** | `state.open` → `?entry=` (Timeline.tsx:294; state.ts:168) |  |
| Audio row: play button on cover, duration, starred flag | views.rs:82-136 | **present** | Cards.tsx:38-94 |  |
| Audio row: "Played", progress bar, "{time} left" | views.rs:95-103, 125-131 | **present** | timeline/Cards.tsx `Row` (from media/playback.ts `playbackOf`, loaded with `GET /api/v1/playback`) |  |
| Notification row: compact, feed icon or bell, time on the right | views.rs:140-179 | **present** | Cards.tsx `Row compact`: feed icon (or a bell), title, feed, time at the end (B13) | n/a |
| Picture tile: first image, multi-image count badge, unread dot, caption (title, feed, time) | views.rs:186-246 | **present** | Cards.tsx PictureTile: image, count badge, unread dot, caption (title, feed, time; hidden with "pictures only") | n/a |
| Picture click opens the lightbox over the whole list's pictures; each slide marks its entry read | views.rs:206-215; state.rs:897-925 | **present** | `openStream` (media/gallery.tsx) from `PictureTile`; `LightboxHost` marks each slide's entry read |  |
| Picture tile buttons: star, quick look (P) | views.rs:236-243 | **present** | Star, read later, read and quick look on tiles and rows (EntryActions.tsx); `p` | `POST /api/v1/entries/state` |
| Blurhash placeholders while images load | views.rs:198-203, 224 | **missing** |  | not in schema (media items are untyped objects) |
| Video card: poster, play badge, duration badge, unread dot, star flag, title, feed, time | views.rs:253-321 | **present** | Cards.tsx VideoTile: poster, play badge, duration badge (`videoDurationOf`), star flag, title, feed, time (B13) | n/a |
| Video hover preview for direct files (`autoplay_video`, 450 ms delay) | views.rs:296-308 | **dropped** | Removed with the autoplay setting: a thumbnail click plays at once, and hovering loads nothing (lu-4o1) | n/a |
| Video thumbnail plays in the lightbox video stream; card body opens the entry | views.rs:279-295 | **present** | `VideoTile`: the poster opens the list's videos in the lightbox (`openStream`), the title opens the entry |  |
| Social card: avatar (author, else feed image) with initial fallback, author, feed name, time, unread dot | views.rs:360-440 | **present** | Cards.tsx:97-118 |  |
| Social: links inside posts open in a new tab instead of opening the entry | views.rs:342-358, 443 | **present** | `feedHtmlClick` (Cards.tsx:122) |  |
| Social: long posts clamped with Show more / Show less; auto-expand setting | views.rs:325-340, 397-399, 441, 447-451 | **present** | features/timeline/Cards.tsx `SocialCard` (Show more / Show less, kept while scrolling); `expandSocial` setting | |
| Social: media grid, or a video poster when there are no images | views.rs:452-455 | **present** | Cards.tsx SocialCard: up to 4 images ("+N" on the last) with the lightbox, or the video's poster when there are none (B13) | n/a |
| Social card actions: star, read later, read/unread, open in browser | views.rs:456-471 | **present** | features/timeline/EntryActions.tsx `bar` variant (star, read later, read, open original via `safeUrl`) | |
| Social card click opens the entry | views.rs:428 | **present** | `social-head` button (Cards.tsx:115-118) |  |
| Social post without content shows the escaped description | views.rs:383-396 | **present** | `textParagraph(summary)` (Cards.tsx:100-102) |  |

#### Entry state and navigation

| Feature | Legacy ref | Status | Rebuild ref / what is missing | Server on rebuild |
|---|---|---|---|---|
| Optimistic read/unread with rollback and error toast; feed, folder and total unread counts adjusted | state.rs:734-762, 1179-1213 | **present** | queries.ts:109-184 (rollback by refetch) |  |
| Optimistic star with rollback | state.rs:1215-1235 | **present** | queries.ts:164-184 |  |
| Read later with rollback; "Saved for later" toast | state.rs:1237-1260 | **present** | api/queries.ts `toggleEntryFlag`: optimistic, rolled back on error; "Saved for later" / "Removed from Read later" toasts (B13) | n/a |
| Mark read on open (setting) | state.rs:1268-1270 | **present** | Reader.tsx:70-79; prefs.ts:30; Appearance.tsx:85-92 |  |
| Prefetch the next entry when one opens | state.rs:1271-1279 | **present** | features/timeline/Timeline.tsx (prefetches the next entry's query) | |
| j/k next/previous with "Already at the first/last entry" toasts, loading more near the end | state.rs:1310-1347 | **present** | commands.ts `step` (the last-entry toast only when nothing more loads) | |
| Jump to first / last entry | state.rs:1349-1353 (used by commands.rs:88, 98) | **present** | `g g` / `Shift+G` (commands `entry.first` / `entry.last`). |  |

### reader

Rows: partial 2, present 40

#### Reader

| Feature | Legacy ref | Status | Rebuild ref / what is missing | Server on rebuild |
|---|---|---|---|---|
| Quick-look ("peek") reader in a modal, with Close (Esc) | reader.rs:113,301,331-336 | **present** | features/reader/QuickLook.tsx (lazy; hosts.tsx): `p` on the row under the pointer or focus (else the open entry), the eye button on rows and tiles, Esc or `p` closes, ← / → step through the list, "Open in the reader"; marks read with the "mark read on open" setting | client-only |
| Back-to-list button on phone layout | reader.rs:339-341 | **present** | features/reader/Reader.tsx:93-100 |  |
| Empty / loading states | reader.rs:303-306,838-846 | **present** | Reader.tsx:84-90,153-162 (empty text, spinner, error). The legacy key-hint line is gone (no behaviour) |  |
| Star toggle (S) | reader.rs:345-347 | **present** | Reader.tsx:114-123; key `s` commands.ts:50 |  |
| Read-later toggle (B) | reader.rs:348-350 | **present** | Reader.tsx:124-133; key `b` (registry `entry.later`) |  |
| Mark read / unread (M) | reader.rs:351-353 | **present** | Reader.tsx:104-113; key `m` commands.ts:49 |  |
| Full text from the website (F), toggle back, "Full text" badge in the meta line | reader.rs:355-358,424,565; commands.rs:240 | **present** | Reader.tsx toggle, spinner and error; `f` and the palette (registry `entry.full_text`); the "Full text" badge in the byline (reader/Article.tsx) | `POST /api/v1/entries/{id}/fulltext` exists |
| View the original website inside the reader (W), iframe with an "Open in browser" fallback note | reader.rs:359-364,412-422 | **partial** | `w` (registry `entry.website`) opens the page in the browser. Framing it would need the web and desktop CSPs' `frame-src` (and the desktop `on_navigation` list) opened to every site, which they deliberately limit to video players, so it is not framed: needs an owner decision | client-only |
| Image gallery button (I) / command, "No images in this entry" toast | reader.rs:98-110,365-369 | **present** | `i` (registry `entry.gallery`), the toolbar's gallery cell (hidden by default) and the toast; the article's pictures plus media items it doesn't show (reader/actions.ts `entrySlides`) | client-only |
| Previous / next entry toolbar buttons (← / →) | reader.rs:389-390 | **present** | Toolbar cells (hidden by default; Settings → Appearance → Reader toolbar) and the `←` / `→` keys (`reader.prev` / `reader.next`) | client-only |
| "Next entry →" button at the end of the article | reader.rs:599-601 | **present** | reader/Article.tsx `article-end` | client-only |
| Copy link (C) + "Link copied" toast | reader.rs:392-396; util.rs:143-147 | **present** | `c` / `⌘⇧C`; the toolbar's copy cell opens a menu (link, title, title and link, Markdown link); the toast waits for the clipboard (reader/actions.ts, media/share.ts) | client-only |
| Share (⌥⌘S): Web Share API, falling back to copy + toast | reader.rs:402-404; media.rs:344-357 | **present** | Toolbar cell and `⌥⌘S` (`entry.share`): `navigator.share`, else copy (reader/actions.ts `shareEntry`) | client-only |
| Open in browser (V); desktop opens the system browser | reader.rs:405-409; util.rs:149-158 | **present** | Reader.tsx:134-147; commands.ts:52-60; apps/desktop/src/main.rs:529-553 |  |
| Auto-hide the reader toolbar while scrolling down (setting) | reader.rs:122-123,330,504-513 | **present** | Settings → Appearance → Articles (`autoHideReaderToolbar`); Reader.tsx `onScroll` | client-only |
| Breadcrumb: folder path › feed, each clickable to open that source | reader.rs:28-44,515-522 | **present** | reader/Article.tsx `Breadcrumb` (folder path from the library, feed link; plain text for a feed no longer followed) | data in `GET /api/v1/library` (subscription.folder_id, folders) |
| Link's host name in the source line | reader.rs:523; util.rs:119-129 | **present** | reader/Article.tsx `Breadcrumb` (reader/extras.ts `hostOf`) | client-only |
| "via RSSHub" chip | reader.rs:524 | **present** | reader/Article.tsx `Breadcrumb` (subscription `url` starting `rsshub://`) | `GET /api/v1/library` |
| Title links to the original | reader.rs:552-558 | **present** | Reader.tsx:167-175 (checked with safeUrl) |  |
| Author linked to author_url; full date | reader.rs:559-566; util.rs:75-84 | **present** | reader/Article.tsx byline: `author_url` through `safeUrl` and the link warning. The API can't list an author's other entries, so the link goes to the author's page as legacy did | `author_url` in EntrySummary |
| Article `lang` attribute from the entry's language | reader.rs:431,514 | **present** | reader/Article.tsx (`lang` when it looks like a language tag) | `language` in `GET /api/v1/entries/{id}` |
| Categories shown as tags | reader.rs:594-596 | **present** | reader/Article.tsx `article-tags` | `categories` in `GET /api/v1/entries/{id}` |
| Social layout in the reader (large avatar, author, date, "Original post" link) | reader.rs:530-549 | **partial** | Social posts are read inline as timeline cards (timeline/Cards.tsx:97-137). The reader uses the article layout for every view | client-only |
| Article images go through the image proxy; original kept for the gallery | reader.rs:171-190 | **present** | media/article.ts:19-36. Better than legacy: rewritten before insertion |  |
| Lazy, async image loading | reader.rs:179-180 | **present** | article.ts:34-35 |  |
| Article links open in a new tab with noopener | reader.rs:191-201 | **present** | article.ts:63-67 (also checks scheme with safeUrl) |  |
| Confirm before opening links to other sites; "Always trust {host}"; trusted-domain list (setting) | reader.rs:254-266; reader_extras.rs:372-460 | **present** | reader/links.ts and the lazy LinkWarning.tsx; Settings → Appearance → Articles (`externalLinkWarning`, `trustedDomains`, synced). Better than legacy: it also covers the title, author, toolbar "Open the original", quick look and `v` / `w`, and its state is a signal rather than a thread-local | client-only |
| Strip inline styles unless "Render inline styles" is on | reader.rs:147,207-216 | **present** | Settings → Appearance → Articles, "Keep the feed's own styles" (`renderInlineStyles`, on by default as legacy); media/article.ts `prepareHtml` drops `style` when off | client-only |
| Syntax colouring of code blocks (setting) | reader_extras.rs:13-241; reader.rs:203-205 | **present** | reader/highlight.ts (legacy's language-agnostic colouring as DOM spans, loaded with the first article that has `<pre>`), styles/reader.css tokens for both themes; setting `codeHighlight` | client-only |
| Table of contents for articles with ≥3 h2/h3 headings | reader_extras.rs:243-306; reader.rs:206,589 | **present** | reader/Article.tsx `Toc`: a bar that stays at the top naming the current section, opening into the headings; the toolbar cell and the palette (`entry.toc`) toggle it | client-only |
| Find-in-page bar (⌘F in the desktop app), previous/next match | reader_extras.rs:308-370,389-400 | **present** | reader/FindBar.tsx: `⌘F` while the reader has the keyboard (`reader.find`), toolbar cell, palette; match count, Enter / Shift+Enter, Esc; matches painted with the CSS Custom Highlight API (no DOM changes) | client-only |
| Print / save as PDF (entry.print) | reader_extras.rs:464-473; commands.rs:262-267 | **present** | `⌘P` (`entry.print`), toolbar cell; styles/reader.css print stylesheet keeps only the article | client-only |
| Scroll back to the top when another entry opens | reader.rs:159-163 | **present** | Reader.tsx:73 |  |
| Selection toolbar: copy the selected text | reader.rs:861-907 | **present** | reader/SelectionBar.tsx (lazy, loaded by the first selection): follows `selectionchange`, so keyboard and touch selections get it too; placed below the selection on touch screens; toasts after the clipboard accepts | client-only |
| Selection toolbar: copy a link to the passage (`#:~:text=`) | reader.rs:950-962 | **present** | reader/SelectionBar.tsx; extras.ts `passageLink` (`start,end` for long passages) | client-only |
| Selection toolbar: quote card (themed PNG, downloaded) | reader.rs:908-917; reader_extras.rs:475-554 | **present** | reader/quoteCard.ts (lazy; theme colours from the CSS tokens); also "Quote" copies a Markdown quote with its source | client-only |
| Video at the top of the article (embed iframe or `<video>`), skipped when the body already embeds a video | reader.rs:440-443,526,767-786 | **present** | Reader.tsx `EntryMedia` (skipped when `bodyHasVideo`; never autoplays) |  |
| Pictures entries: gallery grid at the top, body images hidden | reader.rs:444-455,527 | **present** | reader/Article.tsx `EntryMedia`: a Pictures feed's entry shows its pictures as a grid on top and hides its text's own (media.ts `readerGallery`) (B13) | client-only |
| Social entries: grid of the images the post body doesn't already show | reader.rs:446-451,591 | **present** | reader/Article.tsx `EntryMedia`: the pictures the text doesn't already show, as a grid (media.ts `readerGallery`) (B13) | client-only |
| Podcast episode card: artwork with play cover, title, feed, date, duration, "Played" badge; Play / Pause / Resume / "Resume from m:ss" | reader.rs:788-836 | **present** | Reader.tsx `EpisodeCard` (artwork, duration, Played, Play / Pause / Resume / "Resume from m:ss"); title, feed and date are the article's own |  |
| Podcast tabs: "Show notes" / "Transcript" | reader.rs:125,570-575,583-592 | **present** | reader/Article.tsx tabs when an episode has a transcript | `GET /api/v1/entries/{id}/transcript` exists |
| Attachments list (name, MIME type, size, duration; play audio in the player, play video in the lightbox, download) | media.rs:428-506; reader.rs:593 | **present** | reader/Article.tsx `Attachments` (transcripts left out) | `attachments` in `GET /api/v1/entries/{id}` |

### media/player

Rows: partial 2, present 41

#### Podcast player

| Feature | Legacy ref | Status | Rebuild ref / what is missing | Server on rebuild |
|---|---|---|---|---|
| One app-wide `<audio>`, so playback continues while browsing | player.rs:1-3,42-48,65-172 | **present** | media/player.ts |  |
| Resume position saved on the server (resume on any device) | player.rs:294-341 (PUT `/api/entries/{id}/playback`) | **present** | media/playback.ts (`savePlayback`, `fetchPlayback`; a device copy for offline, sent again when back online); the per-device `positions` are imported once | `GET/PUT /api/v1/entries/{id}/playback`, `GET /api/v1/playback`, `POST /api/v1/playback/import` |
| Save the position on pause, tab close (pagehide), episode switch and every 15 s | player.rs:86-88,125,171,198 | **present** | player.ts: pause, seek, episode switch, every 10 s while playing (`SaveThrottle`), `pagehide` / hidden `visibilitychange` with `fetch` keepalive (the desktop shell uses its own transport) |  |
| Played / completed state (ended or <5 s left); finished episodes start over | player.rs:305-314,362 | **present** | player.ts `save` (ended or <5 s left), playback.ts `resumeAt`; "Played" in the reader and the Audio list |  |
| Playing an episode marks it read (mark-read-on-open setting) | player.rs:214-216 | **present** | player.ts `playEntry` |  |
| OS media controls (Media Session: play/pause, seek back/forward, seekto, metadata + artwork, playback state) | player.rs:404-492 | **present** | player.ts (also `stop` and the position state) |  |
| "Couldn't play this episode" error toast | player.rs:138-149 | **present** | player.ts `error` listener: a toast that opens the file, and the bar says so |  |
| Buffering indicator on the play button | player.rs:128-130; media.rs:673 | **present** | PlayerBar.tsx `Transport` (`waiting` / `playing`), and "Loading…" in the bar |  |
| Play/pause, back 10 s, forward 30 s | media.rs:664-680 | **present** | PlayerBar.tsx `Transport`; the amounts are settings (Settings → Appearance → Audio and video) |  |
| Seek bar with elapsed and remaining time | media.rs:642-662 | **present** | PlayerBar.tsx `Scrubber` |  |
| Playback speed cycle 1→1.25→1.5→1.75→2→0.75, saved to account settings | media.rs:631-640,697-700; player.rs:16,161-169,209-210 | **present** | `playerRate` (lib/prefs.ts, synced to the account) |  |
| Volume slider and mute, saved | media.rs:686-696; player.rs:150-157,161-169,272-276 | **present** | PlayerBar.tsx `PlayerExtras`; `playerVolume` synced (mute is per session, as legacy) |  |
| Download the episode | media.rs:701-705 | **present** | PlayerBar.tsx (`safeUrl`) |  |
| Corner mini player: artwork; title and art open the episode; feed name | media.rs:710-761 | **present** | The docked bar (PlayerBar.tsx): artwork, title and feed; a click opens the episode |  |
| Full-screen player (artwork, big controls, transcript side panel, "Show notes") | media.rs:763-798 | **present** | media/ExpandedPlayer.tsx (lazy, a modal `<dialog>`) |  |
| Close the player (saves the position, clears the media session) | player.rs:278-292 | **present** | player.ts `stop` |  |
| Play cover (artwork with a play/pause badge) in lists and the reader; cover is the first image or the feed logo | media.rs:800-828 | **present** | Cards.tsx `Row audio`: the play button is the episode's picture, else the feed's logo, with a play/pause badge; the reader's episode card shows the artwork (B13) | feed logo is `image` in `GET /api/v1/library` subscriptions |

#### Transcripts

| Feature | Legacy ref | Status | Rebuild ref / what is missing | Server on rebuild |
|---|---|---|---|---|
| Timed transcript: click a line to play from there; current line highlighted and kept in view | media.rs:508-627 | **present** | media/Transcript.tsx (lazy), with a Follow toggle, search within and Copy |  |
| "Current line" vs "Full transcript" modes (saved setting); line mode shows "Line n of N", "Play to follow along" | media.rs:539-597 | **present** | Transcript.tsx `LineView`; `transcriptMode` (synced; default Full) |  |
| Speaker name shown once per turn; 0.25 s lead so the line changes as the words start | media.rs:512-514,599-604 | **present** | Transcript.tsx `speakerTurns`, `cueAt` |  |
| Paragraph-only transcript fallback; error message | media.rs:560-562,621-623 | **present** | Transcript.tsx |  |

#### Video and embeds

| Feature | Legacy ref | Status | Rebuild ref / what is missing | Server on rebuild |
|---|---|---|---|---|
| YouTube embed via youtube-nocookie (watch, youtu.be, shorts, embed, live, `/v/`) | media.rs(lib):44-66 | **present** | media/media.ts `youtubeId`, `embedUrl` |  |
| Vimeo embed (`dnt=1`) | media.rs(lib):67-74 | **present** | media.ts `embedUrl` |  |
| Bilibili embed | media.rs(lib):75-80 | **present** | media.ts `embedUrl` (BV and av ids) |  |
| Video files detected by MIME type or extension (.mp4 .webm .mov .m4v .ogv), including attachments | media.rs(lib):84-137 | **present** | media.ts `isDirectVideo`, `videoOf` |  |
| Autoplay video setting (embed `autoplay=` param, `<video autoplay>`) | media.rs(lib):51; reader.rs:770-782 | **replaced** | No setting (lu-4o1): thumbnails (`openStream` videos) always autoplay; the reader and Quick Look never do |  |
| Video poster image | media.rs(lib):106-113 | **present** | media.ts `videoOf`; Reader.tsx, Lightbox.tsx |  |
| Videos view: poster with a play badge opens a lightbox player; browse every video in the list in the lightbox | media.rs:25-51,414-426 | **present** | Cards.tsx `VideoTile` → `openStream(…, "videos")` (media/gallery.tsx) |  |

#### Lightbox and galleries

| Feature | Legacy ref | Status | Rebuild ref / what is missing | Server on rebuild |
|---|---|---|---|---|
| Lightbox: counter, prev/next buttons, ← / →, Esc; zoom resets per slide | media.rs:64-160 | **present** | media/Lightbox.tsx (lazy; modal `<dialog>`, focus handled), hosted by gallery.tsx |  |
| Touch swipe to the next/previous slide | media.rs:90-100 | **present** | Lightbox.tsx pointer handlers, zoom.ts `swipeStep` |  |
| Caption (alt text / entry title) | media.rs:83,103; reader.rs:80 | **present** | article.ts `articleSlides` (alt, figure caption or title); entry titles for list slides |  |
| Zoom buttons (in, out, fit, % level) and + / − / 0 keys, up to 8×, 1.5× steps | media.rs:105-121,330-342; media.rs(lib):384-466 | **present** | Lightbox.tsx, zoom.ts |  |
| Gesture zoom: wheel/trackpad pinch at the pointer, touch pinch, double-click, drag to pan | media.rs:179-261,302-328 | **present** | Lightbox.tsx, zoom.ts `zoomAt`, `pan`, `wheelFactor` |  |
| Open the entry from the lightbox (quick look) | media.rs:122-127 | **present** | "Open entry" opens it in the reader (there is no quick look) |  |
| Open the original image | media.rs:128-130 | **present** | Lightbox.tsx |  |
| Download the image (through the proxy with `download=1`) | media.rs:53-60,131-135 | **present** | Lightbox.tsx (browsers; the desktop app opens the original) | `GET /api/v1/proxy/image?download=true` (Content-Disposition with a safe name) |
| Copy the image link / share the image | media.rs:136-142 | **present** | media/share.ts (Web Share, else copy) |  |
| Low-resolution preview first, then full size; blurhash placeholder; space reserved for the aspect ratio | media.rs:168-178,262-275; media.rs(lib):240-382 | **partial** | The preview (`preview_url`) shows first. No blurhash, no reserved aspect ratio | the server media item has a `blurhash` field but never fills it (apps/server/crates/core/src/parse.rs:106,120) |
| Load error with Retry (falls back to the preview) | media.rs:276-281 | **present** | Lightbox.tsx `ImageSlide` |  |
| Video and embed slides in the lightbox | media.rs:285-298 | **present** | Lightbox.tsx; gallery.tsx `videoSlides` |  |
| Entry gallery = article images + media items; skips tracking pixels (<48 px); de-duplicates | reader.rs:46-96 | **partial** | The `i` gallery merges them (reader/actions.ts `entrySlides`); clicking an article image still opens the article's pictures only (article.ts `articleSlides`) | client-only |
| Multi-image grid (≤4 tiles, "+N" on the last, aspect ratio) | media.rs:379-412 | **present** | Cards.tsx SocialCard: ≤4 tiles, "+N" over the last; PictureTile count badge; the reader's grid keeps each picture's aspect ratio when the feed gives it (B13) | client-only |
| Broken images hide themselves | media.rs:361-377 | **present** | List thumbnails, social images, video posters, play covers, the reader's grid and player artwork hide when they fail (Cards.tsx, Article.tsx) (B13) | client-only |

### search

Rows: missing 1, present 4

#### Search

| Feature | Legacy ref | Status | Rebuild ref / what is missing | Server on rebuild |
|---|---|---|---|---|
| Search box over the list (`/`; placeholder "Search in {list}" / "Search everything"; Esc clears and returns to the list) | timeline.rs:96-102, 675-694; state.rs:1077-1098 | **present** | Timeline.tsx:332-383 (debounced live search, generic placeholder, clear button) |  |
| Search follows the list on screen (ADR 0013) | state.rs:927-949, 975-979 | **present** | state.ts (a search narrows smart folders too, as legacy did; B9) | `GET /api/v1/entries?smart_folder_id=…&q=` |
| Search words trimmed and capped | state.rs:2005-2010 | **present** | state.ts:145, 167; `maxLength={200}` |  |
| Result snippets with highlighted matches | state.rs:996-1000; timeline.rs:803-805, 877-878 | **missing** |  | no endpoint (EntrySummary has no snippet) |
| Changing view/list ends the search and clears the selection | state.rs:1084-1121 | **present** | Navigation drops `?q`/`?entry` (state.ts:167-170) |  |

### rules/smart folders/collections

Rows: excluded 40, later-5 2, present 41

#### Rules, smart folders, lists

| Feature | Legacy ref | Status | Rebuild ref / what is missing | Server on rebuild |
|---|---|---|---|---|
| Rules list with summary ("N actions · new entries", "Off · …"), select a rule | rules.rs:54-66, 333-348 | **present** | features/rules/RulesSettings.tsx `RuleRow`: name, "Actions: N · new entries", "Off · …" (B9) | `GET /api/v1/rules` |
| Empty state explaining rules | rules.rs:350-352 | **present** | RulesSettings.tsx:306-308 (`rules.none`), :282 (`rules.hint`) | — |
| New rule (defaults to "mark as read") | rules.rs:18-25, 331 | **present** | features/rules/RuleEditor.tsx `draftOf`: a new rule starts with Mark as read (B9) | `POST /api/v1/rules` |
| Rule name, on/off switch | rules.rs:435-440 | **present** | RulesSettings.tsx:145-161 | — |
| Trigger "a new entry arrives" | rules.rs:443-449 | **present** | Implicit (rules run on new entries, ADR 0015:29-31) | — |
| Trigger "I star an entry" | rules.rs:63, 449 | **excluded** | ADR 0015:39-40 drops the "when starred" trigger | — |
| Scope: all subscriptions or a folder (subtree) | rules.rs:451-461 | **present** | RulesSettings.tsx:67-94 (adds a single-feed scope) | — |
| Conditions: OR of AND groups, "+ and…", "+ or…", remove condition, "every entry matches" when empty | rules.rs:567-602, 664-669 | **present** | features/rules/ConditionEditor.tsx:53-124 (groups capped at 10) | — |
| Condition field: Entry title | rules.rs:658; types/rules.rs:65 | **present** | ConditionEditor.tsx:11 | — |
| Condition field: Entry content | types/rules.rs:66 | **present** | ConditionEditor.tsx:12 | — |
| Condition field: Entry URL | types/rules.rs:67 | **present** | ConditionEditor.tsx:14 | — |
| Condition field: Entry author | types/rules.rs:68 | **present** | ConditionEditor.tsx:13 | — |
| Condition field: Feed title | types/rules.rs:69 | **present** | ConditionEditor.tsx:16 | — |
| Condition field: Feed URL | types/rules.rs:70 | **present** | ConditionEditor.tsx:17 | — |
| Condition field: Site URL | types/rules.rs:71 | **present** | ConditionEditor.tsx:18 | — |
| Condition field: Folder (any depth) | types/rules.rs:72 | **present** | ConditionEditor.tsx:19 | — |
| Condition field: View (dropdown of views) | rules.rs:628-632 | **present** | features/rules/ConditionEditor.tsx `ValueInput`: list of views (B9) | — |
| Condition field: Status (Unread / Read / Starred / Not starred dropdown) | rules.rs:633-638 | **present** | features/rules/ConditionEditor.tsx `ValueInput`: Unread / Read / Starred / Not starred (B9) | — |
| Condition field: Number of media items (number input) | rules.rs:639-642 | **present** | features/rules/ConditionEditor.tsx: number input, checked before save (`conditions.ts` `rowProblem`) (B9) | — |
| Condition field: Audio/video length in seconds (number input) | types/rules.rs:76 | **present** | features/rules/ConditionEditor.tsx: number input with a "seconds" placeholder (B9) | — |
| Operators per field kind (text: contains, not contains, is, is not, regex; number: is, is not, >, <; view: is, is not; status: is) and reset on field change | types/rules.rs:105-140; rules.rs:650-662 | **present** | features/rules/conditions.ts `KIND_OPS`/`withField`: only the field's operators, operator and value reset when the kind changes; folder and feed fields suggest names and addresses from the library (B9) | — |
| Value placeholder "regular expression" / "text" | rules.rs:644 | **present** | features/rules/conditions.ts `placeholderFor` (regex, text, seconds, a number) (B9) | — |
| Action: Mark as read (silence) | rules.rs:44 | **present** | RulesSettings.tsx:32 | — |
| Action: Star | rules.rs:45 | **present** | RulesSettings.tsx:33 | — |
| Action: Add to Read later | rules.rs:46 | **present** | RulesSettings.tsx:34 | — |
| Action: Hide from every list | rules.rs:47 | **present** | RulesSettings.tsx:35 | — |
| Action: Notify me | rules.rs:50 | **present** | RulesSettings.tsx:36 (in-app toast only, see notifications) | — |
| Action: Fetch the full article | rules.rs:48 | **present** | features/rules/RuleEditor.tsx; queued on arrival by the refresh worker (server/src/refresh.rs `queue_full_text`), and the reader opens it in full text (`Entry.open_mode`) (B9) | `Action` `full_text` |
| Action: Open the website instead (source content) | rules.rs:49 | **present** | features/rules/RuleEditor.tsx; `Entry.open_mode = website` when served, and the reader shows "Open the website" / "Read here" first (features/rules/openMode.tsx; no in-reader frame, see the website-view row) (B9) | `Action` `open_website` |
| Action: Summarize with AI | rules.rs:51 | **later (5)** | — | no endpoint |
| Action: Translate with AI (target language) | rules.rs:514-537 | **later (5)** | — | no endpoint |
| Action: Send to webhooks (URLs, JSON POST) | rules.rs:538-561 | **excluded** | ADR 0015:39-40 drops webhooks and integration actions | — |
| Action: Rewrite text: where (title & body / title / body), find, replace (empty removes), regex with `$1` | rules.rs:498-513, 674-716 | **present** | RulesSettings.tsx:179-235 (applied at serve time, ADR 0015:21-26) | — |
| Remove one rewrite row | rules.rs:709-713 | **present** | features/rules/RuleEditor.tsx (× per rewrite) (B9) | — |
| Notification-permission hint and "Allow" in the rule editor when Notify is on | rules.rs:432, 486-497 | **present** | features/rules/RuleEditor.tsx (hint and Allow while the browser hasn't been asked) (B11) | no endpoint needed |
| Test on recent entries: "Matches N of the last M entries" + sample titles | rules.rs:194-202, 372-380, 385 | **present** | features/rules/RuleEditor.tsx `usePreview`: live while editing (debounced), with up to five matching titles; the server's regex errors are shown next to their row (B9) | `POST /api/v1/rules/preview` (newest 1–1,000 in scope, 60 a minute) |
| Run on existing (newest 5,000), with confirm, disabled until saved; "Applied to N of M" toast; reload tree and list | rules.rs:204-230, 386-387 | **present** | features/rules/RuleEditor.tsx `run`: confirmAction first, disabled while there are unsaved changes, "Checked N; M matched" toast, reloads lists and counts (B9) | `POST /api/v1/rules/{id}/run` |
| Save rule | rules.rs:163-192 | **present** | RulesSettings.tsx:104-131 | `POST /api/v1/rules`, `PUT /api/v1/rules/{id}` |
| Edit conflict (409): "Load the latest" / "Save mine anyway" | rules.rs:167-169, 188, 364-370 | **present** | features/rules/RuleEditor.tsx: "Load the latest" / "Save mine anyway" (B9) | `PUT /api/v1/rules/{id}` (409 via `updated_at`) |
| Delete rule with confirm; "Discard" for an unsaved new rule | rules.rs:232-252, 382 | **present** | RulesSettings.tsx:245-266, Cancel :268 | `DELETE /api/v1/rules/{id}` |
| Confirm before discarding unsaved changes (switching rule, Esc, close, backdrop) | rules.rs:138-151, 311-326 | **present** | features/rules/RuleEditor.tsx `leave`: Cancel, Discard, Esc and leaving the page (`useBeforeLeave`) ask with confirmAction (B9) | no endpoint needed |
| Import rules from a JSON file (one rule or an array) | rules.rs:254-291, 354 | **present** | features/rules/RulesSettings.tsx: every rule checked, per-rule problems listed, nothing imported until all are valid or you import the valid ones (B9) | `POST /api/v1/rules/import` |
| Import rules by pasting from the clipboard | rules.rs:292-300, 355 | **present** | features/rules/RulesSettings.tsx "Paste" (B9) | `POST /api/v1/rules/import` |
| Export all rules (download `lumen-rules.json`) | rules.rs:356 | **present** | features/rules/RulesSettings.tsx "Export all" (B9) | `GET /api/v1/rules/export` |
| Copy one rule as JSON | rules.rs:301-308, 383 | **present** | features/rules/RuleEditor.tsx "Copy as JSON" (B9) | no endpoint needed |
| Settings › Collections tab (lists, inboxes, smart folders with an explanation) | collections.rs:140-150 | **excluded** | owner decision 2026-11-27: lists and smart folders removed (ADR 0017) | — |
| Collapsible Lists / Inboxes / Smart folders sections, state remembered | collections.rs:74-100 | **excluded** | owner decision 2026-11-27: lists and smart folders removed (ADR 0017) | — |
| Collection row: icon by view, title, unread count, click opens it | collections.rs:102-130, 157-163 | **excluded** | owner decision 2026-11-27: lists and smart folders removed (ADR 0017) | — |
| Smart folder unread count | collections.rs:174 (always 0) | **excluded** | owner decision 2026-11-27: lists and smart folders removed (ADR 0017) | — |
| Context menu per list / smart folder (right-click or "More actions") | collections.rs:123-126, 178-218 | **excluded** | owner decision 2026-11-27: lists and smart folders removed (ADR 0017) | — |
| Copy list ID | collections.rs:187 | **excluded** | owner decision 2026-11-27: lists and smart folders removed (ADR 0017) | — |
| Copy public link | collections.rs:189 | **excluded** | owner decision 2026-11-27: lists and smart folders removed (ADR 0017) | — |
| Open public page | collections.rs:190 | **excluded** | owner decision 2026-11-27: lists and smart folders removed (ADR 0017) | — |
| Delete list (confirm: feeds stay subscribed); leave it if open | collections.rs:223-242 | **excluded** | owner decision 2026-11-27: lists and smart folders removed (ADR 0017) | — |
| New / edit list dialog: title, description, layout (view) | collections.rs:323-405 | **excluded** | owner decision 2026-11-27: lists and smart folders removed (ADR 0017) | — |
| List image URL | collections.rs:340-345, 405 | **excluded** | owner decision 2026-11-27: lists and smart folders removed (ADR 0017) | — |
| Make list public (toggle) | collections.rs:407-411 | **excluded** | owner decision 2026-11-27: lists and smart folders removed (ADR 0017) | — |
| Custom public address (slug) with live URL preview | collections.rs:412-418 | **excluded** | owner decision 2026-11-27: lists and smart folders removed (ADR 0017) | — |
| Pick the list's feeds (checkbox per subscription), count in heading | collections.rs:419, 434-447 | **excluded** | owner decision 2026-11-27: lists and smart folders removed (ADR 0017) | — |
| Filter feeds in the picker | collections.rs:421, 440 | **excluded** | owner decision 2026-11-27: lists and smart folders removed (ADR 0017) | — |
| Add a whole folder's feeds to a list | collections.rs:48-70, 422-432 | **excluded** | owner decision 2026-11-27: lists and smart folders removed (ADR 0017) | — |
| Add / remove the feed to a list from the feed's context menu ("Added to “list”") | collections.rs:282-311 | **excluded** | owner decision 2026-11-27: lists and smart folders removed (ADR 0017) | — |
| Open the list after save, "List saved/created" toast | collections.rs:383-391 | **excluded** | owner decision 2026-11-27: lists and smart folders removed (ADR 0017) | — |
| Public list page (feeds, recent entries) | collections.rs:27-29, 409; crates/api/src/collections.rs:340 | **excluded** | owner decision 2026-11-27: lists and smart folders removed (ADR 0017) | — |
| Public list as RSS | collections.rs:409 | **excluded** | owner decision 2026-11-27: lists and smart folders removed (ADR 0017) | — |
| Public list as JSON Feed | collections.rs:409; crates/api/src/collections.rs:340 | **excluded** | owner decision 2026-11-27: lists and smart folders removed (ADR 0017) | — |
| Public list as OPML | collections.rs:409 | **excluded** | owner decision 2026-11-27: lists and smart folders removed (ADR 0017) | — |
| New / edit smart folder: name | collections.rs:594-648 | **excluded** | owner decision 2026-11-27: lists and smart folders removed (ADR 0017) | — |
| Smart folder: search words | collections.rs:649-650 | **excluded** | owner decision 2026-11-27: lists and smart folders removed (ADR 0017) | — |
| Smart folder: from the last N days | collections.rs:651-652 | **excluded** | owner decision 2026-11-27: lists and smart folders removed (ADR 0017) | — |
| Smart folder: view | collections.rs:653-656 | **excluded** | owner decision 2026-11-27: lists and smart folders removed (ADR 0017) | — |
| Smart folder: in folder | collections.rs:657-662 | **excluded** | owner decision 2026-11-27: lists and smart folders removed (ADR 0017) | — |
| Smart folder: unread only (default on for new) | collections.rs:608-611, 664-665 | **excluded** | owner decision 2026-11-27: lists and smart folders removed (ADR 0017) | — |
| Smart folder: rule conditions ("And matching") | collections.rs:666-667 | **excluded** | owner decision 2026-11-27: lists and smart folders removed (ADR 0017) | — |
| Open smart folder after save | collections.rs:635-638 | **excluded** | owner decision 2026-11-27: lists and smart folders removed (ADR 0017) | — |
| Delete smart folder | collections.rs:267-280 | **excluded** | owner decision 2026-11-27: lists and smart folders removed (ADR 0017) | — |
| Inboxes section, new inbox, open inbox | collections.rs:164-170 | **excluded** | ADR 0015:39-40 drops inboxes; blueprint §4 drops inbox webhooks | — |
| Inbox dialog: handle, title, layout | collections.rs:459-563 | **excluded** | same | — |
| Inbox webhook address + copy | collections.rs:23-25, 199-200, 575 | **excluded** | same | — |
| Inbox secret: show/hide, copy, rotate (confirm) | collections.rs:521-543, 576-581 | **excluded** | same | — |
| Inbox curl example and field help | collections.rs:568-583 | **excluded** | same | — |
| Delete inbox (confirm, deletes entries) | collections.rs:244-265 | **excluded** | same | — |
| Inbox mailbox over IMAP: server, port, user, password, folder, address, TLS, mark as read, save, remove, Check now, last checked / error | collections.rs:679-775 | **excluded** | email newsletters (IMAP) dropped: blueprint §4, ADR 0014:53-54 | — |

### highlights/annotations

Rows: present 7

#### Highlights

| Feature | Legacy ref | Status | Rebuild ref / what is missing | Server on rebuild |
|---|---|---|---|---|
| Highlight a selected passage (stores text + 32-char prefix/suffix context) | reader.rs:918-937; highlights.rs:167-201 | **present** | reader/SelectionBar.tsx Highlight / colour / Note cells and `Shift+H` / `Shift+N` (registry `entry.highlight`, `entry.note`); highlights/Highlights.tsx anchors with highlights/anchor.ts: the passage, 48 characters of context each side, offsets into the collapsed text and which text (feed or full) | `GET/POST /api/v1/entries/{id}/highlights` (migration 0013) |
| Re-mark saved highlights in the article: tolerates whitespace changes, picks the best context match, re-applied after full-text/translation/tab switches | highlights.rs:61-165; reader.rs:221-250 | **present** | highlights/anchor.ts + Layer.tsx: redone after every render of the text (Article.tsx counts renders); stored offset first, then the best context match among every occurrence, then the context alone for an edited passage; one text index per pass (improvement 7); feed-text highlights are found in the full text, and an entry whose highlights were made on the full text opens it | `GET /api/v1/entries/{id}/highlights` |
| Highlights panel under the article | reader.rs:625-697 | **present** | highlights/Layer.tsx `Panel`: quotes, notes, colours, delete; passages not in the text on screen are flagged ("Show full text" when made on it); copy or download the entry's highlights as Markdown | `GET /api/v1/entries/{id}/highlights` |
| Note on each highlight (saved on change) | reader.rs:629-644,674-675 | **present** | highlights/Layer.tsx: the mark's editor and the panel save a moment after typing stops and on leaving the field; other devices update live (`highlights_changed`) | `PATCH /api/v1/highlights/{id}` |
| Highlight colours (yellow, green, blue, pink, purple) | reader.rs:613-623,645-659,677-681 | **present** | same five; the toolbar's colour row, the editor and the panel; the last colour used is a synced pref (`highlightColor`); styles/highlights.css tokens for both themes | `PATCH /api/v1/highlights/{id}` |
| Delete a highlight | reader.rs:682-688 | **present** | editor and panel, with an Undo toast and ⌘Z (recreates it) | `DELETE /api/v1/highlights/{id}` |
| Click a mark to jump to its note; click a quote in the panel to scroll to the mark | reader.rs:267-282,669-673 | **present** | a click on a mark opens its editor (colour, note, delete) beside it; a quote in the panel scrolls to its mark. New: the Highlights view (`/highlights`, sidebar row, `g n`) lists every highlight with search and a feed filter, jumps to the passage, and exports all as Markdown | client-only; `GET /api/v1/highlights` |

### AI

Rows: excluded 1, later-5 80, missing 1

#### AI in the reader

| Feature | Legacy ref | Status | Rebuild ref / what is missing | Server on rebuild |
|---|---|---|---|---|
| Transcribe a podcast with AI (speech-to-text); finds an existing AI transcript | reader.rs:457-476,576-582 | **missing** | Speech-to-text isn't in blueprint §9's phase 5 list (summaries, translation, chat, semantic search, scheduled tasks, MCP, TTS), so it is unscheduled | only `GET /api/v1/entries/{id}/transcript` (feed transcripts); no transcribe endpoint |

#### Providers and models

| Feature | Legacy ref | Status | Rebuild ref / what is missing | Server on rebuild |
|---|---|---|---|---|
| Provider list: name, kind, API address, "no key" warning, last error | ai_settings.rs:64-95 | **later (5)** | — | no endpoint |
| Add / edit provider: kind (OpenAI, Anthropic, Google Gemini, OpenRouter, Ollama, OpenAI-compatible), name, API address with per-kind default | ai_settings.rs:271-352; crates/types/src/ai.rs:26-51 | **later (5)** | — | no endpoint |
| API key, write-only ("Stored — leave empty to keep it"), encrypted with `secret.key`, never sent back; optional for compatible servers; hidden for Ollama with a local-model hint | ai_settings.rs:66, 353-362 | **later (5)** | — | no endpoint |
| Extra HTTP headers on a provider (add / remove rows) | ai_settings.rs:363-375 | **later (5)** | — | no endpoint |
| "Save and test" a provider; Test button lists the provider's models (fills model pickers), toast with the result | ai_settings.rs:40-58, 80-81, 96-100, 379 | **later (5)** | — | no endpoint |
| Delete provider | ai_settings.rs:83-88 | **later (5)** | — | no endpoint |
| Empty state "No provider yet…" | ai_settings.rs:93-95 | **later (5)** | — | no endpoint |
| Model per task (Chat/shortcuts/tasks, Summaries, Translation, Embeddings, Transcription): provider select + model field with datalist of tested models + suggested default; Summary/Translation fall back to the chat model | ai_settings.rs:103-107, 212-268; crates/types/src/ai.rs:162-188 | **later (5)** | — | no endpoint |
| Token use, last 30 days: per model/provider/task requests, input, output (k/M formatting) | ai_settings.rs:184-210 | **later (5)** | — | no endpoint |
| "Add an AI provider first" guard: error toast and opens Settings › AI | chat.rs:45-53; ai.rs:156-158, 205-207 | **later (5)** | — | no endpoint |
| AI settings saved debounced (400 ms) with error toast; reloaded on `ai_changed` | ai.rs:111-136; sse.rs:116 | **later (5)** | — | no endpoint |

#### Reading (summaries, translation, ranking, read aloud, semantic)

| Feature | Legacy ref | Status | Rebuild ref / what is missing | Server on rebuild |
|---|---|---|---|---|
| Summarize entry on demand (reader button, entry context menu, command "Summarize with AI"), loading / failed states, Regenerate, Try again | ai.rs:152-195; reader.rs:373, 746, 751; overlays.rs:226; commands.rs:309-316 | **later (5)** | — | no endpoint |
| Summarize automatically on open (setting; cached summaries shown silently) | ai.rs:276-285; ai_settings.rs:111-115 | **later (5)** | — | no endpoint |
| Per-folder / per-feed override of auto-summary and auto-translate ("Folders and feeds can override this") | ai_settings.rs:112 | **later (5)** | — | no endpoint |
| Translate entry (Shift+T toggle, reader button, entry menu); "already in your language" toast | ai.rs:197-274; commands.rs:298-305; overlays.rs:227 | **later (5)** | — | no endpoint |
| Translate automatically on open (setting) | ai.rs:281-284; ai_settings.rs:116-120 | **later (5)** | — | no endpoint |
| Translation layout: original + translation (bilingual) or translation only; translated title | ai_settings.rs:121-127; reader.rs:489, 552 | **later (5)** | — | no endpoint |
| Translate titles / descriptions in the timeline (batches of 40, cached) | ai.rs:287-321; timeline.rs:366-372, 866-881; views.rs:442 | **later (5)** | — | no endpoint |
| Output language picker (20 languages or browser language); changing it clears cached translations | ai.rs:143-150, 323-328, 507-529; ai_settings.rs:128-136 | **later (5)** | — | no endpoint |
| Send the AI summary to integrations as the description | ai_settings.rs:137-141 | **excluded** | "send to" integrations dropped: REBUILD-BLUEPRINT.md §4 (line 108), ADR 0014:53-54 | — |
| Sort timeline by AI relevance (toolbar toggle, command `timeline.ai_rank`, top 150 loaded entries; click again to undo; reset on list change) | timeline.rs:330-357, 373-377, 659-661; commands.rs:317 | **later (5)** | — | no endpoint |
| "What Sort by AI relevance should favour" prompt | ai_settings.rs:170-175 | **later (5)** | — | no endpoint |
| Read aloud (⇧⌘V, reader speaker button; again = stop) | ai.rs:430-493; reader.rs:377; commands.rs:306-308 | **later (5, TTS)** | — | no endpoint |
| Voice engine: this browser's voices / AI provider (OpenAI-compatible) / Piper (local) | ai_settings.rs:1016-1028 | **later (5, TTS)** | — | no endpoint |
| Browser voice picker (uses entry language and the player rate) | ai_settings.rs:1030-1042; ai.rs:478-492 | **later (5, TTS)** | — | no endpoint |
| Provider TTS: provider + model (gpt-4o-mini-tts…) + voice; audio streamed from `/api/entries/{id}/speech` into the player | ai_settings.rs:1043-1061; ai.rs:438-455 | **later (5, TTS)** | — | no endpoint |
| Piper voices: list from Hugging Face, filter, download, remove, pick installed voice, size/quality/language | ai_settings.rs:1062-1121 | **later (5, TTS)** | — | no endpoint |
| Semantic index toggle (needs an embeddings model) | ai_settings.rs:1143-1149 | **later (5)** | — | no endpoint |
| Index status "N of M entries indexed with model", Update button | ai_settings.rs:1131-1154 | **later (5)** | — | no endpoint |
| Rebuild the index (background) | ai_settings.rs:1155-1158 | **later (5)** | — | no endpoint |
| Semantic search blended with word search when the index is ready | state.rs:985-1000; ai.rs:424-428 | **later (5)** | Word search exists (`GET /api/v1/entries?q=`) | no semantic endpoint |
| Related entries in the reader (score > 0.3) | reader.rs:700-712 | **later (5)** | — | no endpoint |

#### Chat

| Feature | Legacy ref | Status | Rebuild ref / what is missing | Server on rebuild |
|---|---|---|---|---|
| Chat panel toggle ⌘I (command "AI chat"), close button | chat.rs:106-118, 255; commands.rs:280-282 | **later (5)** | — | no endpoint |
| Floating launcher button (setting "Show the AI button") with unread dot | chat.rs:216-220, 265-270; ai_settings.rs:153-157 | **later (5)** | — | no endpoint |
| Panel style: floating or fixed column; panel width | chat.rs:233-237; ai_settings.rs:146-152; main.rs:154 | **later (5)** | — | no endpoint |
| Full-page chat toggle; `/ai` and `/ai/{session}` deep links (used in AI reports) | chat.rs:250-254; router.rs:148-160 | **later (5)** | — | no endpoint |
| Chat history: sessions with title, unread dot, "report" chip, relative time; open; delete | chat.rs:240-244, 274-306 | **later (5)** | — | no endpoint |
| New chat | chat.rs:246; ai.rs:365-369 | **later (5)** | — | no endpoint |
| Export chat as Markdown | chat.rs:247-249 | **later (5)** | — | no endpoint |
| Starters: "What's new today?", "Find feeds for my interests", key points of the open article, first 4 enabled shortcuts | chat.rs:364-396 | **later (5)** | — | no endpoint |
| Context chips: include the open entry / what you're looking at (feed, folder or view, + unread) toggles; forced context chip with remove | chat.rs:19-43, 735-747, 840-884 | **later (5)** | — | no endpoint |
| @-mentions: date ranges (today, yesterday, 7 days, this month, 30 days), views, folders, feeds, and any entry (debounced search) | chat.rs:131-202, 602-610, 649-683 | **later (5)** | — | no endpoint |
| `/` shortcut typeahead in the composer | chat.rs:590-601, 695-701 | **later (5)** | — | no endpoint |
| Typeahead keys: ↑/↓, Enter/Tab pick, Esc closes | chat.rs:792-823 | **later (5)** | — | no endpoint |
| Enter sends, Shift+Enter new line (IME-safe) | chat.rs:824-827 | **later (5)** | — | no endpoint |
| File attachments: button, drag and drop, images/PDF/text, "Uploading…" chip, remove file | chat.rs:615-627, 862-866, 890-895, 918-924 | **later (5)** | — | no endpoint |
| Streaming answers over `chat_message` events, typing indicator, merge of thread vs. events, follow while streaming (setting) | ai.rs:371-418; chat.rs:308-324, 520; ai_settings.rs:158-162 | **later (5)** | — | no endpoint |
| Tool calls shown (search, read entry, list entries, subscriptions, find feeds, subscribe, mark read, star, MCP tools) with input/output | chat.rs:502-518, 540-556 | **later (5)** | — | no endpoint |
| Answer footer: model, tokens in/out, seconds; copy answer | chat.rs:477-534 | **later (5)** | — | no endpoint |
| Stop the answer | chat.rs:934-940 | **later (5)** | — | no endpoint |
| Regenerate / Try again; "This answer was interrupted." / "Stopped." states | chat.rs:521-532, 558-569 | **later (5)** | — | no endpoint |
| Edit and resend a user message ("Editing a message" chip, cancel) | chat.rs:459-464, 896-898; ai.rs:58-59 | **later (5)** | — | no endpoint |
| Copy user message | chat.rs:458 | **later (5)** | — | no endpoint |
| Links in answers: `/entry/{id}` opens in Lumen (leaves full page), others in a new tab | chat.rs:325-351 | **later (5)** | — | no endpoint |
| "About you" personal prompt (counter, max length), added to every AI request | ai_settings.rs:163-169 | **later (5)** | — | no endpoint |
| Ask AI about selected text (quoted into the composer) | reader.rs:938-942 | **later (5)** | — | no endpoint |
| Command "Summarize this timeline with AI"; empty-reader starters (summarize timeline, recommend feeds) | commands.rs:283-297; reader.rs:851-853 | **later (5)** | — | no endpoint |
| Unread replies tracked per session (dot on history and launcher) | ai.rs:420-422; chat.rs:242-243 | **later (5)** | — | no endpoint |

#### Shortcuts, scheduled tasks, mcp

| Feature | Legacy ref | Status | Rebuild ref / what is missing | Server on rebuild |
|---|---|---|---|---|
| AI shortcuts list: enable switch, icon, name, targets, hotkey, edit, delete | ai_settings.rs:385-422 | **later (5)** | — | no endpoint |
| Shortcut editor: icon, name, hotkey, prompt, targets (reader/entry menu, timeline menus) | ai_settings.rs:424-455 | **later (5)** | — | no endpoint |
| Restore the default shortcuts (Summarize timeline, Recommend feeds, Explain simply, Key points) | ai_settings.rs:419; crates/types/src/ai.rs:361-384 | **later (5)** | — | no endpoint |
| Run a shortcut from reader toolbar, entry context menu, timeline menus | chat.rs:94-104; overlays.rs:228-230 | **later (5)** | — | no endpoint |
| Shortcut hotkeys (e.g. Alt+K) | keys.rs:100 | **later (5)** | — | no endpoint |
| Scheduled tasks list: status badge (scheduled/paused/done), schedule text, next run, last error | ai_settings.rs:726-790 | **later (5, scheduled tasks)** | — | no endpoint |
| Task editor: name, prompt with counter | ai_settings.rs:908-913 | **later (5, scheduled tasks)** | — | no endpoint |
| Schedule: once (date-time), daily, weekly (day), monthly (day 1-28), time; browser time-zone offset | ai_settings.rs:681-724, 836-884, 921-959 | **later (5, scheduled tasks)** | — | no endpoint |
| Quick presets: Tomorrow 9:00, Daily 18:00, Mondays 9:00, 1st of the month 9:00 | ai_settings.rs:856-878, 914-920 | **later (5, scheduled tasks)** | — | no endpoint |
| Also send the report to channels (e-mail, ntfy, Telegram; Web Push excluded) | ai_settings.rs:819-834, 960-971 | **later (5, scheduled tasks)** | Channels themselves are in the settings slice | no endpoint |
| Pause a task | ai_settings.rs:972 | **later (5, scheduled tasks)** | — | no endpoint |
| Run now ("Report written", opens the report) | ai_settings.rs:764-777 | **later (5, scheduled tasks)** | — | no endpoint |
| Reports button opens the task's chat session | ai_settings.rs:741-745, 763 | **later (5, scheduled tasks)** | — | no endpoint |
| Delete task | ai_settings.rs:779-781 | **later (5, scheduled tasks)** | — | no endpoint |
| Empty state with an example task | ai_settings.rs:786 | **later (5, scheduled tasks)** | — | no endpoint |
| "Let chat use MCP tools" toggle | ai_settings.rs:500-504 | **later (5, MCP)** | — | no endpoint |
| MCP server list: enable switch, tools / resources / prompts counts, signed in, last used, error | ai_settings.rs:505-528 | **later (5, MCP)** | — | no endpoint |
| Refresh / reconnect an MCP server ("N tools available") | ai_settings.rs:529-539 | **later (5, MCP)** | — | no endpoint |
| MCP OAuth sign in (new tab, or the desktop app's auth window) and sign out | ai_settings.rs:477-496, 540-547 | **later (5, MCP)** | — | no endpoint |
| Edit / delete MCP server | ai_settings.rs:548-551 | **later (5, MCP)** | — | no endpoint |
| Add MCP server: presets (GitHub, Linear, Notion, Fabric, Custom) with auth hints, name, URL, transport (Streamable HTTP / HTTP+SSE) | ai_settings.rs:561-648; crates/types/src/ai.rs:820-851 | **later (5, MCP)** | — | no endpoint |
| MCP headers: write-only, encrypted, "Stored: names" + Replace | ai_settings.rs:573-578, 649-671 | **later (5, MCP)** | — | no endpoint |
| "Saved, but couldn't connect" / "Connected; N tools" result | ai_settings.rs:617-628 | **later (5, MCP)** | — | no endpoint |

### notifications/push/offline

Rows: excluded 8, later-5 2, partial 3, present 25

#### Notification channels (channels.rs)

| Feature | Legacy ref | Status | Rebuild ref / what is missing | Server on rebuild |
|---|---|---|---|---|
| ntfy channel (server + topic) | channels.rs:281-284 | **excluded** | owner decision 2026-11-27: Web Push and desktop notifications only (Owner decisions table) | no endpoint |
| Gotify channel | channels.rs:285 | **excluded** | owner decision 2026-11-27: Web Push and desktop notifications only | no endpoint |
| Telegram channel (chat id, optional API server, bot token) | channels.rs:286-289 | **excluded** | owner decision 2026-11-27: Web Push and desktop notifications only | no endpoint |
| Email channel (SMTP host / port / user / from / to) | channels.rs:291-297 | **excluded** | owner decision 2026-11-27: Web Push and desktop notifications only | no endpoint |
| Webhook channel | channels.rs:290 | **excluded** | ADR 0015:39-40 "Dropped from legacy: webhooks and integration actions" (judgment call: ADR 0015:39-40 drops webhook *rule actions*; a webhook notification channel is closest to that) |  |
| Channel list: enable switch, last sent / last error, Send test, edit, delete | channels.rs:133-189 | **present** | Push is the only channel: features/settings/Notifications.tsx lists the browsers that receive pushes with last sent / last error, a test per browser or for all, and Turn off (B11) | `GET /api/v1/push`, `POST /api/v1/push/test`, `DELETE /api/v1/push/subscriptions/{id}` |
| Channel secrets encrypted on the server, "unchanged (type to replace)" | channels.rs:299-305 | **excluded** | No channels with secrets (owner decision 2026-11-27: Web Push and desktop notifications only). Push subscription keys are never sent back; the VAPID private key is stored in plain text until a key-encryption mechanism exists (migration 0014, `VAPID_PRIVATE_KEY` keeps it out of the database) |  |
| Recent notifications list (jump to the entry) | channels.rs:190-202 | **partial** | A live toast with a jump-to-entry action (`features/auth/AuthGate.tsx:65-70`); no history | no endpoint (notify is only a live SSE event, ADR 0015:27-28) |
| "How notifications work" + Open rules | channels.rs:98-102 | **present** | features/settings/Notifications.tsx: what sends notifications, muted feeds, where they show, and Open rules (B11) |  |

#### Notifications, push, offline

| Feature | Legacy ref | Status | Rebuild ref / what is missing | Server on rebuild |
|---|---|---|---|---|
| In-app notification for a rule's "Notify me": toast with title — body and an "Open" action | notifications.rs:81-91; sse.rs:108-115 | **present** | features/auth/AuthGate.tsx:65-70 + components/Toasts.tsx (8 s, click opens the entry) | `GET /api/v1/events` (`notify`) |
| System notification (Notification API) when the tab is hidden and allowed; click focuses and opens the entry | notifications.rs:61-79 | **present** | lib/notify.ts `showSystemNotification` (through the service worker's registration; skipped when this browser has push on, so it never shows twice; not in the desktop app, which shows its own); click: sw/sw.ts `notificationclick` (B11) | `notify` event |
| Desktop-app native notification when the window is hidden | notifications.rs:52-60 | **present** | apps/desktop/src/notify.rs, main.rs `show_notification` (also when the window is open but in the background) | `notify` event |
| Ask for notification permission (granted / denied / unsupported states) | notifications.rs:10-48 | **present** | lib/notify.ts + Settings › Notifications (Allow button, denied hint, unsupported) (B11) | no endpoint needed |
| Web Push: subscribe this browser with the server's VAPID key, named "Chrome on macOS" etc. | notifications.rs:122-155, 168-198; channels.rs:55-62, 119-129 | **present** | features/settings/Notifications.tsx ("Push to this browser"); server: crates/api/src/push.rs, crates/core/src/webpush.rs (RFC 8291/8292, VAPID key made on first start), sent for rules' notify from server/src/refresh.rs (B11) | `GET /api/v1/push`, `POST /api/v1/push/subscriptions` |
| Web Push: unsubscribe this browser | notifications.rs:157-166; channels.rs:89 | **present** | Notifications.tsx switch / Turn off; also on sign-out (lib/notify.ts `leaveThisDevice`) and when the session ends (rows belong to their session); expired subscriptions (404/410) are dropped by the server (B11) | `POST /api/v1/push/unsubscribe`, `DELETE /api/v1/push/subscriptions/{id}` |
| Push received: show a notification (title, body, tag, icon) | sw.js:254-269 | **present** | sw/sw.ts `push` (not while a Lumen window is focused: the page shows a toast) (B11) | — |
| Notification click: focus an open Lumen window and navigate to the entry, or open one | sw.js:271-284 | **present** | sw/sw.ts `notificationclick` (same-origin paths only; an open window routes it without reloading, lib/offline/worker.ts) (B11) | no endpoint needed |
| Register the service worker | offline.rs:29-40; main.rs:48 | **present** | lib/offline/worker.ts `registerWorker` (built browsers only; never in the desktop app or `pnpm dev`); the worker is built into dist/sw.js by vite.config.ts (B11) | no endpoint needed |
| Offline app shell: index network-first, this build's wasm/js/css/svg/locales cached, older builds' files dropped | sw.js:200-245 | **present** | sw/sw.ts: index network-first, this build's files precached and lazy chunks cached as they load (per-build cache, older ones dropped); falls back to the cache whenever the network fails, not only when `navigator.onLine` is false (legacy bug fixed) (B11) | no endpoint needed |
| Offline API cache, network-first, for tree, entries, entry, highlights, feeds, lists, inboxes, smart folders, settings, auth status, account, AI providers | sw.js:24-38, 100-127, 189-195 | **present** | sw/rules.ts `CACHEABLE`: session, meta, library, entries lists, entries, smart folders and counts, preferences, playback; also on 502/503/504; answers from the device are marked `x-lumen-offline` (B11) | read endpoints |
| Offline cache caps (600 answers, 32 MB, 4 MB per answer), oldest dropped | sw.js:19-22, 60-98 | **present** | sw/rules.ts `API_LIMITS`, `ASSET_LIMITS`, `evictions` (least recently used: answers served offline count as used) (B11) | no endpoint needed |
| "You're offline, and this isn't saved on this device yet" answer; "Lumen is offline." page | sw.js:51-56, 192, 209 | **present** | sw/sw.ts `offlineJson` (code `offline`, translated by lib/errors.ts) and `OFFLINE_PAGE` (B11) | no endpoint needed |
| Read/star changes made offline queued and replayed in order (on `online`, on page load, after any successful fetch) | sw.js:129-168, 177-182, 247-249; offline.rs:38-39 | **present** | lib/offline/queue.ts + sync.ts: read / star / read later / hide saved on the device first, coalesced, sent in order on `online`, page load, live-stream reconnect, tab shown and a backoff timer; a 401 keeps the queue until the same account signs in; only 404/409/422 drop a change (logged); per account. "N to sync" in the brand cell (B11; legacy bugs fixed) | `POST /api/v1/entries/state` |
| Clear cached account data on sign-in, sign-out and any 401 | sw.js:104-108, 250-251; offline.rs:42-46; auth.rs:25 | **present** | lib/offline/worker.ts `clearCachedAccountData` (sign-in, sign-out), sw/sw.ts on a 401 (the change queue is kept, unlike legacy) (B11) | no endpoint needed |
| Per-account owner marker so a shared browser never shows another account's cache | offline.rs:57-108; main.rs:92-95 | **present** | sw/sw.ts `claimOwner` (page: `claimCache`), lib/offline/seed.ts reads only the marker's account (B11) | no endpoint needed |
| Instant first paint: show cached tree, list and article, then refresh (stale-while-revalidate) | offline.rs:48-126; api.rs:80 | **partial** | lib/offline/seed.ts puts the cached session, meta and library (the tree) in the query cache before the first render, stale so they refresh at once. The list and the article still wait for the network (served from the cache only when it fails) (B11) | no endpoint needed |
| Writes routed through the worker so a keepalive save during unload completes | sw.js:183-188 | **present** | Done differently: state changes are written to the device before they are sent (lib/offline/queue.ts), so one cut off by unloading is sent on the next load; preferences and playback already keep device copies (B11) | no endpoint needed |

#### Live updates (SSE)

| Feature | Legacy ref | Status | Rebuild ref / what is missing | Server on rebuild |
|---|---|---|---|---|
| Connect to the per-user event stream | sse.rs:14-71 | **present** | api/events.ts:51-131; desktop gets them from Rust (`lumen://event`, events.ts:80-90) | `GET /api/v1/events` |
| Resync (reload tree and list) after a reconnect; `resync` event | sse.rs:27, 51-58, 73-76 | **present** | events.ts:34-36, 108-113 (also backs off and re-checks the session after HTTP errors) | — |
| `entries_added`: refresh counts; "N new entries" pill only when the feed belongs to the list on screen (not during search); empty list loads at once | sse.rs:80-90, 122-143; timeline.rs:696-698 | **partial** | events.ts:72 + AuthGate.tsx:64 + Timeline.tsx:237-240: a boolean "New entries — show them" for any feed (not scoped to the current list, no count), hidden only during search; an empty list does not fill itself | `entries_added` (has `feed_id`, `count`) |
| `feed_updated` / `feed_error`: refresh the tree (title, error) | sse.rs:91-96 | **present** | events.ts:29-30 (`feed_updated` → library) | — |
| `unread_changed` / `tree_changed`: refresh the tree | sse.rs:93-96 | **present** | events.ts:25-30 (`entries_changed`, `entries_bulk_changed`, `library_changed`) | — |
| `refresh_started` / `refresh_finished`: refresh the tree | sse.rs:97-98 | **present** | covered by `entries_added` / `feed_updated` (events.ts:23-30) | — |
| `notification` → in-app / system notification | sse.rs:108-115 | **present** | features/auth/AuthGate.tsx `onNotify`: toast, or a system notification in the background (lib/notify.ts); desktop: apps/desktop/src/notify.rs; closed: Web Push (B11) | `notify` |
| `collections_changed`: reload lists, inboxes and smart folders | sse.rs:107 | **excluded** | owner decision 2026-11-27: lists and smart folders removed (ADR 0017) | — |
| `inbox_updated`: reload inboxes, new-entries pill | sse.rs:99-106 | **excluded** | inboxes dropped, ADR 0015:39-40 | — |
| `chat_message` / `chat_sessions_changed`: stream answers, refresh sessions | sse.rs:117-118 | **later (5)** | — | no such event |
| `ai_changed`: reload AI settings and providers | sse.rs:116 | **later (5)** | — | no such event |

### settings/appearance

Rows: present 32

#### Preferences

| Feature | Legacy ref | Status | Rebuild ref / what is missing | Server on rebuild |
|---|---|---|---|---|
| Theme button always changes what's on screen (system-aware toggle) | state.rs:162-175, 2036-2060 | **present** | commands/nav.ts `toggledTheme` (command `theme.toggle`): from "system" it goes to the opposite of what the device shows. |  |

#### Spotlight (keyword highlighting)

| Feature | Legacy ref | Status | Rebuild ref / what is missing | Server on rebuild |
|---|---|---|---|---|
| Spotlight: colour-highlight chosen words in entry titles and excerpts (earlier rules win overlaps, 10-colour palette) | spotlight.rs:74-120, 175-197 | **present** | `lib/spotlight.ts`, `components/Spot.tsx`; titles and excerpts in `timeline/Cards.tsx`, the reader title. Rules sync with the account (`spotlight` pref) | `/api/v1/account/preferences` |
| Spotlight inside the article body (wraps text nodes in `<mark>`, skipping code, pre, script and style) | spotlight.rs:122-173 | **present** | `highlightDom` (`lib/spotlight.ts`) on the reader body and social posts | n/a |
| Spotlight rule options: regex mode with validation message, case sensitivity, enable/disable per rule | spotlight.rs:28-62 | **present** | `features/settings/SpotlightSettings.tsx` (also reorder, custom colour, live preview) | n/a |

#### Settings

| Feature | Legacy ref | Status | Rebuild ref / what is missing | Server on rebuild |
|---|---|---|---|---|
| Settings in tabs, each tab opened directly | settings.rs:144-178 | **present** | `SettingsPage.tsx` (routes `/settings/:tab`) |  |
| UI preferences synced across devices (saved on the server) | settings.rs:1-2, appearance.rs:171-173 | **present** | `lib/storage.ts` + `lib/prefsync.ts`: every pref syncs, live (`preferences_changed`), versioned with a per-key merge; theme, pane layout, phone sidebar side and custom CSS stay per device | `GET/PUT /api/v1/account/preferences` |
| Language: English / 简体中文 / 日本語 | settings.rs:432-450, i18n.rs:11-13, 93-97 | **present** | `features/settings/Appearance.tsx`, `i18n/index.ts`. Switches without a reload; synced with the account |  |
| Theme: system / light / dark | settings.rs:542-545 | **present** | `Appearance.tsx:56-65`, `lib/prefs.ts:27, 38-47` |  |
| Layout side (sidebar left / right) | settings.rs:546-549, appearance.rs:143-145 | **present** | `Appearance.tsx:76-84` |  |
| Dim read entries | settings.rs:550 | **present** | `dimRead` pref, `styles/appearance.css` | client only |
| Show thumbnails (on/off) | settings.rs:551 | **present** | `showThumbnails` pref (list rows) | client only |
| Thumbnail shape: square / original proportions | settings.rs:552-555 | **present** | `thumbShape` pref | client only |
| Accent colour: 8 presets + default, light and dark variants | settings.rs:254-268, appearance.rs:30-40, 79-105 | **present** | `lib/appearance.ts` (`ACCENTS`), `styles/appearance.css`; text on the accent picks black or white by contrast | client only |
| Custom accent colour (colour picker) | settings.rs:269-271 | **present** | `Appearance.tsx` `AccentSetting` | client only |
| Interface size (Smaller 0.9 to Largest 1.2, page zoom) | settings.rs:274-281, appearance.rs:106-109 | **present** | `uiScale` pref, `zoom` on `#root` | client only |
| Interface font: system / sans / serif / mono / any font by name | settings.rs:282-287, appearance.rs:51-63 | **present** | `uiFont` pref → `--font` (names are filtered so they can't inject CSS) | client only |
| Article font (reading serif default / sans / serif / mono / custom) | settings.rs:291-296 | **present** | `readerFont` pref → `--reading` | client only |
| Article text size slider 14-26 px | settings.rs:297-301 | **present** | `readerSize` pref → `--read-size` | client only |
| Article line height (Tight to Loose, 5 steps) | settings.rs:302-305 | **present** | `readerLineHeight` pref → `--read-lh` | client only |
| Reading width: standard / wide / wider / full (title size follows) | settings.rs:306-310, appearance.rs:117-126 | **present** | `readerWidth` pref → `--measure`, `--title-size`; phones always fit the screen | client only |
| Article text colour: default / high contrast / soft / warm | settings.rs:311-314, appearance.rs:134-138 | **present** | `readerColor` pref, `data-reader-color` | client only |
| Date format: relative / 2026-11-25 / 25/11/2026 / 11/25/2026 | settings.rs:315-318, appearance.rs:42-49 | **present** | `dateFormat` pref; `relativeTime` (older than a week) and `dateTime` in `i18n/index.ts` | client only |
| Reduce motion toggle (system setting always honoured) | settings.rs:324, appearance.rs:139 | **present** | `reduceMotion` pref sets `--fast`/`--slow` to 0 like the system setting | client only |
| Hand cursor on clickable things | settings.rs:325, appearance.rs:140 | **present** | `pointerCursor` pref (on by default, as the rebuild already used it) | client only |
| Dim the page behind dialogs | settings.rs:326, appearance.rs:141 | **present** | `dimDialogs` pref | client only |
| Reader toolbar: show/hide each of 15 buttons (still in palette and shortcuts) | settings.rs:328-348, appearance.rs:11-28, 155-161 | **present** | Show, hide and reorder (`features/reader/tools.ts`, `settings/CellSettings.tsx`). Covers the rebuild's six cells; new cells join by adding to `READER_TOOLS` | client only |
| Custom CSS for the whole app, applied as you type | settings.rs:349-358, appearance.rs:147-167 | **present** | Per device (improvement §5 item 14), with a `?safe` safe mode and a banner (`lib/appearance.ts`, `components/SafeModeBanner.tsx`) | client only |
| View tabs editor: reorder and hide views (Articles fixed first, number keys follow the order) | settings.rs:569-572, 653-712 | **present** | Reorder and hide, Articles first (`features/layout/views.ts`, `Chrome.tsx` ViewStrip, `settings/CellSettings.tsx`); `1`-`6` go to the 1st-6th view in that order (registry `view.tab1`…, B13) | client only |
| Mark as read when opening | settings.rs:487 | **present** | `Appearance.tsx:85-92`, `lib/prefs.ts:30` |  |
| Reset reader preferences to defaults | settings.rs:509-517 | **present** | "Reset reading settings" (`READING_PREFS` in `lib/prefs.ts`) | client only |
| Feed health list (failing since, error, Re-fetch, Edit) | settings.rs:819-841 | **present** | Settings › Library › Feed health: each failing feed with "Failing since …: error", Re-fetch (with its result) and Edit (settings/LibrarySettings.tsx) (B13) | `GET /api/v1/library` (subscriptions carry `error_count` / `last_error`), `POST /api/v1/subscriptions/{id}/refresh` |
| Reset this device (forget local prefs and cached app files, then reload) | settings.rs:1012-1020 | **present** | `Appearance.tsx` `resetDevice`; synced prefs come back from the account | client only |

### keyboard/commands/palette

Rows: excluded 7, later-5 6, partial 3, present 100

#### Command registry (one row per legacy command, with its default keys)

| Feature | Legacy ref | Status | Rebuild ref / what is missing | Server on rebuild |
|---|---|---|---|---|
| Next entry `j` / `↓` | commands.rs:77-78; keys.rs:233 | **present** | `entry.next` (features/commands/registry.ts): `j` and `↓` while the list has the keyboard. It opens the entry (rebuild behaviour), and opening replaces the history step (layout/state.ts `open`). |  |
| Previous entry `k` / `↑` | commands.rs:79-86; keys.rs:234 | **present** | `entry.prev` (features/commands/registry.ts): `k` and `↑`, as for `j`. |  |
| First entry `g g` | commands.rs:87-88; keys.rs:145 | **present** | `entry.first` (features/commands/registry.ts; features/commands/commands.ts). |  |
| Last loaded entry `Shift+G` | commands.rs:89-101; keys.rs:246 | **present** | `entry.last` (features/commands/registry.ts; features/commands/commands.ts). |  |
| Open entry `l` / `Enter` (selects the next one if nothing is selected) | commands.rs:102-109, 863-873; keys.rs:235 | **present** | `entry.open`: `l` and `Enter` in the list pane open the selected entry (the first when none) and give the reader the keyboard. Read later is `b` again. |  |
| Next / previous entry in reader `→` / `←` (reader focused or quick look) | commands.rs:110-125; keys.rs:201-204 | **present** | `reader.next` / `reader.prev` while the reader has the keyboard (features/commands/registry.ts); quick look steps with ← / → itself (reader/QuickLook.tsx). |  |
| Scroll article down `j` / `Space`; at the bottom, go to the next entry | commands.rs:126-133, 968-986; keys.rs:188-192 | **present** | `reader.down` in the reader pane: scrolls 80%, and at the end opens the next entry (features/commands/commands.ts). |  |
| Scroll article up `k` | commands.rs:134-141; keys.rs:193 | **present** | `reader.up` in the reader pane. |  |
| Next / previous subscription `Shift+J` / `Shift+K` (also opens it) | commands.rs:142-157, 999-1025; keys.rs:244-245 | **present** | `sub.next` / `sub.prev`: the visible sidebar rows (folders and feeds, skipping collapsed folders; commands/nav.ts), opening each. |  |
| Next / previous view `Tab` / `Shift+Tab` (only when nothing has focus) | commands.rs:158-168, 988-996; keys.rs:130-139 | **partial** | `view.next` / `view.prev` are palette commands, and Tab works for them only when nothing has focus (lib/shortcuts.ts), but Tab isn't bound by default: from an unfocused page it would never reach the page's controls. People can bind it in Settings › Shortcuts. |  |
| Switch view with number keys `1`–`6` (follows the user's tab order) | keys.rs:267-274; palette.rs:92-104 | **present** | `view.articles` … `view.notifications` with keys `1`–`6` (the fixed view order; the tab-order editor is a settings row). |  |
| Go to All `g a` | commands.rs:169-170; keys.rs:146 | **present** | commands.ts:73 navigates to `/`. Rebuild All covers every view, where legacy All covered only the current view. |  |
| Go to Everything (all views) `g e` | commands.rs:171-178; keys.rs:147 | **present** | `g e` is a second key of `go.all`: the rebuild's `/` already spans all views. |  |
| Go to Starred `g s` | commands.rs:179-180 | **present** | commands.ts:74 |  |
| Go to Read later `g l` | commands.rs:181-188 | **present** | commands.ts:75 |  |
| Go to History `g h` (recently read) | commands.rs:189-190; keys.rs:150 | **present** | `go.history` (registry.ts) | `GET /api/v1/entries?history=true` |
| Star / unstar `s` | commands.rs:192-194 | **present** | commands.ts:50 |  |
| Toggle read `m` | commands.rs:195-197 | **present** | commands.ts:49 |  |
| Read later `b` | commands.rs:198-200 | **present** | `entry.later`, key `b` (features/commands/registry.ts). |  |
| Open original in browser `v` | commands.rs:201-212 | **present** | commands.ts:52-60, with a `safeUrl` guard. |  |
| Copy link `c` / `Shift+⌘C` (toast "Link copied") | commands.rs:213-225; keys.rs:113,253 | **present** | `entry.copy_link` (`c`, `mod+shift+c`); also `entry.copy_title_link` and `entry.copy_markdown` in the palette | n/a (client) |
| Copy title `Shift+⌘B` | commands.rs:226-238; keys.rs:114 | **present** | `entry.copy_title` (`mod+shift+b`) | n/a |
| Full text (readability) `f`, toast "Fetching full text…" | commands.rs:239-246, 907-937; keys.rs:254 | **present** | `entry.full_text` (`f`, palette): runs the reader's own toggle (`provideCommand` in Reader.tsx), which shows its spinner instead of a toast. |  |
| View website in the reader `w` (iframe; Esc leaves it) | commands.rs:247-259; keys.rs:73-74,255 | **partial** | `entry.website` (`w`) opens the page in the browser: the CSPs' `frame-src` allow only video players (see the reader row) | n/a (client iframe) |
| Share `Alt+⌘S` (Web Share API, falls back to copying the link) | commands.rs:260, 939-955; keys.rs:115 | **present** | `entry.share` (`mod+alt+s`) | n/a |
| Print or save as PDF `⌘P` | commands.rs:261-268 | **present** | `entry.print` (`mod+p`); print stylesheet in styles/reader.css | n/a |
| Find in page (palette) | commands.rs:269-271 | **present** | `reader.find` (palette, and `mod+f` while the reader has the keyboard; other panes keep the browser's own find) | n/a |
| Customise the reader toolbar… (palette) | commands.rs:272-279 | **present** | `app.toolbar` opens Settings → Appearance at the toolbar editor (B7) | n/a |
| AI chat `⌘I` | commands.rs:280-282; keys.rs:108 | **later (5)** | Phase 5 (AI). | no endpoint |
| Summarize this timeline with AI (palette) | commands.rs:283-297 | **later (5)** | Phase 5 | no endpoint |
| Translate with AI `Shift+T` | commands.rs:298-305; keys.rs:256 | **later (5)** | Phase 5 | no endpoint |
| Read aloud `⇧⌘V` (TTS) | commands.rs:306-308; keys.rs:109 | **later (5)** | Phase 5 (TTS) | no endpoint |
| Summarize with AI (palette) | commands.rs:309-316 | **later (5)** | Phase 5 | no endpoint |
| Sort by AI relevance (palette) | commands.rs:317-324 | **later (5)** | Phase 5 | no endpoint |
| Mark above as read (palette) | commands.rs:325-332 | **present** | `entry.read_above` | `POST /api/v1/entries/mark-read` `newer_than` / `older_than` |
| Mark below as read (palette) | commands.rs:333-340 | **present** | `entry.read_below` | `POST /api/v1/entries/mark-read` `newer_than` / `older_than` |
| Mark all as read `Shift+A` | commands.rs:342-349 | **present** | `timeline.mark_all` runs the header button's function (Timeline.tsx `markAllRead`, shared through `onLoaded`): bounded by load time, and smart folders and lists mark what is loaded. |  |
| Refresh `r` (server re-fetches the current feed, folder or all; toast "Refreshing N feeds…") | commands.rs:350-351; state.rs:1464-1488 | **present** | `timeline.refresh`: the feed (`POST subscriptions/{id}/refresh`), the folder with subfolders or everything (`POST /refresh`), with a "Refreshing N feeds…" toast (library/actions.ts `refreshScope`) (B13) | `POST /api/v1/refresh` |
| Toggle unread only `u` | commands.rs:352-359 | **present** | commands.ts:70 |  |
| Toggle sort newest / oldest (palette) | commands.rs:360-375 | **present** | `timeline.sort` | `GET /api/v1/entries?order=` |
| Toggle group by date (palette) | commands.rs:376-383 | **present** | `timeline.group_date` | |
| Search entries `/` (focus the search box) | commands.rs:384-391, 957-966 | **present** | `timeline.search` opens the search box (Timeline.tsx). | `GET /api/v1/entries?q=` |
| Edit feed or folder… `e` (toast "Select a feed or folder first") | commands.rs:393-404; keys.rs:259 | **present** | `sub.edit`: the sidebar cursor when the sidebar has the keyboard, else the open feed or folder; otherwise the toast. |  |
| Move to folder… (palette; acts on the multi-selection) | commands.rs:405-424 | **present** | `sub.move`: the sidebar's selection, else the feed or folder at the cursor or on screen, in the Move to… picker (MoveDialog.tsx) (B13) | PATCH endpoints exist |
| Unsubscribe / delete folder `⌘⌫` | commands.rs:425-437; keys.rs:112 | **present** | `sub.unsubscribe` (same target as `e`), with `confirmAction`. No undo yet (undo is its own row). |  |
| Open feed URL in browser `o` | commands.rs:438-451; keys.rs:260 | **present** | `sub.open_feed` (through `safeUrl`). |  |
| Open website in browser `⌘O` | commands.rs:452-465; keys.rs:111 | **present** | `sub.open_site` opens `site_url` (through `safeUrl`). |  |
| Re-fetch feed, ignoring the cache (palette) | commands.rs:466-477 | **present** | `sub.refetch` (B13) | `POST /api/v1/subscriptions/{id}/refresh?force=true` |
| Collapse / expand folder `z` | commands.rs:478-489; keys.rs:261 | **present** | `sub.toggle_folder` (Sidebar.tsx `toggleFolder`). |  |
| Collapse all folders `Shift+C` | commands.rs:490-497; keys.rs:248 | **present** | `sub.collapse_all` (Sidebar.tsx `setAllCollapsed`). |  |
| Expand all folders `Shift+E` | commands.rs:498-505 | **present** | `sub.expand_all`, now mapped (legacy advertised it without wiring it). |  |
| Go to Articles / Social / Pictures / Videos / Audio / Notifications (6 palette commands; toast when the view is hidden) | commands.rs:507-549, 875-883 | **present** | Six palette commands with keys `1`–`6` (features/commands/registry.ts). The rebuild has no hidden views, so no toast. |  |
| Quick look `p` (reader in a window over the list) | commands.rs:551-560; keys.rs:266; main.rs:204-217 | **present** | `entry.quick_look` (`p`, toggles; the dialog lets `p` through to close it) | n/a |
| Save to… `Shift+S` (integrations menu) | commands.rs:561-566; keys.rs:265 | **excluded** | "send to" integrations dropped: REBUILD-BLUEPRINT.md §4 Drop; ADR 0014:53-54 |  |
| Image gallery `i` (toast when an entry has no images) | commands.rs:567-594; keys.rs:264 | **present** | `entry.gallery` (`i`): the open article's pictures, or an entry's media while it loads; "No images in this entry" | |
| Play / pause `Space` (else plays the selected entry's audio) | commands.rs:595-602, 885-894; keys.rs:195 | **present** | `player.toggle` (registry.ts), `Space` in the list (in the reader it scrolls, as legacy) |  |
| Player: back 10 seconds `Shift+←` | commands.rs:603-610; keys.rs:165-176 | **present** | `player.back` (the amount is a setting, 10 s by default) |  |
| Player: forward 30 seconds `Shift+→` | commands.rs:611-618 | **present** | `player.forward` |  |
| Player: mute / unmute (palette) | commands.rs:619-626 | **present** | `player.mute` |  |
| Player: change speed (palette; toast "Speed N×") | commands.rs:627-646 | **present** | `player.speed` |  |
| Player: full screen (palette) | commands.rs:647-660 | **present** | `player.expand` |  |
| Player: open the episode (palette) | commands.rs:661-683 | **present** | `player.open_entry` |  |
| Player: close (palette) | commands.rs:684-686 | **present** | `player.close` |  |
| Pictures: switch masonry / grid (warns when a folder overrides it) | commands.rs:687-694, 896-905 | **present** | `timeline.masonry`; where a folder sets the layout it says so and offers Edit folder (timeline/display.ts) (B13) | |
| Pictures: images only | commands.rs:695-702 | **present** | `timeline.images_only` (`picturesImageOnly`) (B13) | n/a |
| Videos: show or hide YouTube Shorts | commands.rs:703-710 | **present** | `timeline.shorts` in the palette, plus the header toggle. |  |
| Move the sidebar to the other side | commands.rs:712-724 | **present** | `layout.side` in the palette, plus Settings › Appearance. |  |
| Wide mode (list uses the full width) | commands.rs:725-732 | **present** | `layout.wide` switches the layout between wide and auto. |  |
| Show / hide subscriptions `⌘B` | commands.rs:733-740; keys.rs:110 | **present** | `layout.sidebar`: hides the sidebar on wide and medium screens (a device pref, `sidebarHidden`; styles/keyboard.css); on phones it opens or closes the drawer. |  |
| Focus subscriptions `g f` / `h` | commands.rs:741-748; keys.rs:151,236-243 | **present** | `focus.sidebar` (`g f`) and `focus.left` (`h`: reader → list → sidebar). The sidebar gets a keyboard cursor (the focused link) and an accent outline. |  |
| Focus timeline `g t` | commands.rs:749-756 | **present** | `focus.timeline`. |  |
| Focus reader `g r` | commands.rs:757-759 | **present** | `focus.reader` (when an entry is open). |  |
| Theme: light / dark / match system (3 palette commands) | commands.rs:760-773 | **present** | `theme.light`, `theme.dark`, `theme.system`, plus the toggle, which now goes by what is on screen (commands/nav.ts `toggledTheme`). |  |
| Command palette `⌘K` (toggles; works in text fields) | commands.rs:775-777; keys.rs:44-54 | **present** | `app.palette` toggles: it also runs while the palette is open (lib/shortcuts.ts lets a dialog's own toggle key through) and in text fields. |  |
| Add feed… `⌘N` (works in text fields) | commands.rs:778-780; keys.rs:55-59 | **present** | `app.add`: `⌘N` (works in text fields) and `n`. Browsers may keep ⌘N for a new window, so `n` stays. |  |
| Undo `⌘Z` (undo stack shared with toast Undo buttons; "Nothing to undo") | commands.rs:781; state.rs:408-475 | **present** | `app.undo` (`mod+z`) runs lib/undo.ts `undoLast`: the stack shared with toast Undo buttons (mark read, unsubscribe, folder delete), "Nothing to undo" | |
| Settings… `⌘,` | commands.rs:782-784; keys.rs:60-64 | **present** | `app.settings`: `⌘,` and `g p`. |  |
| Account… (palette) | commands.rs:785-787 | **present** | `app.account`. |  |
| Sign out (palette) | commands.rs:788-790 | **present** | `app.sign_out`. |  |
| New list… (palette) | commands.rs:791-793 | **excluded** | owner decision 2026-11-27: lists and smart folders removed (ADR 0017) | — |
| New inbox… (palette) | commands.rs:794-796 | **excluded** | Inboxes dropped: ADR 0015:39-40; blueprint §4 |  |
| New smart folder… (palette) | commands.rs:797-799 | **excluded** | owner decision 2026-11-27: lists and smart folders removed (ADR 0017) | — |
| Feed manager… (palette) | commands.rs:800-802 | **present** | `sub.manager` |  |
| Discover feeds (RSSHub, lists, page to feed)… (palette) | commands.rs:803-810 | **present** | `app.discover` (no default key, as in legacy) opens the Discover dialog (`features/discover/Discover.tsx`). | `GET /api/v1/rsshub/routes`, `POST /api/v1/scrape/*` |
| Rules… (palette) | commands.rs:811-813 | **present** | `app.rules` opens Settings › Rules. |  |
| Import or export OPML… (palette) | commands.rs:814-816 | **present** | `app.data` opens Settings › Library. |  |
| Refresh all feeds (palette) | commands.rs:817-818 | **present** | `app.refresh_all` (B12); `r` on All does the same (B13) | `POST /api/v1/refresh` |
| Keyboard shortcuts `?` | commands.rs:819-821; keys.rs:263 | **present** | `app.help` toggles the help sheet (Palette.tsx `HelpSheet`). |  |

#### Global key handling, help sheet, rebinding

| Feature | Legacy ref | Status | Rebuild ref / what is missing | Server on rebuild |
|---|---|---|---|---|
| Keys ignored while typing in input/textarea/select/contenteditable, except ⌘ chords | keys.rs:22,80-82; overlays.rs:609-621 | **present** | lib/shortcuts.ts `installShortcuts`: in text fields only ⌘ chords that a command marks `anywhere` run (palette, add feed, settings). |  |
| Open dialogs take the keyboard (quick look excepted) | keys.rs:18-21,80 | **present** | lib/shortcuts.ts: while a dialog is open only its own toggle key runs (`dialog` in the registry), so ⌘K and ? close what they opened. |  |
| Escape cascade: close context menu, then dialog, then website view, then leave reader focus. Rules editor keeps Esc so unsaved edits aren't lost. | keys.rs:65-79 | **present** | Escape closes a context menu (Menu.tsx), then a dialog (Dialog.tsx), then takes the keyboard back from the reader and closes the entry (`entry.close`). There is no in-reader website view (see the reader row) |  |
| Two-key `g` sequences with a timeout (900 ms) | keys.rs:142-161,178-186 | **present** | Generic sequence matcher, 1000 ms (shortcuts.ts:54-81). |  |
| Platform-aware modifier (⌘ on Apple, Ctrl elsewhere) in matching and display | keys.rs:16 (meta OR ctrl); commands.rs key strings use a literal ⌘ | **present** | shortcuts.ts:11-47. Better than legacy, which showed ⌘ on every platform. |  |
| Sidebar keyboard navigation while it has focus: `j`/`k`/`↑`/`↓` move the cursor, `←`/`→` collapse/expand a folder, `l`/`Enter` open and move focus to the list | keys.rs:206-231, 288-302 | **present** | `tree.*` commands in the sidebar pane (features/commands/registry.ts): the cursor is the focused sidebar link; `j`/`k`/`↑`/`↓` move it, `←`/`→` collapse or expand, `l`/`Enter` open and give the list the keyboard. |  |
| `h` moves focus left (reader → list → sidebar), for phones and keyboards | keys.rs:236-243 | **present** | `focus.left` (features/commands/registry.ts). |  |
| Quick-look keys: list navigation keeps working, `Space` scrolls quick look, `←`/`→` change entry | keys.rs:19-21,196-202 | **present** | QuickLook.tsx: `j`/`k` and `←`/`→` step through the list, `Space` scrolls (B13) | n/a |
| Lightbox keys: Esc closes; `←`/`k`/`h` previous; `→`/`j`/`l`/`Space` next; `+`/`=` zoom in, `-`/`_` zoom out, `0` reset | keys.rs:25-37 | **present** | Lightbox.tsx `onKey` (the dialog owns its keys) |  |
| Expanded player: Esc collapses it | keys.rs:38-41 | **present** | ExpandedPlayer.tsx (a modal `<dialog>`) |  |
| Shortcut help sheet: grouped by category (Navigate, Entry, Timeline, Subscriptions, Media, Layout, App), every alternative key, sequences as separate keys, overrides shown | settings.rs:942-962 (via overlays.rs:323-330); commands.rs:16-48 | **present** | Palette.tsx `HelpSheet`: grouped by category, every key of each command (custom ones included, marked Custom), sequences as separate keys, the platform's modifier. |  |
| Rebind any command (Settings › Shortcuts: click, press the new keys, Esc cancels; stored per device) | shortcuts.rs:17-46, 78-113, 160-230 | **present** | features/settings/Shortcuts.tsx (lazy): click a key, press the new keys (Esc cancels; a sequence's second key within a second); add or remove keys. Stored as one preference, `shortcuts` (commands/bindings.ts, `readPref`/`writePref`). |  |
| Conflict warning when a new binding is already used ("{keys} is also used by …") | shortcuts.rs:145-158, 175-185 | **present** | Better than legacy: a clash is never saved. The row says which command uses the key and offers Swap keys, Use it here (takes it away from the other) or Cancel (lib/shortcuts.ts `bindKeys`). |  |
| Per-command Reset, "Custom" pill, "Reset all", and a rebound command's old key goes inert | shortcuts.rs:48-53, 126-143, 190, 216-219 | **present** | Shortcuts.tsx: Custom badge, Reset (asks if another command took a default key since), Reset all (with confirmation). A rebound command's old key does nothing. |  |

#### The ⌘k palette

| Feature | Legacy ref | Status | Rebuild ref / what is missing | Server on rebuild |
|---|---|---|---|---|
| Palette lists every palette-enabled command with its first key | palette.rs:75-91; shortcuts.rs:62-76 | **present** | Palette.tsx: every registry command without `keyOnly`, with its first current key. |  |
| Ranking: every query word contained (any order), else a subsequence match with gap penalty | palette.rs:246-266 | **present** | Palette.tsx `fuzzyScore`: all words in any order rank first, then a subsequence with a gap penalty. |  |
| Matches the category or hint text as well as the label | palette.rs:285 | **present** | Palette.tsx scores `label + hint`. |  |
| English fallback: typing English finds translated items | palette.rs:17-21, 50-58, 286 | **present** | Each item also carries its English label and hint (`tIn("en", …)`). |  |
| Row shows an icon per kind, the label, a category hint and keys | palette.rs:61-72, 364-373 | **present** | Palette.tsx rows: icon, label, category or kind, key. |  |
| Arrow keys wrap around; Enter runs; hovering selects; click runs; Esc closes | palette.rs:355-368 | **present** | Palette.tsx `onKey` wraps; the active row stays in view. |  |
| Folders as items ("Folder") | palette.rs:396-404 | **present** | Palette.tsx:57-62 |  |
| Feeds as items (switch to the feed's view, then open the feed) | palette.rs:186-216, 405-424 | **present** | Palette.tsx: each feed once (legacy listed them twice), hinted "Feed · {view}"; the feed opens in its own view. |  |
| Views as items ("View: Pictures", keys 1–6) | palette.rs:92-104 | **present** | The six "Go to {view}" commands, keys 1–6. |  |
| Lists: Go to list, Edit list, Copy list ID, Copy list URL, Open list page (public lists) | palette.rs:122-184 | **excluded** | owner decision 2026-11-27: lists and smart folders removed (ADR 0017) | — |
| Inboxes: Go to inbox | palette.rs:217-229 | **excluded** | ADR 0015:39-40; blueprint §4 |  |
| Integrations: "Save to {target}" | palette.rs:105-121 | **excluded** | blueprint §4 Drop ("send to" integrations) |  |
| Settings index: "Settings: {name}" opens the right tab (about 40 entries) | palette.rs:230-242; settings.rs:20+ | **partial** | Palette.tsx: "Settings: {tab}" for each tab you can see (8). Legacy indexed about 40 single settings. |  |
| Full-text search from the palette: "Search {this list} for “q”" and "Search everything for “q”", placed first unless a command matched strongly | palette.rs:302-331 | **present** | Palette.tsx: "Search {this list} for …" (not in All or smart folders) and "Search everything for …", first unless a command, feed or folder matched well. |  |

### desktop shell

Rows: excluded 2, later-5 1, partial 1, present 31

#### Desktop shell

| Feature | Legacy ref | Status | Rebuild ref / what is missing | Server on rebuild |
|---|---|---|---|---|
| First-run connect page: enter server URL, server is checked before saving | crates/desktop/ui/index.html, ui/connect.js:30-42, src/lib.rs:232 `choose_mode` | **present** | apps/web/src/features/auth/ConnectPage.tsx; apps/desktop/src/main.rs:292 `connect_server` (checks `GET /meta`) | `GET /api/v1/meta` |
| Local mode ("On this computer", embedded server) choice on connect page | ui/index.html:14-18, src/local.rs, lib.rs:150-166 | **excluded** | Blueprint §4 Drop: "Local mode / embedded server"; §1 "no embedded server in the desktop app"; ADR 0014:53-54 | n/a |
| Switch server (menu item + Settings button) | menu.rs:30,124-129; desktop.rs:271-274 | **present** | DesktopSettings.tsx:27 "Change server" -> /connect, plus Disconnect (new) | n/a |
| Server/connection shown in Settings › Desktop | desktop.rs:246-249,271-274 | **present** | DesktopSettings.tsx:21-25 | n/a |
| Token handling | legacy: remote page loaded in the window with its own cookie (lib.rs:167-188) | **present (better)** | Token in OS keychain, never in JS: apps/desktop/src/keychain.rs, `api_request` main.rs:338 | n/a |
| Tray icon, left-click opens window | lib.rs:526-562 | **present** | apps/desktop/src/main.rs:151 `build_tray` | n/a |
| Tray menu "Open Lumen" / "Quit Lumen" | lib.rs:531,540 | **present** | main.rs:139-146, labels localized via `set_tray_labels` (App.tsx:108-116) | n/a |
| Tray menu "Refresh all feeds" | lib.rs:532-538 (`cmd:app.refresh_all`) | **present** | apps/desktop/src/main.rs `tray_menu` / `refresh_all` (the shell's own connection, so it works with the window closed; `Connection::refresh_all`); the tray also lists the unread count | `POST /api/v1/refresh` |
| Tray tooltip "Lumen · N unread" | lib.rs:257-263 | **present** | main.rs:116-131 (+ macOS menu-bar title count) | n/a |
| Dock / taskbar unread badge | lib.rs:264-268 | **present (better)** | main.rs:133-136; fed by Rust-held SSE (events.rs) so it stays right with the window closed | `GET /api/v1/events` |
| Setting "Unread count on the app icon" (toggle badge off) | desktop.rs:203-211,266-270 (`ui.dock_badge`) | **present** | DesktopSettings.tsx toggle → `set_dock_badge`; kept in `shell.json` (config.rs `dock_badge`) so it holds with the window closed; main.rs `badge_count` | n/a (shell setting) |
| Setting "Open at login" | desktop.rs:255-259; lib.rs:362-365 | **present** | DesktopSettings.tsx:47-62; main.rs:366 `set_start_at_login` (off by default) | n/a |
| Launch at login starts hidden in the tray (`--hidden`) | lib.rs:584-586,637-641 | **present** | main.rs: autostart registered with `--hidden`; `starts_hidden` builds the window hidden; window-state no longer restores visibility | n/a |
| Setting "Keep running in the tray when the window is closed" | desktop.rs:260-264; lib.rs:651-663 | **present** | DesktopSettings.tsx:63-78; main.rs:620-633 | n/a |
| Single instance (second launch focuses the first) | lib.rs:579-581 | **present** | main.rs:568-570 | n/a |
| Window state memory (size/position) | lib.rs:582 | **present** | main.rs:573 | n/a |
| macOS Dock click re-opens hidden window | lib.rs:672-673 | **present** | main.rs:651-656 | n/a |
| Deep links `lumen://subscribe?url=`, `feed:` -> Add feed dialog prefilled | links.rs:20-49; desktop.rs:120-125 | **present** | apps/desktop/src/links.rs; App.tsx:72-91 opens add-feed with URL | `POST /api/v1/subscriptions` |
| Deep link `lumen://entry/{id}` -> open entry | links.rs:39-44; desktop.rs:126-129 | **present** | App.tsx:78-79 (`?entry=id`) | `GET /api/v1/entries/{id}` |
| Deep links that arrive before the page is ready are queued | lib.rs:68,137,227 (`pending_link`, one) | **present (better: a queue)** | main.rs `pending_links` + `take_deep_links` | n/a |
| Native app menu: Lumen (About, Settings… Cmd+,, Account…, Switch Server…, Check for Updates…, Hide/Show all, Quit Cmd+Q) | menu.rs:21-43 | **present** | apps/desktop/src/menu.rs `spec` (Check for Updates… only when the updater is compiled in; Services/Hide Others/Show All on macOS), localised through `set_menu_labels` (locales `shell.*`) | n/a |
| Native menu File: Add Feed… (Cmd+N), Discover…, Refresh All Feeds (Cmd+Shift+R), Import or Export OPML…, Close Window | menu.rs:44-61 | **present** | menu.rs; Refresh All runs the new `app.refresh_all` command (registry.ts, no default web key: browsers keep Mod+Shift+R) | `POST /api/v1/refresh` |
| Native menu Edit: undo/redo/cut/copy/paste/select all + Command Palette… | menu.rs:62-77 | **present** | menu.rs (the editing items on macOS only: on Windows and Linux the web view handles those keys and a menu accelerator would take them) | n/a |
| Native menu View: Reload (Cmd+Alt+R), Full screen | menu.rs:78-87 | **present** | menu.rs (Full Screen on macOS) | n/a |
| Window › Always on Top (checkable) | menu.rs:96-103,135-144 | **present** | menu.rs check item; main.rs `on_menu` keeps the check mark and the window in step | n/a |
| Help: Keyboard Shortcuts, Lumen on GitHub; About panel with version + website | menu.rs:14-26,106-114,145-147 | **present** | menu.rs: Help (Keyboard Shortcuts → `app.help`, website = the crate's `repository`), About panel with version, website and licence | n/a |
| Menu items run web commands (`lumen-command` event bridge) | lib.rs:110-119; desktop.rs:166-175 | **present** | `lumen://command` `{id}` (menu.rs `PAGE_COMMANDS`) → features/commands/shellCommands.ts (only registry ids and `desktop.switch_server`; outside the reader, pages open directly and other commands wait for it) | n/a |
| Manual "Check for updates" + install and restart | desktop.rs:133-155,275-281; lib.rs:384-434 | **present** | DesktopSettings.tsx:80-121; main.rs:452,472 | n/a |
| Background update check 20 s after start, toast "Lumen X is available / Restart to update" | lib.rs:436-450; desktop.rs:172 | **present (better: daily)** | apps/desktop/src/updates.rs (20 s after start when the last check is a day old, then daily, an hour after a failure; each version announced once) → `lumen://update` → App.tsx toast with "Restart to update" (installs only on click) | n/a |
| "This build doesn't update itself" when no updater key | desktop.rs:277 | **present** | DesktopSettings.tsx:83 `desktop.no_updater` | n/a |
| External links open in the system browser (navigation, target=_blank, in-page click) | lib.rs:466-475,517-521; desktop.rs:192-201 | **present** | main.rs:544-555 `on_navigation`/`on_new_window` + `is_embed_url` allow-list for video embeds | n/a |
| Downloads (backups, images, attachments) saved to Downloads under a safe unique name | lib.rs:476-516 | **partial** | OPML (`export_opml`) and files the page makes (data export, rules, quote cards: `save_export`, lib/save.ts) go to Downloads (apps/desktop/src/files.rs: cleaned name, allowed types, `create_new`, symlink-safe). Image and attachment download links still open the original in the browser (no `on_download` handler) | `GET /api/v1/opml`, `GET /api/v1/account/export` |
| Desktop notifications (`notify` command used by rules / new entries) | lib.rs:293-303 | **present** | apps/desktop/src/notify.rs + main.rs `show_notification`: from the Rust-held stream, only while the window is hidden or unfocused, at most 4 a minute, click opens the entry (deep link); off switch in DesktopSettings.tsx | `notify` SSE event |
| MCP OAuth sign-in window | lib.rs:322-345 | **later (5)** | Phase 5 (MCP; blueprint §9) | no endpoint |
| iPhone app: badge permission, Safari for links, App Store update text, phone connect page | lib.rs:42-49,269-291; ui/connect.js:20-27; desktop.rs:109-112,253 | **excluded** | Blueprint §2 "Mobile: Native later. Delete the Tauri iOS work completely."; §4 Drop "the Tauri iOS app"; ADR 0014:51-52 | n/a |

### integrations

Rows: excluded 6

#### Integrations

| Feature | Legacy ref | Status | Rebuild ref / what is missing | Server on rebuild |
|---|---|---|---|---|
| "Save to…" menu (built-in + custom targets, set-up link) | integrations.rs:92-145 | **excluded** | Blueprint §4 Drop "send to" integrations (REBUILD-BLUEPRINT.md:108-111); ADR 0014:53-54 |  |
| Built-in integration catalogue: search, categories, On / Off / Needs setup chips | integrations.rs:151-227 | **excluded** | same |  |
| Per-integration settings form: turned on, secrets, Notion database and field loader | integrations.rs:241-380 | **excluded** | same |  |
| Custom integrations: HTTP request (method, headers, body, placeholders) or URL scheme | integrations.rs:382-538 | **excluded** | ADR 0015:39-40 "webhooks and integration actions"; blueprint:108 |  |
| Preview a custom integration against the open entry | integrations.rs:455-470, 533 | **excluded** | same |  |
| Export / import integration settings (with or without secrets) | integrations.rs:229-235 | **excluded** | same |  |

### admin

Rows: excluded 1, later-6 2, missing 2, partial 3, present 17

#### Admin and server settings

| Feature | Legacy ref | Status | Rebuild ref / what is missing | Server on rebuild |
|---|---|---|---|---|
| Users / admin tab visible to admins only | settings.rs:151, 170-171 | **present** | `features/settings/SettingsPage.tsx:24, 38, 66` |  |
| "Anyone can create an account" toggle | auth.rs:434-453 | **present** | `features/settings/ServerAdmin.tsx:29-86` sets registration to open / invite-only / closed (`PUT /api/v1/admin/settings`), which covers more than the old toggle |  |
| Users list (name/email, Admin/Disabled/You pills, last sign-in) | auth.rs:454-506 | **present** | `features/settings/Users.tsx` (Settings → Users): search, counts, feeds held, last active, joined | `GET /api/v1/admin/users?q=` |
| Make admin / remove admin | auth.rs:475-478 | **present** | `Users.tsx` row menu (removing your own admin asks first; the last admin is refused) | `PATCH /api/v1/admin/users/{id}` (`is_admin`) |
| Set a user's password (admin types it in `window.prompt`) | auth.rs:479-484 | **present** | `Users.tsx`: `confirmAction`, then the server-made password is shown once with Copy (no `prompt()`) | `POST /api/v1/admin/users/{id}/reset-password` |
| Disable / enable a user (signs them out) | auth.rs:486-489 | **present** | `Users.tsx` (disabling asks first; you can't disable yourself) | `PATCH /api/v1/admin/users/{id}` (`disabled`) |
| Delete a user and their library (confirm) | auth.rs:490-499 | **present** | `Users.tsx` (`confirmAction`) | `DELETE /api/v1/admin/users/{id}` |
| Add a user with a starting password and an admin flag | auth.rs:420-433, 507-527 | **partial** | Replaced by invite codes (a rebuild decision): `ServerAdmin.tsx` `Invites` (create with a note, code shown once, used/expired/open state, delete). An account can't be created directly or created as admin | no create-user endpoint; `POST/GET /api/v1/admin/invites`, `DELETE /api/v1/admin/invites/{id}` |
| Subscription cap per account (new in the rebuild) | (none) | **present** | `ServerAdmin.tsx:63-78` |  |
| Refresh interval default / shortest / longest | settings.rs:754-762 | **present** | `features/settings/ServerFetch.tsx` `Refresh` (minutes; the environment's values shown as defaults). Applies live: the refresher reads `LiveSettings` | `GET/PUT /api/v1/admin/settings/fetch` (`refresh`) |
| Feeds fetched at once / per website | settings.rs:763-766 | **partial** | Shown read-only in `ServerFetch.tsx` `Outbound`; still `FETCH_WORKERS`, `FETCH_PER_HOST` (the worker's pool is sized at start) | `fetch_workers`, `fetch_per_host` in the fetch settings (read-only) |
| Request timeout | settings.rs:767-768 | **present** | `ServerFetch.tsx` `Outbound` (5–300 s; the fetcher is rebuilt live) | fetch settings (`outbound.timeout_secs`) |
| RSSHub instance + access key | settings.rs:772-777 | **present** | `ServerFetch.tsx` `Rsshub`; keys are never shown (an empty field keeps the saved key for the same address). Turning it on or off updates `meta.features` and the SSRF guard's allowance at once | fetch settings (`rsshub`), validated by `rsshub::validate_instance` |
| RSSHub fallback instances, tried in order | settings.rs:778-793 | **present** | `ServerFetch.tsx` `Rsshub` (up to 10, each with an optional key); also `RSSHUB_FALLBACKS` | fetch settings (`rsshub.fallbacks`) |
| Outbound user agent | settings.rs:795-797 | **present** | `ServerFetch.tsx` `Outbound` | fetch settings (`outbound.user_agent`) |
| Proxy for feed requests | settings.rs:798-800 | **partial** | Shown read-only (credentials left out) in `ServerFetch.tsx`; still `FETCH_PROXY`. Not editable from the web page: a proxy resolves names itself, so the SSRF guard can only check IP literals through it | `proxy` in the fetch settings (read-only) |
| Retention: delete read entries older than N days (starred / read later kept) | settings.rs:802-808 | **present** | `ServerFetch.tsx` `Storage`; hourly job `server/src/upkeep.rs` → `store/src/retention.rs` (read by every subscriber, not starred or saved, not a feed's newest 200, nothing referencing it; batches of 500, 50,000 per run); also `RETENTION_DAYS` | fetch settings (`retention`) |
| Reset fetch settings / media settings to defaults (per section) | settings.rs:362-376, 810, 923-926 | **present** | "Use the server default" per section in `ServerFetch.tsx` | `PUT /api/v1/admin/settings/fetch` `reset: [...]` |
| Image cache size on disk (MB, 0 = off) | settings.rs:916-918 | **present** | `ServerFetch.tsx` `ImageCache`; disk cache `api/src/image_cache.rs` used by the image proxy and its thumbnails (a week per image, trimmed to 80% when full; 1 GB by default, under `LUMEN_DATA_DIR`); also `IMAGE_CACHE_MB`, `IMAGE_CACHE_DIR` | fetch settings (`image_cache`) |
| Work out image sizes (stop layout jumps) | settings.rs:919 | **missing** | No width/height in the entry schema | no endpoint |
| Blurred placeholders (blurhash) | settings.rs:920 | **missing** | none | no endpoint |
| Compact database (vacuum) | settings.rs:968-992 | **later (6)** | Blueprint §9 phase 6 "admin tools" (docs/REBUILD-BLUEPRINT.md:194). Postgres autovacuum makes this mostly moot. Not ported in B8 for that reason | no endpoint |
| Rebuild search index | settings.rs:993 | **later (6)** | Blueprint:194 "admin tools". Not ported in B8: the index is a generated column Postgres keeps current (migration 0003), so there is nothing to rebuild | no endpoint |
| Empty the image cache (reports MB freed) | settings.rs:994-1004 | **present** | `ServerFetch.tsx` `ImageCache` (`confirmAction`, toast with MB freed) | `POST /api/v1/admin/image-cache/clear` |
| Download a full database backup (all accounts; needs secret.key) | settings.rs:1007-1011 | **excluded** | Owner decision (2026-11-27, table above): dropped for `pg_dump` (`apps/server/README.md` "Back up") plus the per-user export, `features/settings/Account.tsx` `YourData` | `GET /api/v1/account/export` (per user) |

### misc

Rows: excluded 3, later-5 1, partial 1, present 47

#### Toasts and undo

| Feature | Legacy ref | Status | Rebuild ref / what is missing | Server on rebuild |
|---|---|---|---|---|
| Toasts: at most 4, auto-dismiss, close button | state.rs:398-406, 622-645 | **present** | components/Toasts.tsx:16-32 (5 kept, 8 s) |  |
| Error toasts styled apart and kept longer (7 s) | state.rs:404-406, 639 | **present** | Toasts.tsx: `toastError` toasts carry a danger rule and tint, are announced as alerts and stay 12 s (B13) | n/a |
| Toast with an action button | state.rs:426-434 | **present** | Toasts.tsx:40-47 (whole toast is the action) |  |
| Undo toasts plus a ⌘Z undo stack (20 deep, each undo runs once, "Nothing to undo") | state.rs:408-424, 469-475 | **present** | lib/undo.ts `offerUndo` (20 deep, each runs once) + components/Toasts.tsx action label | |

#### Helpers

| Feature | Legacy ref | Status | Rebuild ref / what is missing | Server on rebuild |
|---|---|---|---|---|
| Relative times ("now", 5m, 3h, 2d, then a short date) | util.rs:31-56 | **present** | i18n/index.ts:69 |  |
| Image proxy toggle | util.rs:86-93 | **present** | media.ts:105-110 (also used automatically for `http:` images on `https:` pages) |  |

#### Routing and URLs

| Feature | Legacy ref | Status | Rebuild ref / what is missing | Server on rebuild |
|---|---|---|---|---|
| `/` All articles | router.rs:41,81 | **present** | App.tsx:129 |  |
| `/{view}` (e.g. `/pictures`, `/videos`) | router.rs:42,89 | **present** | `/view/{0-5}`; old `/pictures` links redirect there (features/layout/legacy.ts `legacyPath`, the `*` route in App.tsx) (B13) |  |
| `/{view}/feed/{id}` | router.rs:43,90-93 | **present** | `/feed/:feedId` (the feed's own view picks the layout); old links redirect (legacy.ts) (B13) |  |
| `/{view}/folder/{id}` | router.rs:44,94-97 | **present** | `/folder/:folderId` covers every view; old links redirect (legacy.ts) (B13) |  |
| `/starred`, `/later` | router.rs:45-46,82-83 | **present** | App.tsx:135-136 |  |
| `/history` | router.rs:47,84 | **present** | App.tsx route | `GET /api/v1/entries?history=true` |
| `/everything` | router.rs:48,85 | **present** | `/` is everything; `/everything` redirects there (legacy.ts) (B13) |  |
| `/list/{id}` | router.rs:49,86 | **excluded** | owner decision 2026-11-27: lists and smart folders removed (ADR 0017) | — |
| `/inbox/{id}` | router.rs:50,87 | **excluded** | ADR 0015:39-40 |  |
| `/smart/{id}` | router.rs:51,88 | **excluded** | owner decision 2026-11-27: lists and smart folders removed (ADR 0017) | — |
| Search in the address: `…/search/{query}` (searches that list; old `/search/x` links search All) | router.rs:53-55,79,259 | **present** | `?q=` (state.ts); old `…/search/x` links (and `/search/x`, which searches All) redirect to `?q=` (legacy.ts) (B13) | `GET /api/v1/entries?q=` |
| Open entry in the address: `…/entry/{id}` (opens quick look on wide layouts) | router.rs:56-58,78,130-144 | **present** | `?entry=` (state.ts), also the target of desktop deep links; old `…/entry/42` links redirect to it (legacy.ts) (B13) |  |
| History behaviour: changing lists pushes, opening entries replaces (Back leaves the list rather than stepping through entries) | router.rs:182-190 | **present** | layout/state.ts `open` / `close` replace the step; lists still push. e2e/4-keyboard.spec.ts checks that Back leaves the list. |  |
| Back / Forward restore the list, search and open entry | router.rs:195-203 | **present** | @solidjs/router; state derives from the URL (state.ts:1-3) |  |
| Unknown paths show All | router.rs:62,98 | **present** | App.tsx:138 (`*` redirects to `/`) |  |

#### App shell, layout, onboarding, about

| Feature | Legacy ref | Status | Rebuild ref / what is missing | Server on rebuild |
|---|---|---|---|---|
| Sign-in gate: loading state, then the app or the auth screen | main.rs:52-88 | **present** | AuthGate.tsx:21-55 | `GET /api/v1/auth/session` |
| "Can't reach Lumen" screen with Try again | main.rs:72-78 | **present** | AuthGate.tsx:40-47 |  |
| Account language follows you to new devices | about.rs:50-54 | **present** | The language is a synced preference (i18n/index.ts: it follows the account; B7) | `/api/v1/account/preferences` |
| Follow the OS light/dark switch live | main.rs:107-114 | **present** | CSS `prefers-color-scheme` when the theme is "system" (prefs.ts:43; base.css:23) |  |
| Three panes (sidebar, list, reader) | main.rs:148-169 | **present** | ReaderLayout.tsx:29-68 |  |
| Resizable sidebar (200–420 px, drag, double-click reset, arrow keys with Shift for big steps, saved, mirrored for right side) | main.rs:137-141,159,219-277 | **present** | features/layout/Resizer.tsx: drag, double-click reset, arrow keys (Shift for 40 px), Home/End, mirrored for the right side; saved per device (`device.sidebarWidth`) (B13) | n/a |
| Resizable entry list (300–640 px) | main.rs:142-146,163 | **present** | features/layout/Resizer.tsx (`device.listWidth`), where the list and the reader sit side by side (B13) | n/a |
| Hide the sidebar on wide screens (`⌘B`) | main.rs:150 | **present** | `layout.sidebar` (`mod+b`, `sidebarHidden`; keyboard.css) | n/a |
| Wide mode: list at full width, entries open in a quick-look window over it (backdrop click or Esc closes) | main.rs:161-165,204-217 | **partial** | "wide" layout shows the reader instead of the list (app.css:290-312). No overlay. |  |
| Medium widths (≤1100 px): two panes, the reader replaces the list | input.css:325-330 | **present** | app.css:263-288 (`data-layout="auto"`) |  |
| Phone (≤720 px): one pane at a time | input.css:332-341; main.rs:155 | **present** | app.css:314-360. The sidebar is a drawer with a scrim (ReaderLayout.tsx:48-54), plus a menu button (Timeline.tsx:175-182) and a back button (Reader.tsx:93-100). |  |
| "Reconnecting to the server…" banner while live updates are down | main.rs:166-168 | **present** | features/layout/Reconnecting.tsx: after live updates worked and then stayed down 3 s (B13) | `GET /api/v1/events` |
| Corner toolbar: Settings, Rules, Import/export OPML, theme toggle (sun/moon), Keyboard shortcuts | main.rs:279-309 | **present** | Settings in the sidebar's tools; Rules, Import and export, Keyboard shortcuts and the theme (sun/moon) in the sidebar's foot (Sidebar.tsx `sidebar-foot`) (B13) |  |
| Save pending UI-settings changes on `pagehide` | main.rs:134-135 | **present** | Prefs are written synchronously to storage on change (prefs.ts:14-17). |  |
| Crash screen on panic: message, details, Reload, Report the problem | about.rs:257-288; main.rs:47 | **present** | components/CrashScreen.tsx in an ErrorBoundary around the app: message, Reload, Copy details, Open in safe mode, Report the problem, the details (B13). `?crash` tests it in development or with `lumen.dev` set | n/a |
| First-run welcome tour for an empty library (4 steps, Skip, Next, "{n} of 4") | about.rs:38-64, 98-189 | **present** | features/layout/Welcome.tsx: not a modal tour but hints in a new account's empty list (add a feed, Discover, OPML, shortcuts, starter feeds, look, when things count as read), dismissed with "Hide these tips" (`welcomeDone`, synced) or by following a first feed (B13) | n/a |
| Tour step 1: pick a theme (Light, Dark, Match system) | about.rs:139-147 | **present** | Welcome.tsx "Look": Light / Dark / Same as the system (B13) | n/a |
| Tour step 2: starter feeds (8 public feeds: HN, NASA IOTD, BBC World, Ars, The Verge, xkcd, Smashing, Rust Blog) or "Import an OPML file instead…" | about.rs:14-36, 148-161, 104-126 | **present** | Welcome.tsx "Something to read": the 8 legacy starter feeds, followed one by one, or Import OPML (B13) | `POST /api/v1/subscriptions` |
| Tour step 3: when things count as read (on open / also on scroll / once on screen) | about.rs:128-134, 162-170 | **present** | Welcome.tsx: When I open them / Also when I scroll past / As soon as they've been on screen (the mark-read preferences) (B13) | n/a |
| Tour step 4: AI set-up prompt | about.rs:171-175 | **later (5)** | Phase 5 |  |
| "Show the welcome tour again" | about.rs:252 | **present** | Settings › About › Show the welcome tips again (a dialog, Welcome.tsx `WelcomeDialog`) (B13) | n/a |
| "Lumen was updated to {version}" toast with a "What's new" link after a server upgrade (remembers the seen version) | about.rs:65-77, 81-96 | **present** | features/layout/FirstRun.tsx: compares `server_version` with the synced `seenServerVersion` once preferences settled; the toast's action opens What's new (B13) | `GET /api/v1/meta` |
| Warn when the client is older than the server supports | (not in legacy) | **present** | Rebuild-only: VersionBanner.tsx:16-28 | `GET /api/v1/meta` (`min_client_version`) |
| Settings › About: server version, desktop app version, licence line | about.rs:191-234 | **present** | settings/About.tsx: app, server and desktop versions, licence line, credits (B13) | `GET /api/v1/meta` (`server_version`) |
| About: What's new, Source code, Report a problem links | about.rs:235-238 | **present** | settings/About.tsx (lib/about.ts `REPO`) (B13) | n/a |
| About: Copy diagnostics (server, desktop, browser, language, screen size) | about.rs:210-228, 239 | **present** | settings/About.tsx, lib/about.ts `diagnostics` (B13) | n/a |
| About: tips list | about.rs:242-251 | **present** | settings/About.tsx (B13) | n/a |
| index.html: viewport-fit=cover, color-scheme | index.html:5-6 | **present** | apps/web/index.html |  |
| index.html: favicon (inline SVG) | index.html:11,14 | **present** | apps/web/public/favicon.svg (follows the colour scheme), linked from index.html (B13) | n/a |
| index.html: theme-color for light and dark | index.html:7-8 | **present** | apps/web/index.html (B13) | n/a |
| index.html: meta description | index.html:9 | **present** | apps/web/index.html (B13) | n/a |
