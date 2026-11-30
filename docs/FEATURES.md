# Lumen features

Lumen's own feature list for the rebuild (it replaces the old parity
tracking). Status: ✅ done, 🚧 in progress, ⏳ planned (with the blueprint
phase).

## Accounts and server

| Feature | Server | Web | Desktop |
|---|---|---|---|
| Sign-up (first account is admin), sign-in, sign-out | ✅ | ✅ | ✅ (device token in the OS keychain) |
| Registration open / invite-only / closed, invites | ✅ | ✅ | |
| Per-device tokens, list and revoke sessions | ✅ | ✅ | ✅ |
| Devices named from the user agent ("Chrome on macOS"), created and last used | ✅ | ✅ | |
| API tokens for scripts (named, shown once, revocable; password re-auth) | ✅ | ✅ | |
| Password change (signs out other sessions) | ✅ | ✅ | |
| Change sign-in email, delete own account (password re-auth; not the last admin) | ✅ | ✅ | |
| Admin: list (search, counts), disable, promote, delete, reset password (shown once) | ✅ | ✅ | |
| Admin: refresh bounds, RSSHub and fallbacks, user agent, timeout, retention, image cache (live; environment gives defaults) | ✅ | ✅ | |
| Admin: registration mode, feed cap, invites | ✅ | ✅ | |
| Per-account feed cap, sign-in and sign-up rate limits | ✅ | | |
| `GET /meta` (versions, registration, features) | ✅ | ✅ | ✅ (checked when connecting) |
| Export your data (one JSON with OPML inside; whole-server backups: `pg_dump`) | ✅ | ✅ | ✅ (saved to Downloads) |

## Feeds

| Feature | Server | Web |
|---|---|---|
| Subscribe by URL, discovery from web pages | ✅ | ✅ |
| Popular-site mapping (profiles → feed or RSSHub route) | ✅ | ✅ |
| `rsshub://` routes on the server's RSSHub instance | ✅ | ✅ |
| Feed preview before following: title, site, entry count, posts a week, latest entries, suggested category; name, category (above the folder; "All categories" lists every folder and the folder decides), folder, Hide | ✅ | ✅ |
| RSSHub route browser: search, language, categories, parameter form → preview → follow | ✅ | ✅ |
| Page to feed: CSS selectors turn a page without a feed into one (preview, then follow; shared feed per page + selectors, ADR 0016) | ✅ | ✅ |
| OPML import / export with nested folders | ✅ | ✅ |
| OPML import preview: choose feeds (all / none / per folder / matching), followed and repeated feeds marked; import from a file or an address | ✅ | ✅ |
| OPML export options: one folder, nested / per view / no folders, `rsshub://` or full addresses | ✅ | ✅ |
| Nested folders, rename, move, reorder | ✅ | ✅ (move and reorder by drag, or Move to…; a folder opens and closes from its name, its icon drawn open or closed) |
| Drag a feed or folder into another category on Everything (a folder with everything inside), with Undo ([ADR 0021](ADR/0021-tabs-and-collections.md)) | ✅ | ✅ |
| Shared feeds (fetched once for all followers) | ✅ | |
| Adaptive refresh, ETag / Last-Modified, backoff, per-host limits | ✅ | |
| Manual refresh: a feed, a folder, everything (list button and `r`); re-fetch ignoring caches with the result ("3 new entries", "up to date" or the error) | ✅ | ✅ |
| Feed settings: refresh interval, pause, full text on arrival (folders hand them down) | ✅ | ✅ |
| Categories (ADR 0018): the six views are categories; the tab strip is Everything, the categories (order and visibility in Settings › Appearance; a hidden category is hidden everywhere), then Hidden while unlocked; choosing a feed or folder keeps the tab when it holds it (Everything holds all; ADR 0021) | ✅ | ✅ |
| Grid or list per category ([ADR 0022](ADR/0022-grid-or-list-per-category.md)): Social, Pictures, Videos and Audio show their own layout (posts; masonry pictures; the video grid; a video-style Audio grid with play buttons, lengths and progress) or a list beside the reader like Articles; one button, remembered per category and synced; Video and Audio tiles as cards on an accent plate that tilt with the pointer, one-line titles that scroll on hover, Pictures that lift; "Animate grid tiles" turns the motion off (Settings › Appearance) | | ✅ |
| Tabs remember the feed or folder last chosen in them (category tabs and Hidden; Everything always opens on All), falling back to All when it is gone or moved; a reload stays in the open tab ([ADR 0021](ADR/0021-tabs-and-collections.md)) | | ✅ |
| Tab × collection ([ADR 0021](ADR/0021-tabs-and-collections.md)): the tab picks the category, the sidebar's All, Starred, Read later, History and Highlights pick the collection (Starred on Articles is the starred articles, on Everything every starred entry; `/view/0/starred`); switching tabs keeps the collection, and a category's collections use its layout | ✅ | ✅ |
| Sidebar category groups: collapsible, with unread counts, holding the category's folders and feeds; Everything lists every group under its header, a category tab only its own folders and feeds (the tab names it, so no header); expand / collapse all and New folder on every tab | | ✅ |
| Folders belong to one category and hold only its feeds (subfolders inherit; enforced by the database, 422 otherwise); changing a feed's category moves it out of a folder of another; a top folder's category change takes its feeds along | ✅ | ✅ |
| Hidden feeds and folders (ADR 0018): Hide / Unhide from the menu or the add-feed window; left out of every answer (lists, counts, search, notifications and push, export, offline cache) until the session unlocks them with the account password or a separate one; the Hidden tab lists them by category, in each category's layout, with its own All, Starred, Read later, History and Highlights and drags that keep things hidden (ADR 0021); the lock is in the sidebar's foot, on the accent colour while unlocked; locks after 10 minutes idle, on Lock, sign-out or a restart | ✅ | ✅ |
| Folder icon and colour; the folder's own entry order (for its subfolders and feeds too) | ✅ | ✅ |
| Feed manager: stats, filters, sorting, bulk move / view / interval / refresh / pause / unsubscribe | ✅ | ✅ |
| Context menus (right-click, long-press, menu key) for feeds, folders and entries (open, quick look, play, flags, mark above / below, copy, go to the feed); multi-select, "Move to…"; rename in place (double-click) | | ✅ |
| Sidebar: expand / collapse all, sort, group feeds by site, hide read feeds, hide unread counts, a foot with rules, OPML, shortcuts and the theme; feed health (failing feeds) in Settings › Library | | ✅ |
| Undo for unsubscribe and folder delete (committed at once, restored on undo) | ✅ | ✅ |
| Full-text extraction (fetched once, shared), image proxy, resized thumbnails for grids and cards (cached on the server and in the service worker; the desktop app loads both through the shell's `lumen-image:` scheme) | ✅ | ✅ |
| Entries update in place when a feed edits them | ✅ | |

## Reading

| Feature | Server | Web |
|---|---|---|
| Timeline (keyset pages; by feed, folder, view; unread, starred, read later) | ✅ | ✅ (virtualized) |
| Newest or oldest first (keyset cursor both ways) | ✅ | ✅ |
| History: what you read, most recently read first (`/history`, `g h`) | ✅ | ✅ |
| Date headers (Today, Yesterday, weekday, date); Pictures in masonry without captions; Show more for long Social posts | | ✅ |
| Reader, read / star / read later, mark all read | ✅ | ✅ |
| Mark above / below as read (by the timeline's `(sort_at, id)` key); mark read on scroll, hover or once shown (settings) | ✅ | ✅ |
| Undo (toast button and ⌘Z) for mark read, mark above / below, unsubscribe and folder delete: marks exactly the changed entries unread again | ✅ | ✅ |
| Star / read later / read buttons on rows, tiles and Social cards; "N new entries" for the list on screen | | ✅ |
| Live updates (SSE), with a "Reconnecting…" note while they're down | ✅ | ✅ |
| Keyboard shortcuts (one registry of commands, pane focus, rebinding in Settings › Shortcuts with conflict checks), command palette (commands, feeds, folders, settings, full-text search), help sheet by category, themes, layouts (three-pane, wide, phone; sidebar side; hide the sidebar) | | ✅ |
| UI preferences synced to the account (live; theme, phone sidebar side, pane layout and custom CSS stay per device) | ✅ | ✅ |
| Appearance: accent colour, interface size and font, date format, reduce motion, cursor, dialog dimming, read-entry dimming, thumbnails | | ✅ |
| Pixel dissolve: dialogs, the image viewer, toasts and opened articles come and go as a random wave of square pixel ash (grey with a hint of their colour, following the theme); a setting turns it off, and Reduce motion (the app's or the system's) always does ([ADR 0019](ADR/0019-pixel-dissolve.md)) | | ✅ |
| The dissolve also on timeline list changes, Settings sections, menus, the command palette, the find, selection, contents and player bars, the full-screen player, the welcome panel and banners, the narrow layout's panes and drawer, and folders and categories opening and closing; switching quickly shows things at once ([ADR 0020](ADR/0020-dissolve-everywhere.md)) | | ✅ |
| Reading typography: article font, size, line height, width, text colour; reset | | ✅ |
| Reader toolbar and category tab editors (show, hide, reorder); Spotlight keyword and regex highlighting; custom CSS with safe mode (`?safe`); reset this device | | ✅ |
| Reader extras: copy link / title / Markdown, share (Web Share, else copy), print or save as PDF, find in the article (`⌘F`), table of contents, code colouring, image gallery (`i`), quick look (`p`), previous / next and "Next entry", breadcrumb (folder › feed, host, via RSSHub), author link, categories, attachments, "Full text" badge, podcast show notes / transcript tabs, auto-hiding toolbar, the feed's own styles on or off, external-link question with trusted sites | | ✅ |
| Selection toolbar (mouse, keyboard or touch): highlight, note, copy, link to the passage (`#:~:text=`), Markdown quote, quote card (PNG) | | ✅ |
| Highlights and notes: five colours, a note on each, found again after the text changes or full text is toggled; edit or delete (with undo) from the mark; notes panel under the article; the Highlights view (`/highlights`, `g n`; one category's on its tab) with search, a feed filter and jump to the passage; Markdown export per entry and for all; `Shift+H` / `Shift+N`; synced live; kept by retention and in the data export | ✅ | ✅ |
| Categories: Articles, Social, Pictures, Videos (Shorts filter), Audio, Notifications | ✅ | ✅ (grids, social cards with "+N" and video posters, video tiles with length and star, play covers, compact notifications, the reader's picture grid, lightbox, video players, podcast player, transcripts) |
| Pictures and Videos fill the area beside the sidebar (no reader column): a picture opens the lightbox (title, feed, star, read later, original page, full entry), a video plays in the overlay player, and the full entry opens over the grid, which keeps its place | | ✅ |
| Social as in Folo: no reader column, one centred column of whole posts (author's picture or the feed's icon, picture grid, actions on hover); the full entry opens over the list | | ✅ |
| Podcast player: resume on any device (synced position, "Played"), OS media keys and lock screen (Media Session), speed, volume and mute, skip amounts, download, buffering and error feedback, full-screen player, player commands and keys (`Space`, `Shift+←/→`) | ✅ | ✅ |
| Transcripts: current line or full text, follow along, search within, copy | ✅ | ✅ |
| Video: YouTube, Vimeo and Bilibili privacy embeds (the desktop app plays YouTube through the server's `/embed/youtube/<id>`), video files and attachments, no second player when the article embeds the video; a video thumbnail plays in the lightbox at once, while the reader and Quick Look never start a video by themselves | | ✅ |
| Lightbox: wheel, pinch and double-click zoom, pan, swipe, zoom keys, captions, open the entry or original, download (through the server), copy link, share, retry, video slides; Pictures browse the whole list | ✅ | ✅ |
| Search (Postgres full text; Chinese and Japanese by substring), following the list on screen | ✅ | ✅ |
| Rules (mark read, star, later, hide, notify, rewrite, fetch full text, open the website) | ✅ | ✅ |
| Rule editor: typed condition inputs, live "matches N of the last M entries" preview, import / export / copy as JSON, confirmations for run-on-existing and unsaved changes | ✅ | ✅ |
| Notifications: Web Push (VAPID, no third-party service) per browser with a test and device list, system notifications in the background, mute per feed; offline reading (service worker: app shell and recent answers, LRU-capped) with changes saved on the device and synced on reconnect | ✅ | ✅ (B11) |

## App shell

| Feature | Web |
|---|---|
| Old (legacy) addresses redirect: `/pictures`, `/articles/feed/3/entry/42`, `…/search/x` | ✅ |
| Crash screen: Reload, Copy details, safe mode, Report the problem | ✅ |
| First-run hints for a new account (add a feed, Discover, OPML, shortcuts, starter feeds, look, when things count as read), dismissed for the account | ✅ |
| Settings search: finds a section on any tab by its heading or a setting inside (every language), opens it and marks it; `/` to search; sections tinted with the accent colour (the danger zone with red) | ✅ |
| Settings › About: versions (app, server, desktop), licence, credits, What's new / Source / Report links, Copy diagnostics, tips; "Lumen was updated" note | ✅ |
| Resizable sidebar and list (drag or arrow keys; per device); error toasts that stand out; favicon and theme colours | ✅ |

## Later

| Feature | Phase |
|---|---|
| AI: summaries, translation, chat, semantic search (pgvector); then scheduled tasks, MCP, TTS | 5 |
| Desktop: connect + keychain, `api_request`, tray and badge from Rust-held SSE, deep links (`feed:`, `lumen://`), single instance, start at login (off by default), close to tray, window state, signed auto-update | ✅ 3 |
| Desktop: native app menu (Settings ⌘,, Add Feed ⌘N, Discover, Refresh All ⌘⇧R, OPML, Command Palette, Reload, Always on Top, Help, update check) running the page's commands, in the app's language; tray "Refresh all feeds" and unread line; start at login stays in the tray (`--hidden`); daily background update check (installs only on "Restart to update"); badge on/off; system notifications for rules' "notify me" while in the background (click opens the entry); exports (data, rules, quote cards) saved to Downloads; `http:` podcast media; server thumbnails and the image proxy through the `lumen-image:` scheme (pictures a host won't show on other sites load too) | ✅ B12 |
| Native Android and iOS apps | later |

Dropped in the rebuild: email newsletters (IMAP, inbox webhooks), "send to"
integrations, the CLI, local mode (embedded server), the Tauri iOS app.
