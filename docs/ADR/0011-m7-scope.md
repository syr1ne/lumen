# ADR 0011: Milestone 7 scope: languages, offline reading, no iPhone app yet

- Status: accepted
- Date: 2026-11-25

## Decisions (asked at the start of M7)

- **Languages:** the interface ships in **English, Simplified Chinese (zh-CN) and Japanese**. English text is the translation key (`t("Settings")`, `tf!("{n} unread", n = …)`), so a missing translation shows English instead of breaking. Catalogs are `crates/web/locales/<lang>.json`, fetched once at start-up, so they don't add to the app bundle. The language follows the account (Settings › General) and is remembered per device for the sign-in screen. Server error messages stay in English. Traditional Chinese and French (which Folo has) were not requested; adding a language is one more catalog file.
- **iPhone:** no native iOS app and no iPhone-specific work in M7 ("leave for later"). The web UI stays usable in mobile browsers.
- **Offline reading in remote mode:** a read-only cache in the service worker. The app shell and recent read-only API answers (subscriptions, lists, opened entries, settings) are kept network-first; read/star changes made offline are queued and sent when the connection returns. Cached account data is cleared on sign-in and sign-out, so a shared browser never shows one account's data to another. Local mode already works offline.
- **Bundle budget:** raised from 1.2 MB to **1.5 MB** gzipped instead of code splitting (see PERFORMANCE.md).

## Smaller calls made while building M7

- Appearance preferences (accent, fonts, sizes, motion, custom CSS) are stored with the account like the other UI settings, so they follow you between devices; theme, pane widths and shortcut overrides stay per device.
- Reader toolbar customisation is **show/hide per button** (hidden buttons stay in the palette and shortcuts); buttons keep their order.
- Code colouring is a small language-agnostic highlighter in the web app (comments, strings, numbers, keywords, calls) rather than a full grammar engine, which would add hundreds of KB.
- Find in page is offered in the desktop app (⌘F), where the web view has no find bar; browsers keep their own.
- Backups are a download of the whole database for admins (`VACUUM INTO`); restoring is "stop Lumen, put the file in place of `lumen.db`".
- Not done, recorded as replaced in PARITY.md: window blur/vibrancy, draggable dialogs, a log-file menu item (logs go to stdout/the terminal), native media context menus (the web view's own menu and Lumen's entry menu cover it), a mini timeline beside the reader (wide mode and quick look cover it), and writing straight into an Obsidian vault folder (the `obsidian://` link works on desktop too).
