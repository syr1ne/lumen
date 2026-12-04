# Lumen architecture

How the rebuilt Lumen fits together. The decisions behind it are in
[ADR 0014](ADR/0014-rebuild-architecture.md); the plan and phases in the
[blueprint](REBUILD-BLUEPRINT.md).

```
                    lumen-server (Rust, Postgres)
                    REST /api/v1 + SSE, openapi.json
          ┌──────────────────┼───────────────────────┐
     Web client        Android client           iOS client
 (TypeScript, Solid)   (Kotlin, later)          (Swift, later)
          │
 Windows / macOS / Linux: one Tauri shell wrapping the web client
```

Every client needs a server. The only contract between them is
`apps/server/openapi.json`, generated from the server code and checked by `scripts/check.sh`.

## Server (`apps/server`)

One Cargo workspace, five crates, layered so each knows only the ones below:

| Crate | Owns | Depends on |
|---|---|---|
| `lumen-core` | Outbound HTTP through the SSRF guard, feed parsing, HTML sanitising, discovery, OPML, popular-site mapping, RSSHub routes and their catalogue, page-to-feed scraping | nothing of ours |
| `lumen-store` | PostgreSQL: migrations and every SQL query | nothing of ours |
| `lumen-api` | Axum routes under `/api/v1`, authentication, CSRF, rate limits, SSE, the OpenAPI document | core, store |
| `lumen-ai` | AI providers (Phase 5) | |
| `lumen-server` | The binary: configuration, the refresh worker and scheduler, startup, static web files | api, core, store |

### Data model

- **Feeds are shared.** A feed URL is one row in `feeds`, fetched once however
  many people follow it. Its entries (`entries`) are shared too.
- **What a person sees is theirs.** `subscriptions` (title, folder,
  category, order), `folders` (a tree per user) and `entry_states` (read,
  starred, read later) all carry a `user_id`. No `entry_states` row means
  unread.
- **Categories** (migration 0017, [ADR 0018](ADR/0018-categories-and-hidden-feeds.md)).
  A subscription's `view_type` (0 articles to 5 notifications) is its
  category; every folder has a `category` and holds only that category's
  feeds, and subfolders have their parent's. Deferred constraint triggers
  check this when a transaction commits (SQLSTATE `LU001`, a 422); the
  store refuses such changes first, moves a feed whose category changes out
  of a folder of another category, and changes a top folder's subtree and
  feeds together. `PATCH /folders/{id}` with `parent_id` and `category`
  moves a folder into another category (a sidebar drag, ADR 0021): the
  folder, its subfolders and their feeds in one transaction. A folder
  PATCH is saved whole or not at all: its settings, the move and the name
  and place commit together (`Store::patch_folder`).
- **Library settings** (migration 0006). A subscription has a refresh
  interval, a pause flag and "fetch full text on arrival"; a folder has an
  icon, a colour and the same two settings. NULL means "as the folder
  says": the SQL function `folder_inherited(folder_id)` walks up the tree
  to the nearest folder that sets each one. Because feeds are shared, the
  scheduler combines every subscriber's wishes (below). Migration 0015 adds
  how a folder's timeline looks: `entry_order` (newest / oldest) and
  `pictures_layout` (masonry / grid); the client takes the nearest
  folder's entry order, else the account's preference (it no longer uses
  `pictures_layout`: Pictures are always masonry, ADR 0022).
- **Hidden feeds** (migration 0017, ADR 0018). `subscriptions.hidden` and
  `folders.hidden`; a hidden folder hides everything inside it
  (`hidden_folders(uid)`, `hidden_feeds(uid)`). See "Hidden feeds" below.
- A starred, saved or highlighted entry stays visible after unsubscribing,
  and its feed survives the hourly sweep of feeds nobody follows.
- **Mark all read covers what the list showed** (migration 0021, lu-82n).
  A refresh that stores entries stamps them, as its last step, with the
  next number from the one-row `entry_seq` (`entries.stored_seq`); the row
  lock is held until commit, so the numbers follow commit order (ids and
  `inserted_at` follow when rows were inserted, which a slow refresh can
  put before a list it isn't in). A list's first page reads
  `entry_seq.last` in the same snapshot as its entries (a repeatable-read
  transaction) and returns it as `stored_up_to`; `POST /entries/mark-read`
  with that `stored_up_to` (also mark above / below) leaves anything stored
  later, and `entries_added` carries its `stored_seq` so clients can tell
  which arrivals a list doesn't show yet. Entries from before 0021 have no
  number and count as older than every list. `until` (a time) is still
  accepted from older clients.
- Every store method that acts for a user takes the user id and filters by it
  in SQL. A row that belongs to someone else is "not found".

### Requests

- **Browsers** sign in and get an HttpOnly, `SameSite=Strict` session cookie,
  which expires after 30 days unused. When the server knows it is served
  over https (an https `PUBLIC_URL`, or a trusted proxy's
  `X-Forwarded-Proto: https`) the cookie is `__Host-lumen_session`
  (`Secure`, `Path=/`, no `Domain`), so a site on a sibling subdomain can't
  plant one (login CSRF). A `lumen_session` cookie from before is still
  accepted, loses to a `__Host-` one sent with it, and moves to the new
  name on its next request; over plain http (LAN use) the cookie stays
  `lumen_session`. Cookie-authenticated writes, and the
  public sign-in and sign-up forms, must come from Lumen's own origin
  (`Sec-Fetch-Site`, else `Origin` against `Host`).
- **Apps** (desktop, later mobile) sign in with a `device_name` and get a
  bearer token instead. Tokens last until revoked in Settings.
- Every error is `{ "error": code, "message": text }` JSON, also the ones
  Axum writes before a handler runs (a malformed body, a path id that isn't
  a number, a body over the limit). Every `/api/` answer carries
  `Content-Security-Policy: default-src 'none'; frame-ancestors 'none';
  sandbox` (unless it sets its own, as the image proxy does) and `nosniff`.
- Only SHA-256 hashes of session tokens and invite codes are stored. Passwords
  use Argon2id, a few hashes at a time server-wide (each takes 19 MiB).
  Accounts sign in with a username (3 to 32 of `a-z 0-9 . _ -`,
  case-insensitive; Lumen sends no mail). Failed sign-ins are limited per
  address and per username, and sign-ups per address; browsers and apps
  that signed in before (`known_devices`) skip the per-username lock, so
  strangers can't lock the owner out ([ADR 0023](ADR/0023-usernames-and-known-devices.md)).
  The known-device cookie (`lumen_device_{id}`, path `/api/v1`, so sign-in and a password change both see it) keeps
  its name over https (`__Host-` needs `Path=/`; `__Secure-` doesn't stop
  a sibling subdomain); instead every key sent under that name is tried
  (up to four), so a planted cookie can't hide the browser's own.
- Accounts: the first one is the admin. After that, registration is open,
  invite-only (the default) or closed, as the admin sets. The last enabled
  admin can't be removed, demoted, disabled or delete their own account.
  Each account has a subscription cap (2000 by default; admin setting).
- **Account changes** (`/api/v1/account/…`): changing the username, deleting
  the account and creating an API token ask for the password again (counted
  against the sign-in limits). API tokens are a third session kind
  (`token`, migration 0009): named bearer tokens with full access, shown
  once, revoked in the device list. `GET /account/export` returns one JSON
  file with everything the account holds (OPML inside), 5 per hour. It is
  read from the database first, then written out as it is sent (64 KB at a
  time, each saved entry let go once written), so the data is held once and
  the file never whole. A client that keeps the connection but takes
  nothing for two minutes is given up on (the writer's thread and the
  export are let go; the answer ends with an error).
- **Per-account limits** (`lumen-api::limits`, in memory) stop one account
  from monopolising what the server shares, well above what reading asks:
  full texts and transcripts the server fetches, 60 a minute (a full text
  already stored is free); pictures the image proxy fetches from their
  hosts, 600 a minute (cache hits, copies already being made and copies
  made from kept ones are free, so a Pictures page of 50 new pictures costs
  50); and two originals over 12 MB downloading at once (three
  server-wide). Image work shared by requests belongs to no account: the
  request that starts it pays first (a fetch, and a slot for a large
  original), one joining it pays nothing even past its limits (it fetches
  nothing more), and an account past its limits can't start any, so it
  never passes its refusal to another account asking for the same picture; event streams, 16 open at once (see Live updates). A
  refusal is a 429 `rate_limited` with `Retry-After`.
- **Admin** (`/api/v1/admin/…`, `Admin` extractor): the user list (search,
  counts), make/remove admin, disable (ends the sessions), reset password
  (server-made, shown once), delete. Admin actions are logged with ids
  only, never a username, a name or a password.
- **Fetch settings** (`lumen-api::fetch_settings`, `GET/PUT
  /admin/settings/fetch`): refresh bounds, user agent and timeout, RSSHub
  and its fallbacks, retention and the image cache. The environment gives
  the defaults; a section the admin saves (`server_settings`, key `fetch`)
  wins until reset. Saving applies at once: `LiveSettings` is shared with
  the refresher and the background jobs, the `Fetcher` rebuilds its client
  (clones share it), and the SSRF guard's RSSHub hosts are replaced. Other
  processes reload the row every minute. RSSHub keys are never sent back;
  an empty key keeps the saved one only for the same address. The proxy,
  `FETCH_WORKERS` and `FETCH_PER_HOST` stay environment-only.

### Background work

Jobs live in the `jobs` table and are claimed with `FOR UPDATE SKIP LOCKED`.
Several server processes could share them, and a job whose worker died is
reclaimed after ten minutes; should the first worker still finish, only the
job's new holder can complete, fail or hand it back. At shutdown the worker stops claiming jobs
while HTTP drains, gives running jobs 5 s to finish, then stops the rest
and hands them back to the queue (unlocked, the attempt not counted).

- **Scheduler** (every 30 s): queues a `refresh_feed` job for each due feed
  that has a subscriber who hasn't paused it. A dedupe key keeps one queued
  refresh per feed, and feeds already queued (waiting for a busy host,
  say) don't take places in a pass's batch of 1,000.
- **Refresh**: a conditional GET (ETag / Last-Modified) through the SSRF guard,
  at most `FETCH_PER_HOST` at a time per host. As many more jobs for a host
  may wait for a turn; past that, a job for the host (refresh or full text)
  goes back to the queue for 2–5 s without using an attempt, so one slow
  host (an RSSHub instance, say) can't take every worker slot. Then
  lumen-core parses and sanitises the feed, and new entries are stored,
  deduplicated by guid and by a hash of URL and title (an item without a
  link by its guid only: the same title doesn't make two posts one,
  lu-i8c). One query first finds the items stored before and unchanged;
  only new and changed items are written.
  - **New entries** commit in one transaction with subscribers' rule
    actions (read, star, read later, hide) and their full-text jobs, so a
    refresh that fails or stops before the commit stores nothing and the
    next one sees the same entries as new. After the commit nothing fails
    the refresh: subscribers are told (new entries, rule notifications)
    and recording the fetch (validators, next check) is logged when it
    fails, leaving the feed due. The feed's title and site are written
    before the rules run, so rules see them.
  - **Next check:** about a quarter of the feed's average gap between posts,
    never sooner than its TTL or `Cache-Control` hint, within the configured
    bounds and with ±10% jitter. Subscribers' intervals (their own or their
    folder's) override it: when every active subscriber sets one, the
    shortest wins; when only some do, the sooner of that and the automatic
    schedule. Never below the configured minimum. Shortening an interval
    pulls the next check in at once.
  - **Full text on arrival:** when an active subscriber asks for it, each
    new entry (at most 20 per refresh) gets a `full_text` job that fetches
    the page through the SSRF guard and the per-host limit (5 MB, 20 s) and
    stores the extracted article on the shared entry.
  - **Failures** back off exponentially and honour `Retry-After`.
  - **`rsshub://` feeds** use the configured instance; without one, they're
    refused. RSSHub's error page is read for its reason, and adding a feed
    answers 422 `rsshub_not_found` (no such account or page),
    `rsshub_needs_setup` (the route needs a key or cookie on the instance),
    `rsshub_blocked` (a bare 403 from `rsshub.app`, which refuses feed
    readers; also for a plain `rsshub.app` address) or `rsshub_failed`
    (anything else), with RSSHub's own message as the detail, naming the
    instance that failed. Any other failed fetch is `fetch_failed`, with
    the status and reason in the message; the web client shows that
    reason (at most 200 characters) under its own sentence.
  - **Page-to-feed feeds** (`scrape://…`, ADR 0016) fetch their page (at
    most 5 MB) and run their CSS selectors on a blocking thread instead of
    the feed parser; everything after that is the same.
- **Housekeeping** (two minutes after startup, then hourly): removes expired
  sessions, known devices unused for 400 days and feeds nobody follows.
  A feed stored (or looked up again while unfollowed) in the last 10 minutes
  stays: storing a feed and subscribing to it are separate steps, and a
  sweep in between would break the subscription.
- **Upkeep** (`lumen-server::upkeep`): reloads the admin's fetch settings
  every minute and, when retention is on, runs it hourly
  (`lumen-store::retention`): an entry goes only when it is older than the
  cutoff, every subscriber read it (or a rule hid it), nobody starred it or
  saved it for later, it isn't among its feed's newest 200 and no other
  table has a foreign key pointing at it. It walks one feed at a time in
  batches of 500, at most 50,000 per run. Each deleted entry leaves a
  tombstone (`entry_tombstones`, migration 0020: feed, guid, dedupe hash),
  and a refresh doesn't store an item whose guid or hash has one, so a feed
  that lists more than 200 items (a podcast's every episode) can't bring a
  read one back as new. Full fetches that list a tombstoned item mark it
  seen (at most daily); a tombstone goes once the feed's full fetches
  haven't listed it for 30 days (a paused, failing or unchanged feed keeps
  them), or with its feed.
- **Image cache** (`lumen-api::image_cache`): 1 GB by default (0 turns it
  off), in `image-cache` under the data directory (`LUMEN_DATA_DIR`,
  `/var/lib/lumen` in the image) or `IMAGE_CACHE_DIR`. Proxied images and
  thumbnails are kept on disk for a week, one file per SHA-256 of the
  address (plus the width, for a thumbnail), written atomically; past its
  size the oldest go until it is at 80%. A kept image is served only while
  the SSRF guard would still let its address be fetched (the policy can
  tighten: a second account, other allowed hosts); while private ranges are
  refused, its host's addresses are looked up again, at most once a minute
  per host, whether the name resolved or not, and checks arriving while a
  lookup is under way wait for it (a grid of one host's pictures makes one
  lookup). A name that no longer resolves is refused (it can't be told from
  a private host's). Not through `FETCH_PROXY`, which resolves names
  itself: then only the address's IP literal is checked, as for a fetch.
- **Thumbnails** (`lumen-api::thumbnail`): `/proxy/image?w=` downscales
  JPEG, PNG and WebP pictures (pure Rust, the `image` crate) to one of six
  widths on the blocking pool, at most four at a time, with decoding limits
  against decompression bombs; everything else passes through. Large JPEGs
  and PNGs are scaled while decoding (`jpeg-decoder`, `png`), from originals
  of up to 256 MB. One download makes the 160, 320, 480 and 640 pixel
  copies (the asked-for one answers first); narrower copies come from wider
  cached ones. A large original still downloading after 1.5 s answers a
  1×1 "pending" PNG (`x-lumen-pending`, `no-store`) that the client retries,
  so slow pictures don't hold the browser's six connections; so does one
  whose account already has two large originals downloading (it starts
  once one has finished). A thumbnail over the account's per-minute
  budget is a 429, and the client loads the picture the usual way. Grid tiles
  show the 160 pixel copy first, then the sharp one. The web
  client loads grid tiles, cards and list thumbnails this way by default
  (the desktop app through the shell's `lumen-image:` scheme).
  After a refresh, the refresher warms the first picture of up to 20 new
  entries of feeds shown in Social, Pictures or Videos at 480 pixels (two
  at a time server-wide, never blocking the refresh).

### Managing the library

`lumen-api::manage` serves the feed manager and the sidebar's multi-select:

- `POST /subscriptions/bulk`: one action (move, category, interval, pause,
  full text, hide, mark read, refresh, unsubscribe) on up to 1000 of the
  user's subscriptions, all or nothing (one foreign id, or a hidden one
  while locked, is a 404). Each action is a fixed number of set-based
  queries (`= ANY($1)`, `unnest`), however many ids it names.
- `GET /subscriptions/stats`: entries in the last 30 days and the newest
  entry's time, per subscription.
- `POST /refresh`: queue a folder's feeds or all of them, skipping paused
  feeds, feeds checked in the last minute and failing feeds backing off
  (the same rule as refreshing one subscription); answers 202 with the count.
- `POST /subscriptions/{id}/refresh?force=true`: a re-fetch that ignores
  the feed's ETag / Last-Modified and its back-off (at most every 10 s per
  feed, else 429). The job carries `report_to`; when it ends the worker
  sends that user `feed_refreshed` with the new entries' count or the error.
- Undo: unsubscribing and deleting a folder commit at once.
  `POST /subscriptions/restore` subscribes again by URL with every setting
  (read state was never removed), and `POST /folders/restore` rebuilds a
  deleted folder tree, parents first, and moves its subscriptions back.
  Each restore is one transaction of set-based queries: a refused folder
  (a bad name or setting, the folder cap, the nesting limit) makes none.
  Page-to-feed addresses (`scrape://`) are still looked up one by one
  before it.
  `DELETE /folders/{id}?unsubscribe=true` also unsubscribes the feeds inside.
- OPML import makes the file's folders per category, as the feeds inside
  need them (a folder of articles and videos becomes two folders). A feed
  is checked (address, already followed, the subscription cap) before
  anything is stored, so one it doesn't add makes no folder and no feed row.
  A feed that has no name yet takes its outline's until a fetch finds the
  feed's own (the subscription gets no custom title).

### Discovery

`lumen-api::feeds` and `lumen-api::discovery` serve adding feeds. Everything
that fetches goes through the SSRF guard, stores nothing, and counts against
a per-account limit of 30 lookups, previews and downloads a minute.

- `POST /discover` finds the feeds of a page (its `alternate` links of a
  feed type; a link typed only JSON or XML, such as WordPress's REST API,
  or a `rel="feed"` without a type, when its address serves a feed);
  `POST /discover/preview`
  fetches one (RSSHub fallbacks included) and returns its title, site,
  entry count, posts per week, suggested view, latest entries and whether
  you follow it.
- When the server has an RSSHub instance, an address on it, on a fallback
  (under its path, if it is mounted under one) or on `rsshub.app` is taken
  as its route (`rsshub://<route>`, the query kept without `key` or
  `code`), so the configured instances serve it in turn. Without an
  instance, such an address is an ordinary feed address.
- `GET /rsshub/routes` searches the RSSHub instance's catalogue
  (`/api/namespace`), downloaded on first use and kept in memory for six
  hours per instance; one download runs at a time and a failure is
  remembered for a minute.
- `POST /opml/preview` (a document, or an address downloaded with a 5 MB
  cap) lists folders and feeds,
  each marked new, followed, repeated or unusable. `POST /opml/import`
  imports an include list of them. `GET /opml` takes `folder`, `layout`
  (`folders`, `views`, `flat`) and `rsshub` (`url` or `route`).
- `POST /scrape/preview` and `POST /scrape/subscribe`: page to feed. The
  feed is shared and keyed by page and selectors (`scrape://<hash>`, table
  `feed_scrapes`, migration 0011); see
  [ADR 0016](ADR/0016-page-to-feed-on-shared-feeds.md).

### Hidden feeds

[ADR 0018](ADR/0018-categories-and-hidden-feeds.md). The server keeps hidden
feeds out of every answer unless the session unlocked them; the client
never decides.

- **Unlocking** is per session: `POST /account/hidden/unlock` with the
  account password, or the separate one (`users.hidden_password_hash`,
  Argon2id; set, changed or removed with `PUT /account/hidden/password`,
  which needs the current one and locks every other session). Wrong
  passwords count against the sign-in limits. `sessions.hidden_until` is
  the end of a sliding ten-minute window: the session lookup moves it on
  each request while unlocked (at most every 30 s), and an expired one is
  locked. `POST /account/hidden/lock`, signing out or revoking the session
  end it. Each change sends `hidden_changed`.
- **Locked:** the library, entries (search, starred, read later, history),
  single entries and their highlights (also changing or deleting one by its
  id), playback, full text, transcript and the rule editor's test on one
  entry (404), hiding entries, mark-read, stats, refresh, playback and
  highlight listings, rules scoped to them (the list, its export; by id
  404; naming one as a scope fails as an unknown one; they still run), the
  OPML and data exports, the OPML and feed previews, and changes to hidden
  feeds or folders (404) all leave them out. A hidden folder or
  subscription answers exactly as another account's does, before the rest
  of the request is checked: 404 by id, and 422 `unknown folder` named as
  a parent or destination. `CurrentUser::hidden_unlocked`
  carries the state; `lumen-api::hidden` has the checks and
  `lumen_store::HiddenFeeds` (`Exclude`, `Only`, `Include`) the SQL.
- **Unlocked:** `GET /library?include_hidden=true` adds them (with
  `hidden` flags); `GET /entries?hidden_feeds=true` lists only hidden
  feeds' entries (the Hidden tab, also with `starred`, `read_later` or
  `history`), and `GET /highlights?hidden_feeds=true` their highlights.
  Without it they never appear in other lists, unlocked or not. `include_hidden` on `/opml` and
  `/account/export` adds them; these three need an unlocked session (403
  `hidden_locked`). Unlocked answers carry `x-lumen-hidden: unlocked`.
- Rules' "notify me" (live and push) skips hidden feeds; the desktop
  badge counts `GET /library`, which leaves them out.
- **Live events** are filtered per session: a locked session's stream gets
  no `entries_added`, `feed_updated`, `feed_refreshed` or `notify` for a
  hidden feed, and nothing of what an unlocked session of the account does
  to hidden entries (`entries_changed` leaves their ids out;
  `playback_changed` and `highlights_changed` about one aren't sent). See
  Live updates.

### Search and rules (Phase 4)

- **Search**: a generated `tsvector` ('simple' configuration: title A,
  author and summary B, content text C) with a GIN index, queried with
  `websearch_to_tsquery`. Chinese, Japanese and Korean have no spaces, so
  queries with those characters also match substrings of title and summary
  (`pg_trgm` GIN indexes); a `-term` leaves out entries whose title or
  summary contains it, whichever way they matched. A search narrows the list on screen (ADR 0013)
  and keeps its order, so keyset paging still works.
- **Rules** belong to a user and run when a refresh stores new entries
  (`refresh.rs`): one pass per subscriber that has rules, with compiled
  rules cached per user (rules are compiled, regexes and all, on a
  blocking thread, never on the async workers). Because entries are shared, rule effects are per
  user: read, star, read later and hide write that user's `entry_states`
  (`hidden_at` keeps an entry out of timelines and counts but still opens by
  id); rewrites are applied when the entry is served to that user and are
  never stored (so search sees the original); notify sends a live event;
  "fetch full text" queues the shared article fetch on arrival, and with
  "open the website" it sets the entry's `open_mode` when served to that
  user (the reader then opens full text, or offers the website first).
  The editor previews conditions on the user's newest entries in scope
  (`POST /rules/preview`: at most 1,000 entries; previews and one-entry
  tests share 60 a minute per account, counted before compiling), and rules move between accounts as JSON (`GET /rules/export`,
  `POST /rules/import`, every rule checked and reported on its own).
  See [ADR 0015](ADR/0015-rules-and-lists-on-shared-feeds.md) and
  [ADR 0017](ADR/0017-remove-lists-and-smart-folders.md).

### UI preferences

`GET/PUT /api/v1/account/preferences` holds one JSON document per account
(`user_preferences`, migration 0007): a flat map of preference name → JSON
value that the clients own. The server only bounds it: names of 1-64
characters from `A-Z a-z 0-9 _ . : -`, at most 256 keys, 64 KB of JSON
(413 above that). Each save that changes something bumps `version`; a save
that names an older version is refused with 409 `stale`, so two devices
never overwrite each other silently. The web client syncs it from
`lib/prefsync.ts` (see the client section).

### Playback

`GET/PUT /api/v1/entries/{id}/playback` holds where each user stopped an
entry's audio or video (`entry_playback`, migration 0010): position,
length, and when it was first played to the end ("Played"; a save without
`completed` clears it, position 0 forgets the entry). Saves are scoped to
entries the user can see and checked (finite, 0 to a week).
`GET /api/v1/playback` lists the most recently played (lists use it for
their marks), and `POST /api/v1/playback/import` adds positions a device
kept before sync without overwriting the account's. Each save sends
`playback_changed` to the user's other clients. The web player saves on
pause, seek, every 10 s while playing and on page hide (`fetch` keepalive;
a paused episode only when it moved since its last save, so it never puts
an old position back over another device's), and keeps a device copy
per account (`device.playback.<user id>`) whose unsent saves go out when the network is back, only to that account, and
only when no other device saved that episode since (by the server's clock)
(`features/media/playback.ts`). When the signed-in account changes (sign-out,
or another account signing in, here or in another tab: `features/auth/account.ts`
tells the other tabs) the player stops without saving, and the old account's
unsent saves stay on the device until it signs in again. One player with
sound plays at a time: a video or audio on the page starting pauses the
podcast and the page's others, and the podcast pauses them (muted ones,
such as GIF videos, are left alone; a video site's frame can't be told).
The Media Session handlers are set only while an episode is loaded.

### Highlights

`highlights` (migration 0013) holds the passages each user marked in an
entry: the quote, up to 64 characters of context on each side, its offsets
in the article's text (whitespace collapsed, UTF-16 units, as the web
client counts) and which text it was made on (`feed` or `full`), plus a
colour and a note. `GET/POST /api/v1/entries/{id}/highlights` lists and
adds them, `PATCH/DELETE /api/v1/highlights/{id}` changes or removes one
and `GET /api/v1/highlights` pages through all of them (newest first; words
in the passage, note or entry title; per feed or per category, `view`). Limits: 5,000 characters a
passage, 10,000 a note, 500 highlights an entry, 50,000 a user. The server
stores the anchor and never interprets it; each change sends
`highlights_changed`. The foreign key to `entries` keeps highlighted
entries out of retention, and highlights are in the data export. The web
client finds passages again in `features/highlights/anchor.ts`: it indexes
the article's text once per pass, tries the stored offset, then every
occurrence of the quote scored by context, then the context alone (an
edited passage), and wraps each text-node piece in a `<mark>` so the
markup stays intact.

### Live updates

`GET /api/v1/events` is a per-session Server-Sent Events stream of the
user's events. Events name what changed, carry no data, and clients
refetch:

- `entries_added`, `entries_changed`, `entries_bulk_changed`
- `library_changed`, `feed_updated`
- `feed_refreshed` (with `feed_id`, `new_entries`, `error`): a re-fetch the
  user asked for finished
- `preferences_changed` (with the new `version`): the account's UI
  preferences were saved, possibly on another device
- `playback_changed` (with the `entry_id`), `playback_bulk_changed`: where
  the user is in an episode changed, possibly on another device
- `hidden_changed`: hidden feeds were unlocked or locked, or their
  password changed (check `GET /account/hidden`)
- `highlights_changed` (with the `entry_id`): a highlight in that entry was
  added, changed or deleted
- `resync`, sent when a client fell behind

The hub is an in-process broadcast channel. Multiple replicas would need
Postgres `LISTEN/NOTIFY` here. Streams end at shutdown so graceful shutdown
doesn't hang, and within a minute of their session ending (signed out,
revoked, a password change, the account disabled), so a stream opened
before doesn't go on receiving events. An account has at most 16 streams
open (every tab and device holds one); one more is refused (429 with
`Retry-After`) rather than an open one closed: clients reconnect a stream
that ends at once, so closing the oldest would only move the problem from
tab to tab, while a refused client backs off (the web client up to a
minute, as the desktop shell) and gets in once a tab closes.

While the session has hidden feeds locked, its stream leaves them out (ADR
0018): events naming a hidden feed, and events about entries that the sender
marked as being in hidden feeds (`Events::send_entries`; only an unlocked
session's actions can touch those, so a locked one's cost nothing to mark).
Each stream keeps its session's lock state and the user's hidden feeds
(`hidden_feeds(uid)`) and reads them only when needed: the lock state again
after `hidden_changed` (every unlock, lock and password change sends one)
or a resync, and once the unlock window it last read has run out (requests
move the window on without an event); the hidden feeds, only while locked,
again after `library_changed` (hiding, showing, adding or removing feeds and
folders sends one). An unlocked stream never queries per event; a database
error leaves the event out. Events without ids (`library_changed`,
`entries_bulk_changed`, `playback_bulk_changed`) still reach every stream.

### Web Push (Phase 6)

A rule's `notify` is a live event for open clients and, for browsers that
turned push on, a Web Push (`lumen-api::push`, `lumen-core::webpush`):

- **No third-party service.** Payloads are encrypted per RFC 8291
  (`aes128gcm`) and signed with VAPID (RFC 8292) using the RustCrypto P-256,
  HKDF and AES-GCM crates; a test checks the RFC's own example bytes. The
  server makes its key pair on first start (`vapid_keys`, migration 0014)
  unless `VAPID_PRIVATE_KEY` is set; `VAPID_SUBJECT` (default: the https
  public URL) tells push services how to reach the operator.
- **Endpoints** come from browsers (`/api/v1/push/*`), so deliveries use a
  client of their own: https only, no redirects or proxy, names resolved
  through a guard that always refuses loopback and private addresses
  (whatever `BLOCK_PRIVATE_NETWORKS` says for feeds). Endpoints are checked
  again when stored.
- **Subscriptions** belong to the user and the session that made them:
  signing out, revoking the session or its expiry removes them. A 404 or
  410 from the push service removes one; other failures are shown in
  Settings › Notifications. Each user gets at most 30 automatic pushes per
  10 minutes, tests 5 a minute.
- **Muted and hidden feeds** (`subscriptions.mute_notifications`, ADR 0018)
  get neither the live notification nor the push.

### Security baseline

- **SSRF guard** (`lumen-core::net`), ported from legacy at the same strength.
  Every outbound request goes through `Fetcher`, which checks the first URL and
  each redirect hop, and resolves names through a resolver that drops refused
  addresses.
  - **Always refused:** link-local and metadata addresses, multicast,
    reserved (`240.0.0.0/4`) and similar, including IPv4 embedded in IPv6
    (mapped, translated, NAT64, 6to4, Teredo, compatible).
  - **Refused once the server has two accounts:** loopback and private ranges,
    unless the operator chooses otherwise. Hosts in `ALLOWED_PRIVATE_HOSTS`
    stay reachable on any port; an admin's RSSHub instances only on their own
    port (`crates/core/tests/hardening.rs` holds the hostile cases).
  - **Kept images** (the image cache) are checked against the guard as it is
    now before they are served (`Guard::check_kept`).
- **Feed HTML** is sanitised with ammonia before storage. Links resolve to
  `http(s)` only, and so do every other address a feed gives (Media RSS,
  enclosures, JSON Feed authors) and each `srcset` candidate, which ammonia
  doesn't check; iframes are kept only from `EMBED_HOSTS` and get a fixed
  `sandbox` (no top-level navigation). The web and desktop CSPs allow exactly
  those hosts in `frame-src`, and tests keep them in step.
- **Rules** can't grow content without bound: rewrites are capped relative to
  the original field, and rewritten HTML is sanitised again.
- **Sessions and accounts:** sessions resolve in one query and renew in place;
  rate limits key on hashed values and IPv6 /64 prefixes; the first account
  (the admin) is created atomically. Postgres runs with a statement timeout.
- **The web client** never puts a feed's link in `href` or `window.open`
  unless it is http(s) or mailto (`safeUrl`), and routes images through the
  server, when asked, before the browser sees the HTML. A picture from
  another site that fails is retried once through the server (a picture
  tries at most three addresses: thumbnail, original, original through the
  server).
- **Response headers:** API responses are `no-store`. All responses carry
  `nosniff`, `no-referrer` and `X-Frame-Options: DENY`. The web client is
  served with a strict CSP (`serve.rs`, `WEB_CSP`). Its build files
  (`/assets/`, named by their hash) are `public, max-age=31536000,
  immutable`; everything else it serves (index.html and the client's
  routes, `sw.js`, the favicon) is `no-cache`, so an upgrade's shell is used
  at once. A missing file is a 404, never the shell (which `nosniff` would
  refuse as a script): always under `/assets/` (an older build's lazy
  chunk), and elsewhere for a path with an extension unless the browser is
  navigating to it (`Sec-Fetch-Mode: navigate`, or without that header an
  `Accept` asking for HTML), since routes may hold dots (`/search/node.js`,
  legacy bookmarks). The one exception is
  `/embed/youtube/<id>` (`lumen_api::embed`), the page through which the
  desktop app plays YouTube (its `tauri://` page sends no referrer, which
  YouTube's player needs): no scripts, `frame-ancestors` limited to the
  app and the server, and `strict-origin-when-cross-origin` so the player
  sees the server's origin.
- **`scripts/check.sh`** runs `cargo deny` (advisories, licenses, sources) when it is installed.
- **Still to come:** encrypting secrets at rest (with AI keys, Phase 5).
  Until then the stored secrets are plain text and never returned by the
  API: RSSHub access keys saved in the admin page (`server_settings`) and
  the VAPID private key (`vapid_keys`; set `VAPID_PRIVATE_KEY` to keep it
  out of the database).

## Web client (`apps/web`)

SolidJS + TypeScript (strict), built by Vite; about 150 KB of initial
JavaScript gzipped (budget 200 KB, `pnpm check:size`), with secondary
screens and the other languages in lazy chunks. It is the only UI: browsers
load it from the server (`LUMEN_WEB_DIR`), the desktop shell bundles it.
After an upgrade, a lazy chunk of the build an open page started with is
gone (404): on Vite's `vite:preloadError` the page reloads to get the new
build (`lib/staleBuild.ts`), but only when it is online and the chunk
really answers 404 (Safari doesn't name it: when the server's page no
longer loads this page's entry script), at most once a minute per tab so it
can't loop. Any other failed load (offline, a 502) leaves the page as it
is: lazy parts (`lazyPart`) show nothing and a toast, and try again the
next time they open.
Lists and entries are fetched ahead on intent (`features/layout/prefetch.ts`:
a pointer resting on a link or a list row, keyboard focus, a press), never
offline, with Save-Data, on 2G or for hidden feeds.

| Folder | Holds |
|---|---|
| `src/api` | `schema.d.ts` (generated from `openapi.json`: `pnpm gen:api`; `scripts/check.sh` checks it), the openapi-fetch client, the transport, query keys, shared queries and mutations (`queries.ts`), live events, the desktop shell's commands and state (`desktop.ts`) |
| `src/features` | `auth` (sign-in, setup, the desktop connect page), `layout` (the three panes and URL state, resizers, legacy-address redirects, the first-run hints, the reconnecting note), `library` (sidebar with context menus and multi-select, feed, folder and move dialogs, the lazy-loaded feed manager, undo actions), `timeline`, `reader` (the article view shared by the reader and the lazy quick look; contents, find, selection toolbar, copy / share / print, the external-link question, the lazy code highlighter), `media` (the podcast player with Media Session and synced playback, the lazy full-screen player, lightbox and transcript, video embeds, feed HTML preparation), `rules` (rules and their conditions), `highlights` (marks in the reader, the lazy highlight layer with its editor and notes panel, the lazy Highlights view, Markdown export), `settings` (one file per tab; `search.ts` lists every section with the settings in it for the search above the tabs, and a test fails when a section heading is missing from it), `commands` (shortcuts, palette, help) |
| `src/components` | Shared UI: dialog, confirmation, the crash screen (`CrashScreen.tsx`, in an ErrorBoundary around the app), context menu (`Menu.tsx`: right-click, long-press, menu key; roving focus; mirror-safe placement), form status, toasts, icons, spinner |
| `src/lib` | Preferences (`prefs.ts`) and their storage and account sync (`storage.ts`, `prefsync.ts`), appearance (`appearance.ts`), the pixel dissolve (`boxyWave/`: the pure wave, motion and colour maths in `wave.ts`, the one-colour-per-block sampler in `capture.ts`, the canvas animation and the timing presets in `index.ts`, the rapid-switch rule in `calm.ts`, Solid helpers for in-flow elements, overlays and swaps in `solid.ts`; ADRs 0019, 0020), Spotlight, reorderable cell rows (`cells.ts`), shortcut matching and rebinding rules (conflicts, swap, replace), error text, HTML escaping and safe links, system notifications and push (`notify.ts`), the reload after an upgrade (`staleBuild.ts`), offline reading (`offline/`: the state-change queue, the worker's page side, reachability, first-paint seeding) |
| `src/sw` | The service worker (`sw.ts`, built on its own into `dist/sw.js` by `vite.config.ts`, typed by `tsconfig.sw.json`) and its plain rules (`rules.ts`: what is cached, eviction) |
| `src/i18n`, `locales/` | `t()` and the English, Simplified Chinese and Japanese strings (`pnpm check:locales` checks the keys match) |

- **Transport.** Every request goes through one function. In browsers it is
  `fetch` on the same origin with the session cookie. In the desktop shell
  it is the Tauri command `api_request`, and Rust sends the request with the
  device token from the OS keychain, so JavaScript never sees the token.
- **State.** Server data lives only in TanStack Query.
  - **Entry state:** read, star and read-later changes patch every cached
    copy and the sidebar counts at once, and refetch if the server refuses.
    They are written to the device first (`lib/offline/queue.ts`, per
    account) and sent from there, coalesced and in order, so changes made
    offline or cut off by closing the tab are sent later. A list's first
    page waits for the send running at that moment (at most 1.5 s, never
    for a retry), so starring an entry and opening Starred shows it. A 401 keeps them
    until the same account signs in again; only 404, 409 and 422 drop one.
    A change made while hidden feeds were unlocked but sent after they
    locked: the answer leaves their entries out (as it does unknown ones)
    and says only `hidden_locked`, so the queue holds the ids left out (at
    most 1,000 per account, not counted as waiting) and sends them when
    hidden feeds are unlocked again; ids an unlocked session leaves out are
    gone.
  - **Offline reading** (browsers only; the desktop app goes through the
    shell and never registers the worker): the service worker keeps this
    build's files (only a 200 of the type the file's extension names:
    `sw/rules.ts`, `isBuildFile`) and recent read-only answers (session, library, entry
    lists, entries, preferences, playback), network first, and serves
    them whenever the network fails, marked `x-lumen-offline` so the brand
    cell says Offline. Caches are capped by count and size (least recently
    used first); another account's answers are dropped (owner marker), and
    all of them on sign-out and on a 401. Before the first render the
    cached session and library are put in the query cache, stale, so the
    app paints at once and refreshes.
  - **Live events:** they refetch counts and open entries, but only mark
    lists stale, so the list being read never shifts. New entries show a
    button instead, counting the `entries_added` events for the list on
    screen above its mark (the first page's `stored_up_to`, which "Mark all
    read" also stops at; it lives on page 1, so later pages and read or
    star patches don't move it, and patches keep a list's fetch time).
    Against a server without marks, both fall back to when the list
    loaded. A reconnect resyncs (everything is marked out of date, counts
    and open entries refetch), and so does the first connection of a page
    that so far had only the device's copies (opened offline).
  - **Refetching lists:** a list that isn't on screen asks for its first
    page only when it opens again or is fetched ahead (`pages: 1` on
    `entriesQuery`), not one request per page it once scrolled through.
    Changes made elsewhere (a feed marked read from the sidebar,
    unsubscribing, hiding, rule and feed edits) change the loaded rows in
    place and mark lists out of date without refetching; the list on
    screen refetches only while shown from the top or holding one page, so
    someone reading further down keeps their pages and place. Refresh
    (`r`) reloads from the top.
  - **Undo:** `lib/undo.ts` keeps one stack (20 deep) for toast Undo
    buttons and ⌘Z; each undo runs once. Mark-read undo uses the ids
    `POST /entries/mark-read` returns, so it unmarks exactly what changed.
    While a modal `<dialog>` is open (top layer, the page inert), toasts
    show inside the topmost one and an open menu closes
    (`components/modal.ts`).
  - **UI state** (dialogs, drawer, preferences) is in Solid signals.
  - **Preferences** are read from localStorage (instant first paint, works
    offline) and synced to the account: everything written through
    `writePref` syncs except the per-device list in `storage.ts` (theme
    override, pane layout, the sidebar side chosen on a phone, custom CSS,
    `device.*`, which holds the device copy of playback positions; those
    sync through their own endpoint). On sign-in, on `preferences_changed` /
    `resync` and when back online the client loads the account document and
    merges it per key against the last document it saw: the account wins,
    except for keys only this device changed, which it then saves with the
    version (on 409 it loads, merges and retries). A save keeps what it sent until
    its answer is in, so one whose answer was lost (the page closed while
    saving) is still known as this device's own, not another device's change. The first device to sync
    an account without a document seeds it, unless what it holds is another
    account's (then the new account starts from the defaults).
  - **Appearance** is CSS custom properties and data attributes on
    `<html>` (`lib/appearance.ts`, `styles/appearance.css`). Custom CSS goes
    in its own `<style>`; opening the app with `?safe` keeps it off for the
    session.
- **URL.** The scope is in the path (`/`, `/view/:n`, `/feed/:id`,
  `/folder/:id`, `/starred`, `/later`, `/history`, `/highlights` and the
  same within a category, `/view/:n/starred`; `/hidden`,
  `/hidden/view/:n`, `/hidden/feed/:id`, `/hidden/folder/:id` in the
  Hidden tab) and the open entry in `?entry=`. Back, forward and links all
  work. The tab strip's active tab follows the scope (a feed or folder
  keeps the tab it was chosen on when that tab holds it, else shows its
  category's; a collection shows the category it narrows) and
  decides what the sidebar lists: every category group on Everything, one
  on a category tab, the hidden feeds by category in the Hidden tab
  (`features/layout/categories.ts`, `features/library/tree.ts`). The tab
  picks the category and the sidebar's All, Starred, Read later, History
  and Highlights the collection (ADR 0021): `scopeFilter` sends `view`
  with `starred`, `read_later` or `history`, the Highlights view sends it
  to `GET /highlights`, and a tab's link keeps the collection open. Else a
  tab's link opens the feed or folder it was left on (`features/layout/memory.ts`,
  sessionStorage, checked against the library; All when gone), and the open
  tab is kept there too so a reload stays in it.
- **Hidden feeds** (`features/hidden/`): `useLibrary()` leaves them out
  (only the Hidden tab uses `useFullLibrary()`), the page locks after ten
  minutes without input and pings the server while someone is active, a
  new tab or a restarted app locks them unless the tab that unlocked them
  is still open (sessionStorage, BroadcastChannel), and locking resets
  every query that could hold hidden data and leaves the Hidden tab. The
  service worker never keeps an answer marked `x-lumen-hidden` or asked
  with `hidden_feeds` / `include_hidden`.
- **Layouts.** CSS picks the arrangement from `data-layout`, `data-side`,
  `data-reading` and `data-wide`:
  - three panes on wide screens
  - sidebar plus one pane below 1100 px (or the "wide" layout)
  - one pane on phones, with the sidebar as a drawer
  - Social, Pictures, Videos and Audio (a category, or a feed or folder of
    one) in their own layout have no reader column: the list fills the
    area (Social as one centred column of posts, as in Folo; masonry
    pictures; the video and audio grids), pictures open the lightbox,
    videos play in it, and the full entry opens in quick look over the list
    (`styles/categories.css`, `styles/timeline.css`). Each can show as a
    list beside the reader instead (ADR 0022: `showsAsList`,
    `features/layout/categories.ts`; the `listCategories` preference). The Pictures layout
    asks for `with_pictures`, so it lists only entries with a picture (an
    image, or a video's poster), and a Pictures feed's unread count counts
    only those. The Videos grid (not its list) asks for `with_videos` (a
    video item, a GIF, or a YouTube, Vimeo or Bilibili link) and, unless
    Shorts are shown, `no_shorts`; it still checks each entry itself
    (`hasVideoOrGif`, a little narrower), and stops loading pages by itself
    after three in a row that showed nothing ("Load more" asks for more;
    lu-21i). Videos unread counts count every entry, as the list shows them

  Panes scroll inside a `minmax(0, 1fr)` grid row (legacy ADR 0012).
- **Keyboard.** One registry (`features/commands/registry.ts`) lists every
  command with its label, category, default keys and, for some, the pane
  whose keys they are (`j` steps entries in the list, scrolls the reader,
  moves the sidebar cursor). The shortcuts, the palette, the help sheet and
  Settings › Shortcuts all read it; `commands.ts` says what each one does
  (the type checker requires a handler per id). Custom keys are one
  preference (`shortcuts`); the rules in `lib/shortcuts.ts` never save a
  clash. A component that owns a command's work (the reader's full text)
  provides it with `provideCommand`. Opening and closing entries replace the
  history step, so Back leaves the list.
- **Safety.** Feed HTML arrives sanitised from the server and the CSP
  allows only same-origin scripts. Article links open in a new tab with
  `noopener`; with the link warning on, links from an article (its text,
  title, author, the original page) ask first unless the site is trusted
  (`features/reader/links.ts`). The reader never frames arbitrary pages:
  both CSPs allow only video players in `frame-src`, so "view website"
  (`w`) opens the page in the browser. Find in the article paints matches
  with the CSS Custom Highlight API and code colours are DOM spans with
  classes, so neither changes the CSP or runs feed code.
- **Tests.** Vitest covers the logic (cache patching, events, transport,
  shortcuts, tree). Playwright drives a real server end to end
  (`e2e/README.md`).

## Desktop (`apps/desktop`)

A thin Tauri 2 shell, its own Cargo workspace; it shares no crates with the
server. See [apps/desktop/README.md](../apps/desktop/README.md).

```
 web view (bundled apps/web)          Rust (lumen-desktop)              lumen-server
 ─────────────────────────            ────────────────────              ────────────
 openapi-fetch → transport ── invoke("api_request") ──▶ path guard, + Bearer token ──▶ /api/v1/…
                 ◀───────────── body (token blanked) ◀──────────────────────────────
 listen("lumen://event")   ◀── emit ◀── SSE reader ◀──────────────── /api/v1/events
                                         ├─ unread total ─▶ tray tooltip, Dock/taskbar badge
                                         └─ `notify` ─▶ system notification (window hidden)
 listen("lumen://command") ◀── emit ◀── native menu item (menu.rs) → command registry
 <img src="lumen-image://…"> ──────────▶ url + w only, + Bearer token ──────▶ /api/v1/proxy/image
                 ◀───────────── image/* bytes (8 at a time) ◀───────────────────
                                         OS keychain: one device token per server origin
```

- **The token stays in Rust.** The page never holds it, and the CSP lets the
  page reach only the IPC bridge. The page sends no cookies (there are none)
  and no `Authorization` header (Rust drops it).
- **The window shows only the bundled UI**, and only `/api/v1` paths can be
  called. Links open in the system browser.
- **Pictures through the server:** `<img>` loads from the page carry no
  token, so the shell serves the `lumen-image:` scheme (`images.rs`;
  `lumen-image://localhost/?url=…&w=…`, `http://lumen-image.localhost/…` on
  Windows, in the CSP's `img-src`). It reads only `url` (http(s), at most
  2048 characters) and `w` (digits), rebuilds the query for
  `/api/v1/proxy/image` on the configured server, adds the token, and
  passes back `image/*` answers (never SVG) with their status and
  `Cache-Control`, eight at a time. A 401 is passed on without signing out.
- **Capabilities:** core events plus the shell's own fifteen commands, each
  declared in `build.rs` so Tauri requires a permission for it. The page
  gets no plugin permissions: notifications, the menu and the updater are
  driven from Rust, and files reach the disk only through `export_opml` and
  `save_export` (Downloads, allowed types, never over an existing file).
