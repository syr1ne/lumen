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
| Password change (signs out other sessions) | ✅ | ✅ | |
| Admin: list, disable, promote, delete, reset password | ✅ | ⏳ 6 | |
| Admin: registration mode, feed cap, invites | ✅ | ✅ | |
| Per-account feed cap, sign-in and sign-up rate limits | ✅ | | |
| `GET /meta` (versions, registration, features) | ✅ | ✅ | ✅ (checked when connecting) |
| Export your data | ⏳ 6 | ⏳ 6 | |

## Feeds

| Feature | Server | Web |
|---|---|---|
| Subscribe by URL, discovery from web pages | ✅ | ✅ |
| Popular-site mapping (profiles → feed or RSSHub route) | ✅ | ✅ |
| `rsshub://` routes on the server's RSSHub instance | ✅ | ✅ |
| OPML import / export with nested folders | ✅ | ✅ |
| Nested folders, rename, move, reorder | ✅ | ✅ (reorder by drag: later) |
| Shared feeds (fetched once for all followers) | ✅ | |
| Adaptive refresh, ETag / Last-Modified, backoff, per-host limits | ✅ | |
| Manual refresh | ✅ | ✅ |
| Full-text extraction, image proxy | ⏳ 4 | ⏳ 4 |

## Reading

| Feature | Server | Web |
|---|---|---|
| Timeline (keyset pages; by feed, folder, view; unread, starred, read later) | ✅ | ✅ (virtualized) |
| Reader, read / star / read later, mark all read | ✅ | ✅ |
| Live updates (SSE) | ✅ | ✅ |
| Keyboard shortcuts, command palette, themes, layouts (three-pane, wide, phone; sidebar side) | | ✅ |
| Views: Articles, Social, Pictures, Videos (Shorts filter), Audio | ⏳ 4 | ⏳ 4 |
| Search (Postgres full text) | ⏳ 4 | ⏳ 4 |
| Rules / actions, smart folders | ⏳ 4 | ⏳ 4 |
| Lists with public share links | ⏳ 4 | ⏳ 4 |

## Later

| Feature | Phase |
|---|---|
| AI: summaries, translation, chat, semantic search (pgvector); then scheduled tasks, MCP, TTS | 5 |
| Web Push (VAPID), desktop notifications, offline cache | 6 |
| Desktop: connect + keychain, `api_request`, tray and badge from Rust-held SSE, deep links (`feed:`, `lumen://`), single instance, start at login (off by default), close to tray, window state, signed auto-update | ✅ 3 |
| Native Android and iOS apps | later |

Dropped in the rebuild: email newsletters (IMAP, inbox webhooks), "send to"
integrations, the CLI, local mode (embedded server), the Tauri iOS app.
