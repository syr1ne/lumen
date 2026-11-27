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
| Feed preview before following: title, site, entry count, posts a week, latest entries, suggested view; name, folder, view, hide from All | ✅ | ✅ |
| RSSHub route browser: search, language, categories, parameter form → preview → follow | ✅ | ✅ |
| Page to feed: CSS selectors turn a page without a feed into one (preview, then follow; shared feed per page + selectors, ADR 0016) | ✅ | ✅ |
| Follow a shared list by its address: import its feeds, or follow it as one feed | ✅ | ✅ |
| OPML import / export with nested folders | ✅ | ✅ |
| OPML import preview: choose feeds (all / none / per folder / matching), followed and repeated feeds marked; import from a file or an address | ✅ | ✅ |
| OPML export options: one folder, nested / per view / no folders, `rsshub://` or full addresses | ✅ | ✅ |
| Nested folders, rename, move, reorder | ✅ | ✅ (reorder by drag: later) |
| Shared feeds (fetched once for all followers) | ✅ | |
| Adaptive refresh, ETag / Last-Modified, backoff, per-host limits | ✅ | |
| Manual refresh: a feed, a folder, everything (list button and `r`); re-fetch ignoring caches with the result ("3 new entries", "up to date" or the error) | ✅ | ✅ |
| Feed settings: refresh interval, pause, full text on arrival, hide from All (folders hand them down) | ✅ | ✅ |
| Folder icon, colour and default view for new feeds; the folder's own entry order and Pictures layout (for its subfolders and feeds too) | ✅ | ✅ |
| Feed manager: stats, filters, sorting, bulk move / view / interval / refresh / pause / unsubscribe | ✅ | ✅ |
| Context menus (right-click, long-press, menu key) for feeds, folders, lists, smart folders and entries (open, quick look, play, flags, mark above / below, copy, go to the feed); add a feed to a list from its menu; multi-select, "Move to…"; rename in place (double-click) | | ✅ |
| Sidebar: expand / collapse all, sort, group feeds by site, hide read feeds, hide unread counts, collapsible Smart folders and Lists, a foot with rules, OPML, shortcuts and the theme; feed health (failing feeds) in Settings › Library | | ✅ |
| Undo for unsubscribe and folder delete (committed at once, restored on undo) | ✅ | ✅ |
| Full-text extraction (fetched once, shared), image proxy | ✅ | ✅ |
| Entries update in place when a feed edits them | ✅ | |

## Reading

| Feature | Server | Web |
|---|---|---|
| Timeline (keyset pages; by feed, folder, view; unread, starred, read later) | ✅ | ✅ (virtualized) |
| Newest or oldest first (keyset cursor both ways, smart folders too) | ✅ | ✅ |
| History: what you read, most recently read first (`/history`, `g h`) | ✅ | ✅ |
| Date headers (Today, Yesterday, weekday, date); masonry or square Pictures with captions; Show more for long Social posts | | ✅ |
| Reader, read / star / read later, mark all read | ✅ | ✅ |
| Mark above / below as read (by the timeline's `(sort_at, id)` key); mark read on scroll, hover or once shown (settings) | ✅ | ✅ |
| Undo (toast button and ⌘Z) for mark read, mark above / below, unsubscribe and folder delete: marks exactly the changed entries unread again | ✅ | ✅ |
| Star / read later / read buttons on rows, tiles and Social cards; "N new entries" for the list on screen | | ✅ |
| Live updates (SSE), with a "Reconnecting…" note while they're down | ✅ | ✅ |
| Keyboard shortcuts (one registry of commands, pane focus, rebinding in Settings › Shortcuts with conflict checks), command palette (commands, feeds, folders, smart folders, lists, settings, full-text search), help sheet by category, themes, layouts (three-pane, wide, phone; sidebar side; hide the sidebar) | | ✅ |
| UI preferences synced to the account (live; theme, phone sidebar side, pane layout and custom CSS stay per device) | ✅ | ✅ |
| Appearance: accent colour, interface size and font, date format, reduce motion, cursor, dialog dimming, read-entry dimming, thumbnails | | ✅ |
| Reading typography: article font, size, line height, width, text colour; reset | | ✅ |
| Reader toolbar and view tab editors (show, hide, reorder); Spotlight keyword and regex highlighting; custom CSS with safe mode (`?safe`); reset this device | | ✅ |
| Reader extras: copy link / title / Markdown, share (Web Share, else copy), print or save as PDF, find in the article (`⌘F`), table of contents, code colouring, image gallery (`i`), quick look (`p`), previous / next and "Next entry", breadcrumb (folder › feed, host, via RSSHub), author link, categories, attachments, "Full text" badge, podcast show notes / transcript tabs, auto-hiding toolbar, the feed's own styles on or off, external-link question with trusted sites | | ✅ |
| Selection toolbar (mouse, keyboard or touch): highlight, note, copy, link to the passage (`#:~:text=`), Markdown quote, quote card (PNG) | | ✅ |
| Highlights and notes: five colours, a note on each, found again after the text changes or full text is toggled; edit or delete (with undo) from the mark; notes panel under the article; the Highlights view (`/highlights`, `g n`) with search, a feed filter and jump to the passage; Markdown export per entry and for all; `Shift+H` / `Shift+N`; synced live; kept by retention and in the data export | ✅ | ✅ |
| Views: Articles, Social, Pictures, Videos (Shorts filter), Audio, Notifications | ✅ | ✅ (grids, social cards with "+N" and video posters, video tiles with length, star and hover preview, play covers, compact notifications, the reader's picture grid, lightbox, video players, podcast player, transcripts) |
| Podcast player: resume on any device (synced position, "Played"), OS media keys and lock screen (Media Session), speed, volume and mute, skip amounts, download, buffering and error feedback, full-screen player, player commands and keys (`Space`, `Shift+←/→`) | ✅ | ✅ |
| Transcripts: current line or full text, follow along, search within, copy | ✅ | ✅ |
| Video: YouTube, Vimeo and Bilibili privacy embeds, video files and attachments, autoplay setting, no second player when the article embeds the video; the Videos view plays in the lightbox | | ✅ |
| Lightbox: wheel, pinch and double-click zoom, pan, swipe, zoom keys, captions, open the entry or original, download (through the server), copy link, share, retry, video slides; Pictures browse the whole list | ✅ | ✅ |
| Search (Postgres full text; Chinese and Japanese by substring), following the list on screen | ✅ | ✅ |
| Rules (mark read, star, later, hide, notify, rewrite, fetch full text, open the website), smart folders with search words | ✅ | ✅ |
| Rule editor: typed condition inputs, live "matches N of the last M entries" preview, import / export / copy as JSON, confirmations for run-on-existing and unsaved changes | ✅ | ✅ |
| Notifications: Web Push (VAPID, no third-party service) per browser with a test and device list, system notifications in the background, mute per feed; offline reading (service worker: app shell and recent answers, LRU-capped) with changes saved on the device and synced on reconnect | ✅ | ✅ (B11) |
| Lists with public share links and an address of the owner's choosing (`/l/<address>`), a picture, RSS, JSON Feed and OPML; follow a shared list | ✅ | ✅ |

## App shell

| Feature | Web |
|---|---|
| Old (legacy) addresses redirect: `/pictures`, `/articles/feed/3/entry/42`, `…/search/x` | ✅ |
| Crash screen: Reload, Copy details, safe mode, Report the problem | ✅ |
| First-run hints for a new account (add a feed, Discover, OPML, shortcuts, starter feeds, look, when things count as read), dismissed for the account | ✅ |
| Settings › About: versions (app, server, desktop), licence, credits, What's new / Source / Report links, Copy diagnostics, tips; "Lumen was updated" note | ✅ |
| Resizable sidebar and list (drag or arrow keys; per device); error toasts that stand out; favicon and theme colours | ✅ |

## Later

| Feature | Phase |
|---|---|
| AI: summaries, translation, chat, semantic search (pgvector); then scheduled tasks, MCP, TTS | 5 |
| Desktop: connect + keychain, `api_request`, tray and badge from Rust-held SSE, deep links (`feed:`, `lumen://`), single instance, start at login (off by default), close to tray, window state, signed auto-update | ✅ 3 |
| Desktop: native app menu (Settings ⌘,, Add Feed ⌘N, Discover, Refresh All ⌘⇧R, OPML, Command Palette, Reload, Always on Top, Help, update check) running the page's commands, in the app's language; tray "Refresh all feeds" and unread line; start at login stays in the tray (`--hidden`); daily background update check (installs only on "Restart to update"); badge on/off; system notifications for rules' "notify me" while in the background (click opens the entry); exports (data, rules, quote cards) saved to Downloads; `http:` podcast media | ✅ B12 |
| Native Android and iOS apps | later |

Dropped in the rebuild: email newsletters (IMAP, inbox webhooks), "send to"
integrations, the CLI, local mode (embedded server), the Tauri iOS app.
