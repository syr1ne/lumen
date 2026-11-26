# Lumen ↔ Folo Feature Parity Tracker

This file tracks every user-facing feature and every setting of **Folo** (formerly Follow), the open-source RSS reader, and maps each one to **Lumen**. Lumen is a from-scratch Rust RSS reader: Axum + SQLite backend, Leptos WASM frontend, Tauri 2 desktop.

Lumen differs from Folo on purpose:

- **Self-hosted accounts.** Sign-in with email and password on your own server (ADR 0009): the first account is the admin, each account has its own library, and there is no cloud service, social login or billing.
- **No billing.** Every Folo paid feature is unlimited.
- **Nested folders of any depth** instead of Folo's flat categories.
- **Its own UI.** Lumen does not use Folo's look, icon set or brand assets.
- **Self-hosted sync** (a Docker server plus the desktop app's remote mode) instead of Folo's cloud.

Paths in the second column are relative to the root of the Folo repository (the `Folo/` monorepo: `apps/desktop`, `apps/mobile`, `packages/internal`, `locales`). `wiki/…` refers to the Folo GitHub wiki. All descriptions are paraphrased. Nothing here is copied from Folo code.

---

## Legend

| Status | Meaning |
|---|---|
| `⬜ todo (M1)` | Planned for Milestone 1, **Foundation**: DB schema, fetch, parse, refresh scheduler, HTTP API, Docker image |
| `⬜ todo (M2)` | Milestone 2, **Core reader UI**: 3-pane layout, nested folder tree, Articles view, reader, read/star/read-later, OPML, command palette, keyboard shortcuts |
| `⬜ todo (M3)` | Milestone 3, **All views & media**: Social, Pictures, Videos, Audio, Notifications views, audio/video players, galleries |
| `⬜ todo (M4)` | Milestone 4, **Power features**: actions/rules, search, lists, inbox, integrations, notifications |
| `⬜ todo (M5)` | Milestone 5, **AI**: summaries, translation, chat, AI shortcuts, scheduled tasks, MCP, TTS |
| `⬜ todo (M6)` | Milestone 6, **Desktop/Tauri**: tray, OS integration, auto-update, deep links, remote mode |
| `⬜ todo (M7)` | Milestone 7, **Polish & settings completeness**: remaining appearance settings, languages, onboarding, About, CLI, offline reading (ADR 0011) |
| `✅ done` | Shipped and verified. |
| `⬜ later` | Deferred beyond M7 by the owner. |
| `🔁 intentionally replaced — <reason>` | Lumen deliberately does not copy this Folo feature. The reason says what Lumen does instead, if anything. |

## How to keep this file updated

1. **When a feature ships**, change its status to `✅ done (M<n>)`. If the Lumen setting key or route differs from the "Lumen equivalent" column, update that cell too.
2. **When scope moves between milestones**, edit the `M<n>` in place. Don't add a duplicate row.
3. **When Folo adds a feature** (check `locales/settings/en.json`, `packages/internal/shared/src/settings/defaults.ts` and `apps/desktop/layer/renderer/src/modules/command/hooks/use-command-binding.ts` on each Folo release), add a row to the matching section.
4. **When Lumen adds something Folo doesn't have**, add it to the last section, "Lumen additions beyond Folo".
5. **Regenerate the summary counts** after editing:
   ```sh
   grep -o '⬜ todo (M[0-9])' docs/PARITY.md | sort | uniq -c
   grep -c '| 🔁 intentionally replaced' docs/PARITY.md
   grep -c '| ✅ done' docs/PARITY.md
   ```
   (The additions section uses the same markers, so subtract its rows, or count only above the `## Lumen additions beyond Folo` heading.)
6. Keep descriptions paraphrased. Short UI labels are fine; don't paste Folo source or long strings.

## Summary counts

<!-- SUMMARY-START -->
Last updated: 2026-11-26 (M1–M7 complete, plus the post-M7 UI fixes and the iPhone app), against a local clone of the Folo repository.

**Folo parity rows: 478** (every row above "Lumen additions beyond Folo"; 464 originally, plus 11 rows split out of M2 rows whose later-milestone parts moved to M3/M4/M5/M7, and 3 split out in M5: MCP OAuth sign-in, highlights, speech-to-text transcripts)

| Status | Rows |
|---|---|
| ⬜ todo (M1) Foundation | 0 |
| ⬜ todo (M2) Core reader UI | 0 |
| ⬜ todo (M3) All views & media | 0 |
| ⬜ todo (M4) Power features | 0 |
| ⬜ todo (M5) AI | 0 |
| ⬜ todo (M6) Desktop/Tauri | 0 |
| ⬜ todo (M7) Polish & settings | 0 |
| ⬜ later (owner's call) | 0 |
| 🔁 intentionally replaced | 93 |
| ✅ done | 385 |

**Lumen additions: 30 rows** (all done, including smart folders, IMAP inboxes, ntfy/Gotify/Telegram, eight extra integrations, public list pages, local Ollama, Piper speech, semantic search, the desktop app's local and remote modes and the `lumen` CLI)

Settings tabs covered: General, Appearance, AI, Plan, Integration (+ custom integrations), Spotlight, CLI, Data Control, Shortcuts, Notifications, Lists, Feeds, Account (profile), About. Also covered: the Actions page, the RSSHub page, and the mobile-only settings screens (Appearance, Reading, General, Data, Privacy, Discover settings, Achievement).
<!-- SUMMARY-END -->

---

## Settings › General tab

Folo registers its settings tabs as route files in `apps/desktop/layer/renderer/src/pages/settings/(settings)/*.tsx`. Each file declares a name, an icon and a sort priority. The desktop tab order is: General, Appearance, AI, Plan, Integration, Spotlight, CLI, Data Control, Shortcuts, Notifications, Lists, Feeds, Account, About. Actions has its own page, `apps/desktop/layer/renderer/src/pages/(main)/(layer)/(subview)/action/index.tsx`. RSSHub also has its own page, `…/(subview)/rsshub/index.tsx`.

Defaults come from `packages/internal/shared/src/settings/defaults.ts` (abbreviated *defaults.ts* below).

| Folo feature / setting | Where in Folo (file path, relative to repo root) | Lumen equivalent | Status |
|---|---|---|---|
| **App › Launch at login** (`appLaunchOnStartup`, bool, default `false`). Desktop only. Starts hidden in the tray when the tray is enabled. | apps/desktop/layer/renderer/src/modules/settings/tabs/general.tsx | Settings › General › Desktop app › “Open at login” (autostart plugin); starts hidden in the tray | ✅ done (M6) |
| **App › Minimize to tray** (Electron store value, bool). Closing the window hides it to the tray. Removing the tray icon needs a restart. | apps/desktop/layer/renderer/src/modules/settings/tabs/general.tsx; apps/desktop/layer/main/src/lib/tray.ts | Settings › General › Desktop app › “Keep running in the tray when the window is closed” | ✅ done (M6) |
| **App › Language** (`language`, select, default = OS language). Shows each locale's translation completeness. Locales: en, ja, zh-CN, zh-TW, fr-FR. | apps/desktop/layer/renderer/src/modules/settings/tabs/general.tsx; locales/* | Settings › General › Language: English, 简体中文, 日本語 (ADR 0011); follows the account and is remembered per device for the sign-in screen | ✅ done (M7) |
| **AI Actions › AI Summary** (`summary`, bool, default `true`). Shows an AI summary at the top of entries. | apps/desktop/layer/renderer/src/modules/settings/tabs/general.tsx; packages/internal/shared/src/settings/defaults.ts | `ai.auto_summary` (global default, overridable per folder or feed). Off by default: every summary spends your own tokens | ✅ done (M5) |
| **AI Actions › AI Translation** (`translation`, bool, default `false`). Translates entries into the AI output language. | apps/desktop/layer/renderer/src/modules/settings/tabs/general.tsx; packages/internal/shared/src/settings/defaults.ts | `ai.auto_translate` | ✅ done (M5) |
| **AI Actions › AI Translation Mode** (`translationMode`, select `bilingual` / `translation-only`, default `bilingual`). Paid badge in Folo. | apps/desktop/layer/renderer/src/modules/settings/tabs/general.tsx (TranslationModeSelector) | `ai.translation_mode` (unlimited) | ✅ done (M5) |
| **AI Actions › AI Output Language** (`actionLanguage`, select, default `default` = UI language). Changing it clears the translation cache. | apps/desktop/layer/renderer/src/modules/settings/tabs/general.tsx (ActionLanguageSelector) | `ai.output_language` | ✅ done (M5) |
| **Subscription › Auto group feeds by site** (`autoGroup`, bool, default `true`). Feeds from the same domain are grouped automatically. | apps/desktop/layer/renderer/src/modules/settings/tabs/general.tsx; packages/internal/shared/src/settings/defaults.ts | `ui.group_by_site` (off by default in Lumen): feeds sharing a website are grouped inside their folder | ✅ done (M2) |
| **Subscription › Hide read** (`hideAllReadSubscriptions`, bool, default `false`). While Unread Only is on, subscriptions with no unread entries are hidden from the sidebar. | apps/desktop/layer/renderer/src/modules/settings/tabs/general.tsx; apps/desktop/layer/renderer/src/atoms/settings/general.ts | `subscriptions.hide_read_when_unread_only` (also hides empty folders) | ✅ done (M2) |
| **Subscription › Hide private** (`hidePrivateSubscriptionsInTimeline`, bool, default `false`). Hides private follows from the list and the timeline. | apps/desktop/layer/renderer/src/modules/settings/tabs/general.tsx | No public profile, so the idea of a "private follow" doesn't exist. The per-feed "Hide from timeline" option covers the same need. | 🔁 intentionally replaced — single-user, nothing is public by default |
| **Timeline › Show unread only** (`unreadOnly`, bool, default `false`). The timeline header toggle writes to this setting, so the choice persists. | apps/desktop/layer/renderer/src/modules/settings/tabs/general.tsx; packages/internal/shared/src/settings/defaults.ts | `timeline.unread_only` (persisted) | ✅ done (M2) |
| **Timeline › Group by date** (`groupByDate`, bool, default `false`). An "enhanced" setting. | apps/desktop/layer/renderer/src/modules/settings/tabs/general.tsx | `timeline.group_by_date` | ✅ done (M2) |
| **Timeline › Expand long social media** (`autoExpandLongSocialMedia`, bool, default `false`). An "enhanced" setting. | apps/desktop/layer/renderer/src/modules/settings/tabs/general.tsx | `ui.auto_expand_long_social` (Settings › General › Timeline); otherwise long posts are clamped with “Show more” | ✅ done (M3) |
| **Timeline › Autoplay videos** (`autoPlayVideo`, bool, default `true`). Autoplays videos and hover previews. | apps/desktop/layer/renderer/src/modules/settings/tabs/general.tsx; packages/internal/shared/src/settings/defaults.ts | `ui.autoplay_video`: hover previews in Videos, players start on open | ✅ done (M3) |
| **Timeline › Fade read items** (`dimRead`, bool, default `false`) | apps/desktop/layer/renderer/src/modules/settings/tabs/general.tsx | `timeline.dim_read` | ✅ done (M2) |
| **Timeline sort order** (`timelineSortOrder`, `asc`/`desc`, default `desc`). Set from the list header ("Sort newest first" or "Sort oldest unread first"). | packages/internal/shared/src/settings/interface.ts; apps/mobile/src/atoms/settings/general.ts | `timeline.sort_order`, overridable per folder | ✅ done (M2) |
| **Mark as read › When scrolling past article** (`scrollMarkUnread`, bool, default `true`) | apps/desktop/layer/renderer/src/modules/settings/tabs/general.tsx; packages/internal/shared/src/scroll-mark-read.ts | `reading.mark_read_on_scroll` | ✅ done (M2) |
| **Mark as read › When hovering over article** (`hoverMarkUnread`, bool, default `false`) | apps/desktop/layer/renderer/src/modules/settings/tabs/general.tsx | `reading.mark_read_on_hover` | ✅ done (M2) |
| **Mark as read › Single items when they enter view** (`renderMarkUnread`, bool, default `false`). For social posts and pictures. | apps/desktop/layer/renderer/src/modules/settings/tabs/general.tsx | `ui.mark_read_on_render`: Social and Pictures items count as read once fully on screen | ✅ done (M3) |
| **TTS › Voices** (`voice`, select, default `en-US-AvaMultilingualNeural`). The voice list comes from Folo's TTS service. Stored per device. | apps/desktop/layer/renderer/src/modules/settings/tabs/general.tsx (VoiceSelector); apps/desktop/layer/renderer/src/modules/player/tts-service.ts | `tts.engine` + `tts.voice`: the browser's voices, a provider voice (OpenAI-compatible `/audio/speech`), or downloaded Piper voices | ✅ done (M5) |
| **Network › Proxy** (Electron, text). Accepts socks/http URLs. A value with no scheme is treated as HTTP. Validated on blur or Enter. | apps/desktop/layer/renderer/src/modules/settings/tabs/general.tsx (NettingSetting); apps/desktop/layer/main/src/lib/proxy.ts | The server's proxy (Settings › Feeds › Proxy) carries feed and image traffic in both modes; the window itself follows the system proxy | 🔁 intentionally replaced — the server's own proxy setting covers Lumen's traffic |
| **Advanced › Enhanced Settings** (`enhancedSettings`, bool, default `false`). A confirmation dialog unlocks the "enhanced" settings listed below. | apps/desktop/layer/renderer/src/modules/settings/tabs/general.tsx; packages/internal/shared/src/settings/hook.ts | Lumen shows every setting, grouped under "Advanced" sections | 🔁 intentionally replaced — no hidden tier; advanced options are always visible but collapsed |
| **Secure › Warn before opening external links** (`jumpOutLinkWarn`, bool, default `true`). Asks before leaving the app, with a "Trust this domain" option. | packages/internal/shared/src/settings/defaults.ts; apps/desktop/layer/renderer/src/modules/entry-content/components/WarnGoToExternalLink.tsx | Settings › General › “Warn before opening links to other sites”, with “Always trust” per site and a list of trusted sites | ✅ done (M7) |
| **Send anonymous data** (`sendAnonymousData`, bool, default `true`). Telemetry. | packages/internal/shared/src/settings/defaults.ts; apps/mobile/src/modules/settings/routes/Data.tsx | No telemetry at all | 🔁 intentionally replaced — Lumen collects no telemetry |
| **Open links in external app** (`openLinksInExternalApp`, mobile, bool, default `false`) | packages/internal/shared/src/settings/defaults.ts; apps/mobile/src/modules/settings/routes/General.tsx | Desktop app: web links always open in the default browser | 🔁 intentionally replaced — the desktop app always uses the default browser for links |
| **Show quick timeline** (`showQuickTimeline`, mobile, default `true`). Strip of top timelines on mobile. | packages/internal/shared/src/settings/defaults.ts | The view tabs are always shown above the list | 🔁 intentionally replaced — the view tabs are the strip |
| **Local-only vs synced keys.** Language, voice, launch-at-login and telemetry never sync. Every other setting syncs to the account. | apps/desktop/layer/renderer/src/atoms/settings/general.ts | Server-side groups per account (`ui`, `ai`) or server-wide (`fetch`, `media`, sign-up); per computer: `desktop.json` (mode, server, close to tray), autostart, window state; per browser: theme and pane widths | ✅ done (M6) |

## Settings › Appearance tab

| Folo feature / setting | Where in Folo (file path, relative to repo root) | Lumen equivalent | Status |
|---|---|---|---|
| **Common › Theme** (segment: System / Light / Dark). Command palette entries can also switch theme. | apps/desktop/layer/renderer/src/modules/settings/tabs/appearance.tsx (AppThemeSegment) | `ui.theme` (`system`/`light`/`dark`); the corner button switches to the opposite of what's on screen (back to “match system” when that matches), so every click changes the theme | ✅ done (M2) |
| **Common › Accent Color** (`accentColor`, default `orange`). Presets: orange, blue, green, purple, pink, red, yellow, gray, plus a custom hex value (`customAccentColor`). Stored per device. | apps/desktop/layer/renderer/src/modules/settings/tabs/appearance.tsx (AccentColorSelector); packages/internal/shared/src/settings/defaults.ts | Settings › Appearance › Accent colour: Lumen green, 8 presets or any colour | ✅ done (M7) |
| **Common › Global Font Size** (`uiTextSize`, default 16). Options: Smaller / Default / Medium / Large. Also sets the content font size. | apps/desktop/layer/renderer/src/modules/settings/tabs/appearance.tsx (GlobalFontSize) | Settings › Appearance › Interface size: Smaller / Default / Larger / Largest | ✅ done (M7) |
| **Common › Global Font** (`uiFontFamily`, default `system-ui`). System font, installed fonts, or a custom font name. Stored per device. | apps/desktop/layer/renderer/src/modules/settings/sections/fonts.tsx | Settings › Appearance › Interface font: system, sans, serif, mono or any installed font by name | ✅ done (M7) |
| **Common › Content Line Height** (`contentLineHeight`, default 1.75). Tight 1.25 / Snug 1.375 / Normal 1.5 / Relaxed 1.75 / Loose 2. | apps/desktop/layer/renderer/src/modules/settings/tabs/appearance.tsx (ContentLineHeight) | Settings › Appearance › Line height: Tight / Snug / Normal / Relaxed / Loose | ✅ done (M7) |
| **Subscription List › Show unread count** (`sidebarShowUnreadCount`, default `true`) | apps/desktop/layer/renderer/src/modules/settings/tabs/appearance.tsx | `sidebar.show_unread_counts` (folder counts roll up) | ✅ done (M2) |
| **Subscription List › Hide special badges** (`hideExtraBadge`, default `false`). Hides the Boost and Claimed badges. Enhanced setting. | apps/desktop/layer/renderer/src/modules/settings/tabs/appearance.tsx | Lumen has no boost or claim badges | 🔁 intentionally replaced — boosts and claims don't exist in Lumen |
| **Interface & Window › Opaque sidebars** (`opaqueSidebar`, default `false`). Window vibrancy/blur, only where the OS supports it. Stored per device. | apps/desktop/layer/renderer/src/modules/settings/tabs/appearance.tsx | — | 🔁 intentionally replaced — Lumen uses opaque surfaces (ADR 0011) |
| **Interface & Window › Show modal overlay** (`modalOverlay`, default `true`). Enhanced setting. | apps/desktop/layer/renderer/src/modules/settings/tabs/appearance.tsx | Settings › Appearance › “Dim the page behind dialogs” | ✅ done (M7) |
| **Modal draggable** (`modalDraggable`, default `true`). Hidden setting. | packages/internal/shared/src/settings/defaults.ts | — | 🔁 intentionally replaced — dialogs stay centred (ADR 0011) |
| **Interface & Window › Reduce motion** (`reduceMotion`, default `false`). Enhanced setting. | apps/desktop/layer/renderer/src/modules/settings/tabs/appearance.tsx | Settings › Appearance › Reduce motion; the system setting is always honoured | ✅ done (M7) |
| **Interface & Window › Use hand cursor** (`usePointerCursor`, default `false`/null). Enhanced setting. | apps/desktop/layer/renderer/src/modules/settings/tabs/appearance.tsx | Settings › Appearance › “Hand cursor on clickable things” | ✅ done (M7) |
| **System Integration › Show as badge** (`showDockBadge`, default `true`). Unread count on the dock icon (macOS/Linux). | apps/desktop/layer/renderer/src/modules/settings/tabs/appearance.tsx; apps/desktop/layer/main/src/lib/dock.ts | Settings › General › Desktop app › “Unread count on the app icon” | ✅ done (M7) |
| **Typography › Content Font** (`readerFontFamily`, default `inherit`). Default (UI font), System, installed fonts, Custom. Stored per device. | apps/desktop/layer/renderer/src/modules/settings/sections/fonts.tsx | Settings › Appearance › Article font: reading serif, sans, serif, mono or any installed font by name | ✅ done (M7) |
| **Content font size** (`contentFontSize`, default 16). Set together with the global size on desktop and separately on mobile. | packages/internal/shared/src/settings/defaults.ts | Settings › Appearance › Article text size (14–26 px), separate from the interface size | ✅ done (M7) |
| **Content Display › Thumbnail Ratio** (`thumbnailRatio`, `square`/`original`, default `square`) | apps/desktop/layer/renderer/src/modules/settings/tabs/appearance.tsx (ThumbnailRatio) | `timeline.thumbnail_ratio` | ✅ done (M2) |
| **Content Display › Date Format** (`dateFormat`, default `default`). Options: MM/DD/YY HH:mm, DD/MM/YYYY HH:mm, and locale formats L, LTS, LT, LLLL, LL, LLL. Only shown with Enhanced on. | apps/desktop/layer/renderer/src/modules/settings/tabs/appearance.tsx (DateFormat) | Settings › Appearance › Dates: relative and local, or 2026-11-25 / 25/11/2026 / 11/25/2026 with time | ✅ done (M7) |
| **Content Display › Hide recent readers & view counts** (`hideRecentReader`, default `false`) | apps/desktop/layer/renderer/src/modules/settings/tabs/appearance.tsx | No social reader data in Lumen | 🔁 intentionally replaced — no other users, so no reader avatars or view counts |
| **Content Display › Render inline style** (`readerRenderInlineStyle`, default `true`). Keeps the source HTML's inline styles. Enhanced setting. | apps/desktop/layer/renderer/src/modules/settings/tabs/appearance.tsx | `reader.render_inline_styles` (sanitised server-side) | ✅ done (M2) |
| **Code Highlighting › Code highlight theme** (`codeHighlightThemeLight` default `github-light`, `codeHighlightThemeDark` default `github-dark`). Shiki themes, shown with Enhanced on. | apps/desktop/layer/renderer/src/modules/settings/tabs/appearance.tsx (ShikiTheme) | Code colours follow the light or dark theme | 🔁 intentionally replaced — one built-in code colour scheme per theme (ADR 0011) |
| **Code Highlighting › Guess code language** (`guessCodeLanguage`, default `true`). Uses a model to detect the language of unlabelled code blocks. Electron only. | apps/desktop/layer/renderer/src/modules/settings/tabs/appearance.tsx | A language-agnostic highlighter (comments, strings, numbers, keywords, calls) needs no language detection | 🔁 intentionally replaced — the highlighter doesn't need to know the language |
| **Customization › Custom CSS** (`customCSS`, string). Editor modal with live preview of the article behind it. | apps/desktop/layer/renderer/src/modules/settings/tabs/appearance.tsx (CustomCSS / CustomCSSModal); apps/desktop/layer/renderer/src/modules/editor | Settings › Appearance › Custom CSS, applied live as you type | ✅ done (M7) |
| **Customization › Customize Toolbar** (`toolbarOrder` `{main, more}`). Drag-and-drop between "Quick Actions" and "More Actions", with a "Reset to default layout" button. Default main row: Read, Star, Readability, View source, Share. Everything else goes under More. | apps/desktop/layer/renderer/src/modules/settings/tabs/appearance.tsx; apps/desktop/layer/renderer/src/modules/customize-toolbar/constant.ts | Settings › Appearance › Reader toolbar: show or hide each button (hidden ones stay in the palette and shortcuts); no reordering | ✅ done (M7) |
| **Customization › Customize View Tabs** (`timelineTabs` `{visible, hidden}`). Drag view tabs between Visible and Hidden and reorder them. The first tab is fixed. | apps/desktop/layer/renderer/src/modules/settings/tabs/appearance.tsx; apps/desktop/layer/renderer/src/modules/subscription-column/TimelineTabsSettingsModal.tsx | `ui.view_order` + `ui.hidden_views` (Settings › Appearance › Views: move up/down, show/hide; Articles stays first). Number keys and Tab follow the order | ✅ done (M3) |
| **Appearance local-only keys.** UI font, reader font, opaque sidebar and accent color stay per device. | apps/desktop/layer/renderer/src/atoms/settings/ui.ts | Appearance preferences follow the account; theme, pane widths and custom shortcuts stay per device | 🔁 intentionally replaced — most appearance preferences follow the account (ADR 0011) |

## Settings › Hidden layout & view state

These settings have no tab of their own. Folo writes them from the UI and syncs them.

| Folo feature / setting | Where in Folo (file path, relative to repo root) | Lumen equivalent | Status |
|---|---|---|---|
| Entry column width (`entryColWidth`, default 450). Resizable, double-click resets it. | packages/internal/shared/src/settings/defaults.ts; locales/app/en.json (`resize.tooltip.*`) | `layout.timeline_width` | ✅ done (M2) |
| Subscription/feed column width (`feedColWidth`, default 256) | packages/internal/shared/src/settings/defaults.ts | `layout.sidebar_width` | ✅ done (M2) |
| AI panel width (`aiColWidth`, default 384) | packages/internal/shared/src/settings/defaults.ts | `layout.ai_panel_width` | ✅ done (M5) |
| Pictures view: masonry vs grid (`pictureViewMasonry`, default `true`) | packages/internal/shared/src/settings/defaults.ts; apps/desktop/layer/renderer/src/modules/entry-column/layouts/buttons/SwitchToMasonryButton.tsx | `ui.pictures_masonry`, overridable per folder (`pictures_masonry` in folder settings); header toggle and `timeline.masonry` command | ✅ done (M3) |
| Pictures view: image only (`pictureViewImageOnly`, default `false`) | packages/internal/shared/src/settings/defaults.ts | `ui.pictures_image_only`; header toggle and `timeline.image_only` command | ✅ done (M3) |
| Wide mode (`wideMode`, default `false`). Hides the reader pane for wide views. | packages/internal/shared/src/settings/defaults.ts; packages/internal/constants/src/tabs.tsx | `ui.wide_mode` (+ `layout.wide` command): the list takes the reader's space and entries open in quick look. Pictures and Videos are always wide | ✅ done (M3) |
| Discover language (`discoverLanguage`, `all`/`eng`/`cmn`/`fra`). Default depends on the UI language. | packages/internal/shared/src/settings/defaults.ts; apps/mobile/src/screens/(modal)/DiscoverSettingsScreen.tsx | `ui.discover_language` (All, English, Chinese, Japanese, French, German) for the RSSHub catalogue | ✅ done (M4) |
| Subscription sort (alphabetical asc/desc, unread count asc/desc) | locales/app/en.json (`sidebar.sort.*`); apps/desktop/layer/renderer/src/modules/subscription-column/sort-by | `sidebar.sort` (applies within each folder level) | ✅ done (M2) |
| Sidebar collapsed state (toggle subscription column) | apps/desktop/layer/renderer/src/modules/command/commands/layout.tsx | `layout.sidebar_collapsed` | ✅ done (M2) |
| AI chat panel style (`panelStyle`, Floating/Fixed, default Floating) | apps/desktop/layer/renderer/src/atoms/settings/ai.ts | `ai.panel_style` | ✅ done (M5) |

## Settings › AI tab

| Folo feature / setting | Where in Folo (file path, relative to repo root) | Lumen equivalent | Status |
|---|---|---|---|
| **Features › Panel Style** (Floating / Fixed) | apps/desktop/layer/renderer/src/modules/settings/tabs/ai/PanelStyleSection.tsx | `ai.panel_style` | ✅ done (M5) |
| **Features › AI Assistant Indicator** (`showSplineButton`, default `true`). Floating AI button in the bottom-right corner. | apps/desktop/layer/renderer/src/modules/settings/tabs/ai.tsx; apps/desktop/layer/renderer/src/modules/app-layout/ai/AISplineButton.tsx | `ai.show_launcher_button` | ✅ done (M5) |
| **Features › Auto scroll when streaming** (`autoScrollWhenStreaming`, default `true`) | apps/desktop/layer/renderer/src/modules/settings/tabs/ai.tsx; packages/internal/shared/src/settings/defaults.ts | `ai.autoscroll_streaming` | ✅ done (M5) |
| **Personalization › Personalize prompt** (`personalizePrompt`, text with a character limit). Added to every AI request. | apps/desktop/layer/renderer/src/modules/settings/tabs/ai/PersonalizePromptSection.tsx | `ai.personal_prompt` | ✅ done (M5) |
| AI timeline prompt (`aiTimelinePrompt`). Controls how "sort by importance" ranks entries. | packages/internal/shared/src/settings/defaults.ts | `ai.timeline_ranking_prompt` | ✅ done (M5) |
| **AI Shortcuts** list: add, edit, delete, enable/disable. Fields: name, prompt, optional custom prompt over a server default, icon, hotkey, display targets (Timeline list and/or Entry details). | apps/desktop/layer/renderer/src/modules/settings/tabs/ai/shortcuts/*; packages/internal/shared/src/settings/interface.ts (`AIShortcut`) | `ai.shortcuts[]` with the same fields (prompt templates). Lumen ships built-in defaults locally. | ✅ done (M5) |
| Built-in default AI shortcuts: "Summarize timeline", "Recommend feeds" | packages/internal/shared/src/settings/defaults.ts (`DEFAULT_SUMMARIZE_TIMELINE_SHORTCUT_ID`, `DEFAULT_RECOMMEND_FEEDS_SHORTCUT_ID`); apps/desktop/layer/renderer/src/atoms/settings/ai.ts | Bundled shortcut presets | ✅ done (M5) |
| **AI Tasks** (scheduled): create, edit, delete, test run, view reports. Fields: name (max 50), prompt (max 2000), schedule (Once / Daily / Weekly / Monthly, with date, time and day), quick presets (Tomorrow 9AM, Daily 6PM, Mon 9AM, 1st 9AM), email the result. Status: scheduled / paused / completed. | apps/desktop/layer/renderer/src/modules/settings/tabs/ai/tasks/TaskSchedulingSection.tsx; apps/desktop/layer/renderer/src/modules/ai-task; locales/ai/en.json (`tasks.*`, `schedule.*`) | Server-side scheduled AI jobs (cron). Results go to an "AI Reports" feed and can notify via ntfy, Gotify, Telegram or SMTP. | ✅ done (M5) |
| **Integration › MCP Services**: enable toggle (`mcpEnabled`, default `false`). Service list fields: name, transport (`streamable-http` / `sse`), URL, headers, OAuth authorisation flow. Actions: connect, disconnect, refresh tools, edit, delete. Shows tool, resource and prompt counts, created date and last used. | apps/desktop/layer/renderer/src/modules/settings/tabs/ai/mcp/*; packages/internal/shared/src/settings/interface.ts (`MCPService`) | MCP servers (Settings → AI): Lumen is an MCP *client* for chat and task tools; Streamable HTTP and HTTP+SSE; header values encrypted; tool, resource and prompt counts, last used, connected. OAuth sign-in is the next row | ✅ done (M5) |
| MCP OAuth authorisation flow (sign in to an MCP server instead of pasting a token) | apps/desktop/layer/renderer/src/modules/settings/tabs/ai/mcp/* | "Sign in" on an MCP server: protected-resource and authorization-server discovery, dynamic client registration, PKCE (S256) with a `resource` indicator, tokens encrypted and refreshed | ✅ done (M5) |
| MCP presets: GitHub, Linear, Notion, Fabric, Custom | apps/desktop/layer/renderer/src/modules/settings/tabs/ai/mcp/MCPPresetSelectionModal.tsx | Preset templates (URL and auth hints) | ✅ done (M5) |
| **BYOK** (`byok.enabled`, `byok.providers[]`). Providers: OpenAI, Google, Vercel AI Gateway, OpenRouter. Fields: base URL (optional), API key, headers. Plus-tier feature in Folo. | apps/desktop/layer/renderer/src/modules/settings/tabs/ai/byok/*; packages/internal/shared/src/settings/interface.ts (`ByokProviderName`) | AI providers are always user-supplied: OpenAI-compatible (base URL + key), Anthropic, Google, OpenRouter, Ollama. Keys are encrypted at rest. | ✅ done (M5) |
| AI model selection (per plan: none / curated / all high-end) | locales/settings/en.json (`plan.featureValues.AI_MODEL_SELECTION.*`) | `ai.model` per task type (chat / summary / translation / embeddings), any model the provider has | ✅ done (M5) |
| **AI Credits Usage**: progress ring, warning banner, detailed modal with Overview, History, Patterns and Efficiency tabs, usage by operation (chat, task, onboarding, title generation), 30-day trends, peak hours | apps/desktop/layer/renderer/src/modules/settings/tabs/ai/usage/* | No credits. Token use per provider, model and task is logged locally (Settings → AI › Token use). | 🔁 intentionally replaced — no credit system; Lumen may show raw token counts from providers |
| Security disclosure: OAuth and BYOK keys are stored encrypted | apps/desktop/layer/renderer/src/modules/settings/tabs/ai.tsx (AISecurityDisclosureSection) | Note in the AI settings about local encryption of keys | ✅ done (M5) |
| AI rate-limit / credits-left pill and token usage pill per message (model, provider, duration, credits) | locales/ai/en.json (`rate_limit.*`, `token_usage_pill.*`) | Per-message model and token info (no credits) | ✅ done (M5) |

## Settings › Integration tab (built-in integrations)

Folo stores integration secrets locally and never uploads them. The tab has search, built-in categories (Reading Services, Knowledge Management, Media Tools, Download Tools) and a "configured n/total" count. Each enabled integration adds a command to the entry toolbar's "More" menu.

| Folo feature / setting | Where in Folo (file path, relative to repo root) | Lumen equivalent | Status |
|---|---|---|---|
| Integration search box and category grouping, configured/enabled status chips | apps/desktop/layer/renderer/src/modules/settings/tabs/integration/index.tsx | Settings › Integrations: search, groups (read later, notes, media), On / Off / Needs setup chips | ✅ done (M4) |
| Integration settings export / import (JSON file) | apps/desktop/layer/renderer/src/modules/settings/tabs/integration/index.tsx; locales/settings/en.json (`integration.export.*`, `integration.import.*`) | `GET /api/integrations/export` (optionally with secrets) and `POST /api/integrations/import`, buttons in the tab | ✅ done (M4) |
| Save AI summary as description (`saveSummaryAsDescription`, default `false`). Sends the AI summary as the description field to services that take one. | packages/internal/shared/src/settings/defaults.ts | `integrations.send_ai_summary_as_description` | ✅ done (M5) |
| Use browser fetch (`useBrowserFetch`, Electron only, default `false`). Chooses between browser fetch and native fetch for custom integrations. | packages/internal/shared/src/settings/defaults.ts; apps/desktop/layer/renderer/src/atoms/settings/integration.ts | All integration calls run server-side (no CORS issue) | 🔁 intentionally replaced — Lumen's backend makes integration HTTP calls, so there's no browser/native split |
| **Eagle**: enable (`enableEagle`). "Save media to Eagle" sends images and videos to the local Eagle app API. Also in the native image context menu. | packages/internal/shared/src/settings/defaults.ts; apps/desktop/layer/renderer/src/modules/command/commands/integration.tsx; locales/native/en.json | Eagle: images and videos sent to Eagle's local API (configurable address; works when Lumen runs on the same computer) | ✅ done (M4) |
| **Readwise**: enable (`enableReadwise`), access token (`readwiseToken`). "Save to Readwise" (Reader API). | packages/internal/shared/src/settings/defaults.ts; apps/desktop/layer/renderer/src/modules/command/commands/integration.tsx | Readwise Reader integration | ✅ done (M4) |
| **Instapaper**: enable, username (`instapaperUsername`), password (`instapaperPassword`). "Save to Instapaper". | packages/internal/shared/src/settings/defaults.ts | Instapaper Simple API (password encrypted server-side), selection sent along | ✅ done (M4) |
| **Obsidian**: enable, vault path (`obsidianVaultPath`, folder picker). Writes a Markdown note with frontmatter into the vault. | packages/internal/shared/src/settings/defaults.ts; apps/desktop/layer/main/src/ipc/services/obsidian-frontmatter.ts | Obsidian: an `obsidian://new` note with frontmatter and the article as Markdown, opened on this device (the same link works from the desktop app) | ✅ done (M4) |
| **Outline**: enable, API base URL (`outlineEndpoint`), API key (`outlineToken`), collection UUID or urlId (`outlineCollection`) | packages/internal/shared/src/settings/defaults.ts | Outline integration | ✅ done (M4) |
| **Readeck**: enable, base URL (`readeckEndpoint`), API token (`readeckToken`) | packages/internal/shared/src/settings/defaults.ts | Readeck integration | ✅ done (M4) |
| **Cubox**: enable, API URL (`cuboxToken`), Auto Memo mode (`enableCuboxAutoMemo`: saves the selected text as a memo) | packages/internal/shared/src/settings/defaults.ts | Cubox integration, including memo-from-selection | ✅ done (M4) |
| **Zotero**: enable, user ID (`zoteroUserID`), API token (`zoteroToken`). Handles library-locked, version-conflict and too-many-items errors. | packages/internal/shared/src/settings/defaults.ts; locales/app/en.json (`entry_actions.zotero_error.*`) | Zotero web API (web page item), with clear messages for locked library, version conflict and too many items | ✅ done (M4) |
| **qBittorrent**: enable, WebUI host (`qbittorrentHost`), username, password. "Download with qBittorrent" adds every torrent or magnet URL in the entry. | packages/internal/shared/src/settings/defaults.ts; locales/app/en.json (`entry_actions.save_to_qbittorrent`) | qBittorrent WebUI: every torrent / magnet link in the entry (plus Transmission) | ✅ done (M4) |
| **Notion**: connect with an internal integration token (stored locally, unencrypted), search and pick a database/data source, refresh fields, and map fields. Title and body are always saved. Optional mappings: original URL → URL, published at → Date, author / categories / source / original excerpt / existing AI summary → text. Saves images, warns on partial saves, disconnect clears mappings. | apps/desktop/layer/renderer/src/modules/settings/tabs/integration/NotionSettings.tsx; apps/desktop/layer/main/src/lib/notion; apps/desktop/layer/main/src/ipc/services/notion.ts | Notion: database picker, title and URL properties, body as paragraph blocks; token encrypted server-side | ✅ done (M4) |
| "View saved item" link in the success toast, plus per-integration failure toasts | locales/app/en.json (`entry_actions.view_saved_item`, `entry_actions.failed_to_save_to_*`) | Toast with a “View” button when the service returns a link; error toasts name the service | ✅ done (M4) |

## Settings › Custom integrations

| Folo feature / setting | Where in Folo (file path, relative to repo root) | Lumen equivalent | Status |
|---|---|---|---|
| Enable custom integrations (`enableCustomIntegration`, default `false`) | apps/desktop/layer/renderer/src/modules/settings/tabs/integration/CustomIntegrationSection.tsx | Always available (no switch needed) | ✅ done (M4) |
| Custom integration list: create, edit, delete, enable/disable, search | apps/desktop/layer/renderer/src/modules/settings/tabs/integration/CustomIntegrationSection.tsx; packages/internal/shared/src/settings/interface.ts (`CustomIntegration`) | Custom integrations: create, edit, delete, on/off | ✅ done (M4) |
| Field: name and icon (Bookmark, Document, Download, External link, Link, Picture, Save, Send, Share, Star) | apps/desktop/layer/renderer/src/modules/settings/tabs/integration/CustomIntegrationModal.tsx | Name plus one of eight Lumen icons | ✅ done (M4) |
| Type **HTTP request**: method (GET/POST/PUT/PATCH/DELETE), URL template, header key/value pairs (values may contain placeholders), body template (POST/PUT/PATCH, JSON allowed) | apps/desktop/layer/renderer/src/modules/settings/tabs/integration/CustomIntegrationModal.tsx; packages/internal/shared/src/settings/interface.ts (`FetchTemplate`) | HTTP template (method, URL, headers, body), sent by the server | ✅ done (M4) |
| Type **URL scheme**: a scheme template (e.g. `obsidian://…`, `bear://…`, `drafts://…`) opened with the system handler | apps/desktop/layer/renderer/src/modules/settings/tabs/integration/CustomIntegrationModal.tsx; packages/internal/shared/src/settings/interface.ts (`URLSchemeTemplate`) | URL scheme template opened on the device (javascript:, data:, file: refused) | ✅ done (M4) |
| Placeholders: `[title]`, `[url]`, `[content_html]`, `[content_markdown]`, `[summary]`, `[description]`, `[author]`, `[published_at]` (ISO). Click to copy. | locales/settings/en.json (`integration.custom_integrations.placeholders.fields.*`) | Same placeholders plus `[feed_title]`, `[feed_url]`, `[folder_path]`, `[tags]`, `[entry_id]`, `[selection]`; escaped for URLs, JSON bodies and headers | ✅ done (M4) |
| Preview: rendered request (URL, headers, body) or rendered URL scheme, with protocol info | apps/desktop/layer/renderer/src/modules/settings/tabs/integration/CustomIntegrationModal.tsx (`integration.custom_integrations.preview.*`) | “Preview with the open entry” renders the request or URL | ✅ done (M4) |
| Custom integration appears as a toolbar/More command (`integration:custom`) | apps/desktop/layer/renderer/src/modules/command/commands/id.ts | Each one appears in “Save to…” (reader toolbar, entry menu, Shift+S) and in ⌘K | ✅ done (M4) |

## Settings › Spotlight tab (keyword highlighting)

| Folo feature / setting | Where in Folo (file path, relative to repo root) | Lumen equivalent | Status |
|---|---|---|---|
| Spotlight rules list (`spotlights[]`, default empty). Highlights words or patterns in the timeline, opened entries and AI summaries. When rules overlap, the higher rule wins. | apps/desktop/layer/renderer/src/modules/settings/tabs/spotlight.tsx; packages/internal/shared/src/spotlight.ts; apps/desktop/layer/renderer/src/modules/spotlight/HighlightedText.tsx | `ui.spotlights[]`: highlights in every list layout, social posts and the reader (global; folder scoping isn't needed with rules and smart folders) | ✅ done (M4) |
| Rule fields: enabled, pattern, type (keyword / regex, with regex validation), case sensitive, color (10 presets or custom) | apps/desktop/layer/renderer/src/modules/settings/tabs/spotlight.tsx; packages/internal/shared/src/spotlight.ts | Same fields: on/off, pattern, keyword or regex (validated), case sensitive, ten colours or a custom one | ✅ done (M4) |
| Add rule, delete, move up / move down (priority) | apps/desktop/layer/renderer/src/modules/settings/tabs/spotlight.tsx | Add, delete, move up / down | ✅ done (M4) |
| Spotlight rules sync with the appearance settings | apps/desktop/layer/renderer/src/atoms/settings/spotlight.ts | Stored server-side with the reader preferences (every device) | ✅ done (M4) |

## Settings › Data Control tab

| Folo feature / setting | Where in Folo (file path, relative to repo root) | Lumen equivalent | Status |
|---|---|---|---|
| **Data › Import subscriptions from OPML** (mobile Data page; on desktop it's in Discover › Import). Result shows imported / already subscribed / failed. | apps/mobile/src/modules/settings/routes/Data.tsx; apps/desktop/layer/renderer/src/modules/discover/DiscoverImport.tsx | OPML import. Nested `<outline>`s become nested folders. | ✅ done (M2) |
| **Export Data › Export Feeds (OPML)**. Options: RSSHub URL (base URL to resolve `rsshub://` routes, empty = rsshub.app), Folder Mode (by Category or by View). | apps/desktop/layer/renderer/src/modules/settings/tabs/data-control.tsx | OPML export of the full folder tree. Option: flatten / by view / by folder. RSSHub routes resolved against the configured instance. | ✅ done (M2) |
| **Export Data › Export Database** (full backup including articles) | apps/desktop/layer/renderer/src/modules/settings/tabs/data-control.tsx | Settings › Data › Download a backup (admins; the whole database via VACUUM INTO, `GET /api/admin/backup`); restore by replacing lumen.db | ✅ done (M7) |
| Export local database (mobile) | apps/mobile/src/modules/settings/routes/Data.tsx | Same backup download | ✅ done (M7) |
| **Maintenance › Rebuild Database**. Clears the local data cache when rendering breaks. | apps/desktop/layer/renderer/src/modules/settings/tabs/data-control.tsx | Settings › Data › Reset this device (local storage and cached app files) | ✅ done (M7) |
| **Maintenance › Log File** (reveal the log file in Finder/Explorer) | apps/desktop/layer/renderer/src/modules/settings/tabs/data-control.tsx; apps/desktop/layer/main/src/logger.ts | Logs go to stdout (server) or the terminal (desktop) | 🔁 intentionally replaced — no log file to reveal |
| **Clean Cache** (Electron app cache / web service-worker cache) | apps/desktop/layer/renderer/src/modules/settings/tabs/data-control.tsx | Settings › Data › Empty the image cache (admins) and Reset this device | ✅ done (M7) |
| **App Cache Limit** (slider 0–500 MB, step 100) | apps/desktop/layer/renderer/src/modules/settings/tabs/data-control.tsx | Settings › Images & media › Image cache size | ✅ done (M7) |
| Clear All Data (app menu) | locales/native/en.json (`menu.clearAllData`); apps/desktop/layer/main/src/lib/cleaner.ts | Settings › Data › Reset this device; Settings › Account › Delete account for the data on the server | ✅ done (M7) |

## Settings › Notifications tab

| Folo feature / setting | Where in Folo (file path, relative to repo root) | Lumen equivalent | Status |
|---|---|---|---|
| Explainer: notifications are driven by Actions ("Notification of new entry") | apps/desktop/layer/renderer/src/modules/settings/tabs/notifications.tsx | Settings › Notifications explains it and links to Rules | ✅ done (M4) |
| Registered notification channels list (one per device/browser, marking the current client) | apps/desktop/layer/renderer/src/modules/settings/tabs/notifications.tsx | Channels list (web push per browser, marked “this browser”, plus ntfy, Gotify, Telegram, webhook); the desktop app shows them as native notifications (M6) | ✅ done (M4) |
| Test notification button per channel | apps/desktop/layer/renderer/src/modules/settings/tabs/notifications.tsx | “Send test”, with last sent / last error per channel | ✅ done (M4) |
| Web: browser permission prompt flow | apps/desktop/layer/renderer/src/modules/settings/tabs/notifications.tsx (`notifications.empty.description_web`) | “Allow” prompt in the rules editor when a rule notifies; shows blocked/unsupported states | ✅ done (M4) |

## Settings › Shortcuts tab

| Folo feature / setting | Where in Folo (file path, relative to repo root) | Lumen equivalent | Status |
|---|---|---|---|
| Shortcut list grouped by category (Layout, Subscription, Timeline, Entry, Entry Render, Global, …) | apps/desktop/layer/renderer/src/modules/command/shortcuts/SettingShortcuts.tsx; apps/desktop/layer/renderer/src/modules/settings/tabs/shortcut.tsx | Shortcuts settings page | ✅ done (M2) |
| Rebind a shortcut ("press keys to record"), stored as per-device overrides | apps/desktop/layer/renderer/src/modules/command/hooks/use-command-binding.ts (`overrideCommandShortcutsAtom`) | Settings › Shortcuts: click a shortcut and press the new keys; stored per device | ✅ done (M7) |
| Customisable commands: toggle sidebar, mark all read, open feed / open site in browser, next/previous view tab, toggle folder, refetch, unread only, copy link, copy title, open in browser, toggle read, share, star, TTS | apps/desktop/layer/renderer/src/modules/command/hooks/use-command-binding.ts (`allowCustomizeCommands`) | Every command in the registry can be given a shortcut | ✅ done (M7) |
| Conflict detection (warns when a shortcut is already used by another command) | apps/desktop/layer/renderer/src/modules/command/hooks/use-command-binding.ts (`useIsShortcutConflict`) | Warning when the keys are already used by another command | ✅ done (M7) |
| Reset one shortcut / reset all to defaults / undo | locales/shortcuts/en.json (`settings.shortcuts.*`) | Reset per shortcut and Reset all | ✅ done (M7) |
| "Custom" badge on overridden shortcuts | locales/shortcuts/en.json | “Custom” badge on rebound shortcuts | ✅ done (M7) |

## Settings › Lists tab

| Folo feature / setting | Where in Folo (file path, relative to repo root) | Lumen equivalent | Status |
|---|---|---|---|
| List of owned lists (title, view, subscriber count, edit, delete) | apps/desktop/layer/renderer/src/modules/settings/tabs/lists/index.tsx | Lists section in the sidebar with edit and delete; no subscriber counts (lists aren't shared between accounts) | ✅ done (M4) |
| Create / edit list: title (required), description, image, view | apps/desktop/layer/renderer/src/modules/settings/tabs/lists/modals.tsx | List dialog: title, description, image URL, layout, public page and address | ✅ done (M4) |
| List fee (Power tokens to subscribe) | locales/app/en.json (`feed_form.fee`); apps/desktop/layer/renderer/src/modules/settings/tabs/lists/modals.tsx | No paid lists | 🔁 intentionally replaced — no crypto or payments |
| Manage feeds in a list: add from subscriptions, remove, owner column | apps/desktop/layer/renderer/src/modules/settings/tabs/lists/modals.tsx | Feed picker with filter and “Add a whole folder” | ✅ done (M4) |
| Delete list (permanent, with warning) | apps/desktop/layer/renderer/src/modules/settings/tabs/lists/index.tsx | Delete list | ✅ done (M4) |

## Settings › Feeds tab

| Folo feature / setting | Where in Folo (file path, relative to repo root) | Lumen equivalent | Status |
|---|---|---|---|
| Subscribed feeds table: name, view, subscribed date, updates/week, followers, subs count, tips, latest entry published, error state. Filter: All / RSSHub. | apps/desktop/layer/renderer/src/modules/settings/tabs/feeds.tsx | Feed manager (Settings › Feeds, ⌘K): name, URL, folder path, view, added, posts per week, latest entry, status; filter (failing, paused, quiet, RSSHub) and sort; no follower counts (single user) | ✅ done (M4) |
| Bulk select → Move to View / Unsubscribe | apps/desktop/layer/renderer/src/modules/settings/tabs/feeds.tsx | Bulk move to folder, change view, refresh interval, refresh, pause/resume, unsubscribe | ✅ done (M4) |
| Claimed feeds section (claim to receive tips) | apps/desktop/layer/renderer/src/modules/settings/tabs/feeds.tsx; apps/desktop/layer/renderer/src/modules/claim | No feed claiming | 🔁 intentionally replaced — no social ownership or tips |
| Followers / tip amount columns | apps/desktop/layer/renderer/src/modules/settings/tabs/feeds.tsx | — | 🔁 intentionally replaced — no tipping; feeds aren't shared between accounts |

## Settings › CLI tab

| Folo feature / setting | Where in Folo (file path, relative to repo root) | Lumen equivalent | Status |
|---|---|---|---|
| Folo CLI status (npx/Node detection, connected/not connected, config path) | apps/desktop/layer/renderer/src/modules/settings/tabs/cli.tsx; apps/desktop/layer/main/src/ipc/services/cli.ts | `lumen status` shows the server, account and unread count | 🔁 intentionally replaced — the CLI reports its own status; no CLI tab |
| Sync desktop login to CLI / clear CLI login | apps/desktop/layer/renderer/src/modules/settings/tabs/cli.tsx; apps/desktop/layer/main/src/lib/cli-session-sync.ts | `lumen login` signs in with email and password and keeps an API token | 🔁 intentionally replaced — the CLI signs in itself |
| Copy "run with npx" command; copy agent prompt (skill file for AI agents) | apps/desktop/layer/renderer/src/modules/settings/tabs/cli.tsx; apps/cli/skill.md | The README's CLI section lists every command | 🔁 intentionally replaced — documented in the README |
| CLI commands: auth, subscriptions, timeline, entry (read / readability), mark read/unread, unread counts, search feeds/lists/trending, collections, lists, OPML import/export. JSON envelope output with table/plain modes. | apps/cli/src/commands/*; apps/cli/skill.md | `lumen` (crates/cli): login/logout, status, feeds, subscribe, unsubscribe, refresh, entries, read (Markdown, --full), mark read/unread/star/later, search, lists, OPML import/export; --json | ✅ done (M7) |

## Settings › About tab

| Folo feature / setting | Where in Folo (file path, relative to repo root) | Lumen equivalent | Status |
|---|---|---|---|
| App and renderer version, commit SHA, copy environment info | apps/desktop/layer/renderer/src/modules/settings/tabs/about.tsx | Settings › About: server and desktop versions, Copy diagnostics | ✅ done (M7) |
| Check for updates | apps/desktop/layer/renderer/src/modules/settings/tabs/about.tsx; apps/desktop/layer/main/src/updater | Lumen › Check for Updates… and Settings › General › Desktop app (GitHub Releases); only in builds with the updater key, not yet exercised end to end | ✅ done (M6) |
| Changelog link, "What's new" notice after upgrade | apps/desktop/layer/renderer/src/modules/settings/tabs/about.tsx; apps/desktop/layer/renderer/src/modules/update-notice | “What's new” toast after an upgrade and a What's new button (GitHub Releases) | ✅ done (M7) |
| App features / tips dialog | apps/desktop/layer/renderer/src/modules/settings/tabs/about.tsx; apps/desktop/layer/renderer/src/modules/app-tip | Settings › About › Tips, and the welcome tour (replayable) | ✅ done (M7) |
| Rate Folo, review prompt | apps/desktop/layer/renderer/src/modules/settings/tabs/about.tsx; apps/desktop/layer/renderer/src/modules/review-prompt | — | 🔁 intentionally replaced — no app-store rating nags |
| Send feedback / open GitHub issue, social media links, ToS, privacy policy, license info | apps/desktop/layer/renderer/src/modules/settings/tabs/about.tsx | Settings › About: source code, report a problem, licence | ✅ done (M7) |

## Settings › Plan tab (paid tiers)

| Folo feature / setting | Where in Folo (file path, relative to repo root) | Lumen equivalent | Status |
|---|---|---|---|
| Plan page: Free / Basic / Plus / Pro, monthly/yearly billing, trials, upgrade, switch plan, manage subscription, restore purchases (Apple / Google Play / Stripe) | apps/desktop/layer/renderer/src/modules/settings/tabs/plan.tsx; apps/desktop/layer/renderer/src/modules/plan; apps/desktop/layer/renderer/src/modules/upgrade | — | 🔁 intentionally replaced — no billing; every feature is unlimited |
| Paid badges on settings ("Basic or higher", "limited for free plan") | apps/desktop/layer/renderer/src/modules/settings/control.tsx; apps/desktop/layer/renderer/src/modules/settings/helper/setting-builder.tsx | — | 🔁 intentionally replaced — no tiers |
| Upgrade prompts (AI summary upgrade, subscription limit warning, OPML import quota, free-trial activation) | locales/app/en.json (`activation.*`, `ai.summary_upgrade_*`, `subscription_limit_warning`, `discover.import.quota_*`) | — | 🔁 intentionally replaced — no quotas |

## Settings › Account tab (profile & security)

| Folo feature / setting | Where in Folo (file path, relative to repo root) | Lumen equivalent | Status |
|---|---|---|---|
| Profile: avatar upload/crop, display name, handle, bio, website, social links (Twitter, GitHub, Instagram, Facebook, YouTube, Discord) | apps/desktop/layer/renderer/src/pages/settings/(settings)/profile.tsx; apps/desktop/layer/renderer/src/modules/profile | Name and email in Settings › Account; no avatar, handle or public profile (only opt-in list pages are public) | 🔁 intentionally replaced — name and email only, no public profile |
| Email: change, verify, approval flow | apps/desktop/layer/renderer/src/pages/settings/(settings)/profile.tsx; locales/settings/en.json (`profile.email.*`) | Settings › Account: change the email (your password is required); no verification email, so no mail server is needed | ✅ done (M6) |
| Password: set, change, reset | locales/settings/en.json (`profile.change_password.*`) | Settings › Account: change the password (signs out other sessions); admins set a new one in Settings › Users; `lumen-server reset-password` for a locked-out admin | ✅ done (M6) |
| Two-factor auth (TOTP setup, QR code, verify) | apps/mobile/src/modules/settings/routes/2FASetting.tsx; locales/settings/en.json (`profile.two_factor.*`) | — | 🔁 intentionally replaced — email and password only (ADR 0009) |
| Link/unlink social login providers | locales/settings/en.json (`profile.link_social.*`); packages/internal/constants/src/auth-providers.ts | — | 🔁 intentionally replaced — email and password only (ADR 0009) |
| Delete account | locales/settings/en.json (`profile.delete_account.*`) | Settings › Account › Delete account (with your password); admins can delete users | ✅ done (M6) |
| Sign out | locales/settings/en.json (`titles.sign_out`) | Settings › Account › Sign out, the palette's “Sign out”, and per-session sign-out in Sessions and API tokens | ✅ done (M6) |

## Settings › Mobile-only settings (not on desktop)

| Folo feature / setting | Where in Folo (file path, relative to repo root) | Lumen equivalent | Status |
|---|---|---|---|
| Color scheme (`colorScheme`: system/light/dark) | apps/mobile/src/atoms/settings/ui.ts; apps/mobile/src/modules/settings/routes/Appearance.tsx | Same as `ui.theme` | ✅ done (M2) |
| Font scale (`fontScale`, default 1) | apps/mobile/src/atoms/settings/ui.ts | Settings › Appearance › Interface size | ✅ done (M7) |
| Use system font scaling (`useSystemFontScaling`, default `true`) | apps/mobile/src/atoms/settings/ui.ts | Follows browser zoom and the system text size | ✅ done (M7) |
| Use different font size for content (`useDifferentFontSizeForContent`, default `false`), content font size (`mobileContentFontSize`, default 16) | apps/mobile/src/atoms/settings/ui.ts | Article text size separate from the interface size | ✅ done (M7) |
| Reader text color (`readerTextColor`: Default / High Contrast / Soft / Warm) | apps/mobile/src/modules/settings/routes/Reading.tsx | Settings › Appearance › Text colour: Default / High contrast / Soft / Warm | ✅ done (M7) |
| Hide header while reading (`autoHideReaderHeader`, default `false`) | apps/mobile/src/modules/settings/routes/Reading.tsx | Settings › Appearance › “Hide the article header while scrolling” | ✅ done (M7) |
| Haptic feedback (`hapticFeedback`, default `true`) | apps/mobile/src/atoms/settings/ui.ts | — | 🔁 intentionally replaced — the iPhone app shows the web UI, which has no haptics |
| Show unread count in view and subscription list (`showUnreadCountViewAndSubscriptionMobile`) | packages/internal/shared/src/settings/defaults.ts | `sidebar.show_unread_counts` covers this | ✅ done (M2) |
| Show unread count on app icon (`showUnreadCountBadgeMobile`) | packages/internal/shared/src/settings/defaults.ts | Desktop app: dock badge with the unread count (the PWA Badging API isn't used) | ✅ done (M6) |
| Onboarding reading preference: Conservative (on click) / Balanced (on scroll) / Radical (on display) | locales/mobile/default/en.json (`onboarding.reading_*`) | Welcome tour step: when I open them / also when I scroll past / as soon as they've been on screen | ✅ done (M7) |
| Pull up to go to the next entry | locales/mobile/default/en.json (`entry.pull_up_to_next_entry`) | “Next entry” button and → at the end of each article | 🔁 intentionally replaced — explicit next-entry controls instead of a pull gesture |
| Save image to album / share image | locales/mobile/default/en.json (`image.*`) | Lightbox: Download (through the proxy, `?download=1` sets `Content-Disposition`), Share (Web Share API, copy fallback), Copy link, Open original | ✅ done (M3) |
| Store update prompt (App Store / Google Play) | locales/mobile/default/en.json (`update.store.*`) | — | 🔁 intentionally replaced — no app-store distribution |
| Discover settings screen (language filter) | apps/mobile/src/screens/(modal)/DiscoverSettingsScreen.tsx | Language filter in Discover, remembered in `ui.discover_language` | ✅ done (M4) |
| Achievement screen (placeholder) | apps/mobile/src/modules/settings/routes/Achievement.tsx | — | 🔁 intentionally replaced — gamification tied to the account/Power system |

---

## Feeds: parsing, fetching & refresh (Folo-Flavored Feed Spec)

| Folo feature / setting | Where in Folo (file path, relative to repo root) | Lumen equivalent | Status |
|---|---|---|---|
| RSS 2.0 / Atom / RDF parsing, preferring `content:encoded` over content over summary | wiki/Folo-Flavored-Feed-Spec.md (Convert from RSS) | `feed-rs` based parser | ✅ done (M1) |
| JSON Feed 1.0 / 1.1 parsing (authors, tags → categories, image → media, attachments, `_extra.links`) | wiki/Folo-Flavored-Feed-Spec.md (Convert from JSON Feed) | JSON Feed parsing | ✅ done (M1) |
| Entry model: guid, title, url, description, content, author, authorUrl, authorAvatar, categories, publishedAt, insertedAt, language | wiki/Folo-Flavored-Feed-Spec.md (EntryModel) | `entries` table with the same fields, incl. `author_url` (Atom/JSON author URI or `mailto:`), `author_avatar` (JSON Feed), `language` (entry or feed) | ✅ done (M1) |
| Media array (photo/video, preview image, width/height, blurhash) | wiki/Folo-Flavored-Feed-Spec.md | `media_json` with width/height for every image (and video preview) plus a blurhash for the first image, computed by the background `probe_media` job (single-flight per URL, memoised) | ✅ done (M1) |
| Attachments / enclosures (url, mime, size, duration incl. `itunes:duration`, title); `itunes:image` as media | wiki/Folo-Flavored-Feed-Spec.md | `attachments_json` with url, mime, size, title and duration (incl. `itunes:duration` in `H:M:S`/`M:S`/seconds); per-item `itunes:image` becomes the first media item; channel `itunes:image` becomes the feed image | ✅ done (M1) |
| Extra links (`extra.links[]` with type and embedded HTML) | wiki/Folo-Flavored-Feed-Spec.md | `extra_links_json` from JSON Feed `_extra.links` (url, type, sanitised `content_html`) | ✅ done (M1) |
| Feed model: url, siteUrl, title, description, image, language, ttl | wiki/Folo-Flavored-Feed-Spec.md (FeedModel) | `feeds` table | ✅ done (M1) |
| Conditional GET (ETag / Last-Modified headers), TTL-aware refresh | wiki/Folo-Flavored-Feed-Spec.md (`etagHeader`, `lastModifiedHeader`, `ttl`) | Conditional requests honouring TTL, `Cache-Control: max-age` and `Retry-After` (seconds or HTTP date) on 429/503 | ✅ done (M1) |
| Feed error tracking (errorMessage, errorAt, "Error since …" in the sidebar) | wiki/Folo-Flavored-Feed-Spec.md; locales/app/en.json (`feed_item.error_since`) | `feeds.last_error`, `error_count`, `last_checked_at`, `GET /api/feeds/health` (✅ M1); `error_since` + sidebar display | ✅ done (M2) |
| Feed migration (`migrateTo`, permanent redirect) | wiki/Folo-Flavored-Feed-Spec.md | Redirects followed manually; if every hop is 301/308 the stored URL is updated and the old one kept in `previous_url` (skipped if the new URL is already subscribed; never for RSSHub routes) | ✅ done (M1) |
| Entry language detection (used by translation) | apps/desktop/layer/main/src/modules/language-detection | `whatlang` detection on ingest | ✅ done (M5) |
| `follow_challenge` element for proving feed ownership | wiki/Folo-Flavored-Feed-Spec.md | Ignored | 🔁 intentionally replaced — no feed claiming |
| Server-side refresh scheduler (Folo cloud fetches feeds) | — (Folo backend) | Adaptive scheduler with global, per-folder (inherited by sub-folders) and per-feed intervals, per-host limits, persistent job queue | ✅ done (M1) |
| Reset feed (re-fetch from scratch, owner only) | apps/desktop/layer/renderer/src/hooks/biz/useFeedActions.tsx (`reset_feed`) | "Re-fetch feed" / "Clear and re-fetch" | ✅ done (M2) |
| Secure image proxy (paid in Folo) | locales/settings/en.json (`plan.features.SECURE_IMAGE_PROXY`) | `GET /api/proxy/image?url=` with an LRU disk cache (`image_cache_mb`, default 256), sandboxed CSP, image-only (sniffed); toggles in `GET/PUT /api/settings/media`. UI rewrites image URLs in M2 | ✅ done (M1) |
| Readability full-text extraction ("Enable Readability" / "Readability" button) | locales/app/en.json (`entry_content.header.readability*`); packages/readability | Server-side readability extraction (cached), with an auto-enable flag per feed or folder | ✅ done (M2) |

## Subscribing & discovery

| Folo feature / setting | Where in Folo (file path, relative to repo root) | Lumen equivalent | Status |
|---|---|---|---|
| Discover page: unified search box (URL, RSSHub route, or keyword), auto-detecting the input type | apps/desktop/layer/renderer/src/modules/discover/UnifiedDiscoverForm.tsx; apps/desktop/layer/renderer/src/pages/(main)/(layer)/(subview)/discover/index.tsx | Add-feed dialog: URL, bare domain, `feed:` and `rsshub://` auto-detected, with autodiscovery; a keyword gets a pointer to Discover (keyword search is split out to M4) | ✅ done (M2) |
| Discover: search feeds by keyword | apps/desktop/layer/renderer/src/modules/discover | Discover: keyword search over the RSSHub catalogue (typing a word in Add feed opens it); sites are found by pasting their address | ✅ done (M4) |
| Keyword search for feeds and lists across Folo's catalogue ("Search for: Feeds / Lists") | apps/desktop/layer/renderer/src/modules/discover/DiscoveryContent.tsx; locales/app/en.json (`discover.target.*`) | RSSHub route catalogue search; shared lists are followed by URL (there's no central catalogue between Lumen servers) | ✅ done (M4) |
| Feed autodiscovery from a site URL | apps/desktop/layer/renderer/src/modules/discover | `POST /api/discover` (HTML `<link>` scan plus common paths) | ✅ done (M1) |
| Follow form fields: View, Category, custom Title, Private follow, Hide from timeline | apps/desktop/layer/renderer/src/modules/discover/FeedForm.tsx; locales/app/en.json (`feed_form.*`) | Subscribe form: view, **folder (tree picker)**, custom title, hide-from-timeline. No private flag. | ✅ done (M2) |
| Feed preview before following (latest entries, description, updates/week, followers) | apps/desktop/layer/renderer/src/modules/discover/DiscoverFeedCard.tsx; apps/desktop/layer/renderer/src/modules/discover/FeedSummary.tsx | Preview of the latest entries plus estimated update frequency | ✅ done (M2) |
| Quick Add / Quick Follow panel (⌘N) | apps/desktop/layer/renderer/src/modules/command/commands/global.tsx; locales/app/en.json (`quick_add.*`) | Quick-add dialog | ✅ done (M2) |
| Discover categories (Popular, ACG, BBS, Blog, Design, Finance, Forecast, Gaming, Government, Journal, Live, Multimedia, New Media, Picture, App Updates, Programming, Reading, Shopping, Social Media, Study, News, Travel, University) | locales/common/en.json (`discover.category.*`); apps/desktop/layer/renderer/src/pages/(main)/(layer)/(subview)/discover/category/[category].tsx | Category chips from the instance's route metadata, with counts | ✅ done (M4) |
| Discover language filter (All / English / Chinese / French) | locales/settings/en.json (`discoverFilters.*`) | Same, plus Japanese and German | ✅ done (M4) |
| Trending feeds | apps/desktop/layer/renderer/src/modules/trending/index.tsx; apps/desktop/layer/renderer/src/modules/discover/TrendingFeedCard.tsx | — | 🔁 intentionally replaced — needs Folo's cloud user base; Lumen offers a curated starter OPML instead |
| Recommendations ("go to Discover" hints, recommended feeds) | apps/desktop/layer/renderer/src/modules/discover/recommendations.tsx; apps/desktop/layer/renderer/src/modules/discover/RecommendationContent.tsx | AI recommendations (M5) and starter packs | ✅ done (M5) |
| **HTML to RSS** transform tool: CSS selectors for item, title (+attr), link (+attr), description (+attr), pubDate (+attr), content, encoding, feed title | apps/desktop/layer/renderer/src/modules/discover/DiscoverTransform.tsx; locales/app/en.json (`discover.transform.*`) | Page to feed: CSS selectors for item, title, link, description, date (each with optional attribute), body and encoding; live preview; applied on every refresh | ✅ done (M4) |
| **Follow User** tool (subscribe to another Folo user's public subscriptions) | apps/desktop/layer/renderer/src/modules/discover/DiscoverUser.tsx | Import another reader's OPML or a public Lumen list | 🔁 intentionally replaced — no user directory |
| **Import OPML** tool in Discover: upload (≤500 KB, .opml/.xml), preview, search, select all / select filtered, step-by-step guides for Feedly, Inoreader and other readers | apps/desktop/layer/renderer/src/modules/discover/DiscoverImport.tsx; apps/desktop/layer/renderer/src/modules/discover/OpmlSelectionModal.tsx; apps/desktop/layer/renderer/src/modules/discover/opml-import.ts | OPML import with preview and per-feed selection, keeping nested folders. No size quota. | ✅ done (M2) |
| Inbox tool in Discover (create/manage inboxes) | apps/desktop/layer/renderer/src/modules/discover/DiscoverInboxList.tsx | Discover › Inboxes: list, manage, create | ✅ done (M4) |
| Add list (subscribe to a list by URL/ID) | locales/app/en.json (`feed_form.add_list`); apps/desktop/layer/renderer/src/modules/discover/ListForm.tsx | Discover › Follow a list: a public Lumen list as one feed (RSS) or import its feeds (OPML via `/api/opml/fetch`) | ✅ done (M4) |
| Onboarding feeds (pre-subscribed samples) | locales/app/en.json (`feed_item.onboarding_feed`) | Welcome tour: pick from 8 starter feeds, or import OPML | ✅ done (M7) |

## RSSHub

| Folo feature / setting | Where in Folo (file path, relative to repo root) | Lumen equivalent | Status |
|---|---|---|---|
| `rsshub://` route subscriptions, route parameter form (required/optional params, defaults, maintainers credit, docs link) | apps/desktop/layer/renderer/src/modules/discover/DiscoverFeedForm.tsx; packages/internal/constants/src/rsshub.ts; locales/app/en.json (`discover.rss_hub_route`, `discover.route_param_required`) | Route form from the catalogue: required/optional parameters, defaults and choices, example, maintainers, docs link, live `rsshub://` preview | ✅ done (M4) |
| Folo's built-in official RSSHub instance (tried first) | locales/settings/en.json (`rsshub.official.*`, `rsshub.description`) | Default public instance, or a bundled RSSHub container in Docker Compose | 🔁 intentionally replaced — no Folo-hosted instance; user picks or self-hosts |
| RSSHub instance page: list of available instances (owner, description, user count/limit, private, in use, error/unavailable) | apps/desktop/layer/renderer/src/pages/(main)/(layer)/(subview)/rsshub/index.tsx; apps/desktop/layer/renderer/src/modules/rsshub | Settings › Feeds: primary instance with access key and an ordered list of fallback instances (there's no public directory of instances to list) | ✅ done (M4) |
| Add your own instance (base URL, optional access key; validation rejects credentials, query or fragment in the URL) | locales/settings/en.json (`rsshub.addModal.*`) | Same validation: no credentials, query or fragment | ✅ done (M4) |
| "Use only this" vs "Use as fallback" instance modes | locales/settings/en.json (`rsshub.table.use_only`, `use_as_fallback`) | No fallbacks = use only the primary; fallbacks are tried in order when it fails | ✅ done (M4) |
| Hosting a shared instance for other users (user limits, paid with Power) | apps/desktop/layer/renderer/src/modules/rsshub | — | 🔁 intentionally replaced — no multi-user marketplace |
| RSSHub subscription quota (30 / 200 / 500 / 5K by plan) | locales/settings/en.json (`plan.features.MAX_RSSHUB_SUBSCRIPTIONS`) | Unlimited | 🔁 intentionally replaced — no quotas |
| "Powered by RSSHub" note on feeds | locales/common/en.json (`feed.powered_by_rsshub`) | “Powered by RSSHub” in the feed dialog and “via RSSHub” in the reader | ✅ done (M4) |

## Subscription sidebar & organisation

| Folo feature / setting | Where in Folo (file path, relative to repo root) | Lumen equivalent | Status |
|---|---|---|---|
| Subscription column with view tabs at the top (All + one tab per view), switchable by click, Tab/Shift+Tab, or swipe | apps/desktop/layer/renderer/src/modules/subscription-column/index.tsx; apps/desktop/layer/renderer/src/modules/subscription-column/SubscriptionTabButton.tsx | Sidebar with view switcher above the folder tree | ✅ done (M2) |
| Categories (flat, one level) with expand/collapse (Z) | apps/desktop/layer/renderer/src/modules/subscription-column/FeedCategory.tsx | **Nested folders of any depth**, expand/collapse, remembered state; one button next to “New folder” opens every folder and closes them all on the next press (Shift+E / Shift+C) | 🔁 intentionally replaced — nested folders instead of flat categories (see additions) |
| New category / Move to category / Move to new category | apps/desktop/layer/renderer/src/hooks/biz/useFeedActions.tsx; locales/app/en.json (`sidebar.feed_column.context_menu.*`) | New folder, move to folder (tree picker), drag-and-drop between levels | ✅ done (M2) |
| Rename category | apps/desktop/layer/renderer/src/modules/subscription-column/RenameCategoryForm.tsx | Rename folder | ✅ done (M2) |
| Ungroup category (feeds go back to their default grouping) | apps/desktop/layer/renderer/src/modules/subscription-column/CategoryRemoveDialogContent.tsx | Delete folder → move children to the parent folder | ✅ done (M2) |
| Unsubscribe all in category (with count confirmation) | apps/desktop/layer/renderer/src/modules/subscription-column/CategoryUnsubscribeDialogContent.tsx | Unsubscribe the folder recursively (confirm with count) | ✅ done (M2) |
| Feed context menu: Mark as read, Edit (E), Unfollow (⌘⌫), Add to list, Move to category, Switch to another view, Claim, Open feed in browser (O), Open site in browser (⌘O), Copy feed ID (⌘⇧C) | apps/desktop/layer/renderer/src/hooks/biz/useFeedActions.tsx | Context menu: mark read, refresh, re-fetch, edit (E), rename, move to…, open website / feed, copy feed URL / ID, unsubscribe (with undo); view switching in the edit dialog. "Add to list" is split out to M4 | ✅ done (M2) |
| Feed context menu: Add to list | apps/desktop/layer/renderer/src/modules/command/commands/list.tsx | "Add to list…" in the feed context menu | ✅ done (M4) |
| Multi-select feeds (unfollow selected, move selected) | locales/app/en.json (`sidebar.feed_actions.unfollow_feed_many*`) | Multi-select with Shift/Cmd-click | ✅ done (M2) |
| Undo unsubscribe (⌘Z) | apps/desktop/layer/renderer/src/hooks/biz/useSubscriptionActions.tsx | Undo toast | ✅ done (M2) |
| Switch subscription to another view | locales/app/en.json (`sidebar.feed_column.context_menu.change_to_other_view`) | Change a feed's view (also per folder: the folder's default view) | ✅ done (M2) |
| Hide from timeline (per subscription) | locales/app/en.json (`feed_form.hide_from_timeline*`) | `subscriptions.hide_from_timeline`, inheritable from the folder | ✅ done (M2) |
| Custom feed title | locales/app/en.json (`feed_form.title_description`) | `subscriptions.custom_title` | ✅ done (M2) |
| Unread count per feed and category | apps/desktop/layer/renderer/src/modules/subscription-column/UnreadNumber.tsx | Per-feed counts plus folder roll-up counts | ✅ done (M2) |
| Sort subscriptions (alphabetical / unread count, asc/desc) | apps/desktop/layer/renderer/src/modules/subscription-column/sort-by | Same, plus manual drag order | ✅ done (M2) |
| Starred / collections entry point in the sidebar | locales/app/en.json (`words.starred`) | Smart entries: Starred, Read later, All unread | ✅ done (M2) |
| Lists and inboxes shown in the sidebar | apps/desktop/layer/renderer/src/modules/subscription-column/subscription-list | Settings › Collections: sections for Lists, Inboxes and Smart folders (open, edit, copy, delete); also in the command palette | 🔁 intentionally replaced — the owner moved lists, inboxes and smart folders out of the sidebar to keep it to subscriptions (2026-11-26) |
| Feed badges: Boost, Claimed, private, onboarding feed | locales/app/en.json (`feed_item.*`) | — | 🔁 intentionally replaced — social/paid badges not applicable |
| Copy list URL / copy list ID / copy inbox email address | apps/desktop/layer/renderer/src/hooks/biz/useFeedActions.tsx | Copy list ID, copy public link, copy inbox webhook address | ✅ done (M4) |

## Views

| Folo feature / setting | Where in Folo (file path, relative to repo root) | Lumen equivalent | Status |
|---|---|---|---|
| **All** view (every subscription; dedicated AI-enhanced layout) | packages/internal/constants/src/tabs.tsx (`viewAll`); apps/desktop/layer/renderer/src/modules/app-layout/ai-enhanced-timeline/AIEnhancedTimelineLayout.tsx | "All" view | ✅ done (M2) |
| **Articles** view (list with thumbnail, title, description; translation of title and description) | packages/internal/constants/src/tabs.tsx; apps/desktop/layer/renderer/src/modules/entry-column/Items/article-item.tsx | Articles view | ✅ done (M2) |
| **Social Media** view (wide mode, full post content, author avatar, media grid, expand long posts) | apps/desktop/layer/renderer/src/modules/entry-column/Items/social-media-item.tsx | Social view: flowing post cards with avatar (author, else feed logo), full sanitised HTML body (`include_content`), media grid, “Show more” for long posts, inline link handling | ✅ done (M3) |
| **Pictures** view (grid/masonry, image-only toggle, gallery) | apps/desktop/layer/renderer/src/modules/entry-column/Items/picture-item.tsx; apps/desktop/layer/renderer/src/modules/entry-column/Items/picture-masonry.tsx | Pictures view: virtualised masonry (from probed sizes) or square grid, blurhash placeholders, image-only toggle, multi-image badge; click opens the lightbox over the whole stream | ✅ done (M3) |
| **Videos** view (grid of thumbnails, hover preview, inline player, duration) | apps/desktop/layer/renderer/src/modules/entry-column/Items/video-item.tsx | Videos view: virtualised 16:9 grid with duration badge, muted hover preview (direct files), click plays in the lightbox (YouTube via youtube-nocookie, Vimeo with `dnt=1`, Bilibili, or direct files). YouTube Shorts are hidden unless the Shorts button is on (saved) | ✅ done (M3) |
| **Audio** view (podcast list, play button, duration) | apps/desktop/layer/renderer/src/modules/entry-column/Items/audio-item.tsx | Audio view: episode rows with cover + play/pause, duration, progress / “x left”, “Played” state | ✅ done (M3) |
| **Notifications** view (compact list for alerts) | apps/desktop/layer/renderer/src/modules/entry-column/Items/notification-item.tsx | Notifications view: compact one-line rows with the feed icon and time | ✅ done (M3) |
| Per-view reader layouts (Article, Social, Pictures, Videos, Media) | apps/desktop/layer/renderer/src/modules/entry-content/components/layouts/* | Reader layouts by the feed's view: article; social (author header, media grid for images not in the body); pictures (hero gallery); videos (inline player); podcasts (episode card, show notes / transcript tabs) | ✅ done (M3) |
| Per-view translation fields (title/description vs content) | packages/internal/constants/src/tabs.tsx (`translation`) | Same per-view rule | ✅ done (M5) |
| Media gallery item for multi-image posts | apps/desktop/layer/renderer/src/modules/entry-column/Items/media-gallery.tsx | Media grid: 1–4 tiles (+N), opens the lightbox at the clicked image | ✅ done (M3) |

## Timeline / entry list

| Folo feature / setting | Where in Folo (file path, relative to repo root) | Lumen equivalent | Status |
|---|---|---|---|
| Timeline routes: by view, by feed, by folder, by list, by inbox (`view-`, `folder-`, `list-`, `inbox-` prefixes) | apps/desktop/layer/renderer/src/constants (ROUTE_* constants); apps/desktop/layer/renderer/src/pages/(main)/(layer)/timeline/* | History-API routes `/{view}`, `/{view}/feed/:id`, `/{view}/folder/:id` (recursive), `/starred`, `/later`, `/history`, `/everything`, each with an optional `/search/:q` (a search of that list) and `/entry/:id`. List, inbox and smart-folder routes are split out to M4 | ✅ done (M2) |
| Timeline routes for lists, inboxes and smart folders | apps/desktop/layer/renderer/src/router.tsx | `/list/:id`, `/inbox/:id`, `/smart/:id` | ✅ done (M4) |
| Infinite scroll with pagination, skeletons, scroll reset on refresh | apps/desktop/layer/renderer/src/modules/entry-column/list.tsx; apps/desktop/layer/renderer/src/modules/entry-column/next-page.ts | Virtualised infinite list | ✅ done (M2) |
| Header: Refresh / Refetch (R), unread-only toggle (U), sort newest / oldest-unread first | apps/desktop/layer/renderer/src/modules/entry-column/layouts/EntryListHeader.tsx | List header controls | ✅ done (M2) |
| Mark all as read button (⇧⌘A) with confirmation, auto-confirm countdown, and Undo (⌘Z) | apps/desktop/layer/renderer/src/modules/entry-column/components/mark-all-button.tsx | Mark-all-read (folder-recursive) with undo | ✅ done (M2) |
| Mark above as read / mark below as read | apps/desktop/layer/renderer/src/modules/command/commands/id.ts (`entry:read-above`, `entry:read-below`) | Same | ✅ done (M2) |
| Group by date separators | packages/internal/shared/src/settings/defaults.ts (`groupByDate`) | Date headers | ✅ done (M2) |
| Zero unread / empty / offline states | locales/app/en.json (`entry_list.*`) | Empty states | ✅ done (M2) |
| Open entry with Enter / L / →, close with Backspace / Esc / H / ← | apps/desktop/layer/renderer/src/modules/entry-column/EntryColumnShortcutHandler.tsx | Same bindings | ✅ done (M2) |
| Entry peek / preview modal (open entry without leaving the list) | locales/app/en.json (`peek_modal.*`) | Quick look (`entry.peek`, P, or opening an entry in a wide list): the reader in a window over the list; j/k/←/→ move between entries, Esc closes | ✅ done (M3) |
| Star icon and read state on items; dim read | apps/desktop/layer/renderer/src/modules/entry-column/star-icon.tsx | Same | ✅ done (M2) |
| Spotlight highlighting in titles and descriptions | apps/desktop/layer/renderer/src/modules/entry-column/translation.tsx; apps/desktop/layer/renderer/src/modules/spotlight/HighlightedText.tsx | Highlight rules applied in the list | ✅ done (M4) |
| Bilingual translation rendering in the list | apps/desktop/layer/renderer/src/modules/entry-column/translation.tsx | Same | ✅ done (M5) |
| AI timeline: reorder the timeline by importance | locales/app/en.json (`entry_list_header.ai_timeline*`) | "Sort by AI relevance" | ✅ done (M5) |
| Summarize timeline (opens an AI chat with a timeline summary) | locales/app/en.json (`entry_list_header.timeline_summary`) | "Summarize this folder/timeline" | ✅ done (M5) |
| Delete entry (inbox entries only) | apps/desktop/layer/renderer/src/modules/command/commands/entry.tsx (`entry:delete`) | Delete entry (inbox entries; feed entries would return, hide them with a rule) | ✅ done (M4) |

## Reader (entry content)

| Folo feature / setting | Where in Folo (file path, relative to repo root) | Lumen equivalent | Status |
|---|---|---|---|
| Entry header: title, feed, author, date, breadcrumb (open entries from this feed / this view) | apps/desktop/layer/renderer/src/modules/entry-content/components/entry-header/EntryHeader.tsx; locales/app/en.json (`entry_content.breadcrumb.*`) | Reader header with breadcrumb to the feed and folder path | ✅ done (M2) |
| Sanitised HTML rendering with optional inline styles | apps/desktop/layer/renderer/src/modules/renderer | Server-side sanitising (ammonia) plus client rendering | ✅ done (M2) |
| Code block syntax highlighting (Shiki, themes, language guessing) | apps/desktop/layer/renderer/src/modules/renderer; apps/desktop/layer/renderer/src/modules/settings/tabs/appearance.tsx | Code colouring in the reader (Settings › Appearance › Colour code blocks) | ✅ done (M7) |
| Table of contents sidebar with "Back to top" | apps/desktop/layer/renderer/src/modules/entry-content/components/entry-content/accessories/ContainerToc.tsx | “Contents” box for articles with three or more headings | ✅ done (M7) |
| Reader toolbar (customisable): Toggle read (M), Star (S), Readability, View source content, Share (⌘⌥S), Open in browser (B), Toggle AI translation, Image gallery, Copy link (⇧⌘C), Copy title (⇧⌘B), TTS (⇧⌘V), Export as PDF, Delete, plus integrations | apps/desktop/layer/renderer/src/modules/command/commands/id.ts; apps/desktop/layer/renderer/src/modules/entry-content/actions/header-actions.tsx; apps/desktop/layer/renderer/src/modules/entry-content/actions/more-actions.tsx | Reader toolbar: star, read later, toggle read, full text, view website inline, previous/next, copy link, share, open in browser. AI translation (M5) and toolbar customisation (M7) are split out | ✅ done (M2) |
| Reader toolbar: AI translation toggle | apps/desktop/layer/renderer/src/modules/command/commands/entry.tsx | Translation toggle in the reader toolbar | ✅ done (M5) |
| Reader toolbar customisation (reorder, hide) | apps/desktop/layer/renderer/src/modules/customize-toolbar | Show or hide reader toolbar buttons | ✅ done (M7) |
| Readability (fetch the original page and extract the full text), with a notice and error fallback | apps/desktop/layer/renderer/src/modules/entry-content/components/entry-content/ReadabilityNotice.tsx; packages/readability | Full-text extraction (server, cached) | ✅ done (M2) |
| View source content (show the original site in an embedded webview, with an "embedding blocked" notice) | apps/desktop/layer/renderer/src/modules/entry-content/components/SourceContentView.tsx | Website view in the reader (W) in a sandboxed iframe, with a note and “Open in browser” for sites that refuse embedding (built in M2) | ✅ done (M3) |
| Image gallery (browse every image in the article) | apps/desktop/layer/renderer/src/modules/entry-content/components/ImageGalleryContent.tsx; apps/desktop/layer/renderer/src/modules/entry-content/actions/picture-gallery.tsx | Image gallery (`entry.gallery`, I, reader toolbar, or click any article image): every image in the body plus media items, in the lightbox | ✅ done (M3) |
| Media preview modal (next/previous, open original, low-quality fallback, retry) | locales/app/en.json (`media.*`) | Lightbox: ←/→ and swipe, counter, caption, open entry, open original, download, share; shows the low-quality preview / blurhash first and falls back to it with Retry if the full image fails. Images open fitted to the screen and zoom up to ×8 (buttons, wheel, trackpad or touch pinch, double-click, + / − / 0) with drag to pan | ✅ done (M3) |
| Export as PDF / print (with source header) | apps/desktop/layer/renderer/src/modules/entry-content/components/EntryPrintHeader.tsx | Print or save as PDF (⌘P) with a print stylesheet that shows only the article | ✅ done (M7) |
| Text selection toolbar: Copy, Ask AI, Share, Share Poster | apps/desktop/layer/renderer/src/modules/entry-content/components/selection/TextSelectionToolbar.tsx | Selection toolbar: Copy, Ask AI, Save to… (integrations get the selection), Share (a link to the passage). Highlights/annotations are split out below | ✅ done (M5) |
| Highlights and annotations on selected text | — (split from the selection toolbar row) | Highlight a passage from the selection bar (five colours), add a note, list an entry's highlights below the article; passages are found again by their text and a little context | ✅ done (M5) |
| Share poster (generate an image card of a quote, toggle light/dark, copy, share to X) | apps/desktop/layer/renderer/src/modules/entry-content/components/selection/SharePosterModal.tsx | Select text › Quote card: a PNG of the quote with its source, in the light or dark theme | ✅ done (M7) |
| Share entry (copy link, system share, social networks) | locales/app/en.json (`share.*`) | Copy link and Web Share / OS share sheet (which offers the social apps) | ✅ done (M4) |
| Attachments list (enclosures) | apps/desktop/layer/renderer/src/modules/entry-content/components/EntryAttachments.tsx | Attachments section in the reader: name, type, size, duration; play audio in the player, play video in the lightbox, download | ✅ done (M3) |
| Audio/video transcript tab with jump-to-time | locales/app/en.json (`entry_content.transcript.*`) | Transcript tab from `<podcast:transcript>` (WebVTT, SRT, Podcasting 2.0 JSON, HTML/text), fetched and cached server-side (`GET /api/entries/{id}/transcript`); by default only the line being spoken, synced to playback (seeking moves it at once, the change animates unless motion is reduced); the full view lists every line, highlights and follows the current one, and plays from a clicked line. Speech-to-text transcripts are split out below | ✅ done (M3) |
| Transcripts for episodes without one (speech-to-text) | — (split from the transcript row) | "Transcribe with AI" on episodes without a transcript: the audio (up to 25 MB) goes to an OpenAI-compatible `/audio/transcriptions` endpoint (a transcription model per task); the result becomes the episode's transcript | ✅ done (M5) |
| Recent readers / read history avatars on the entry | apps/desktop/layer/renderer/src/modules/entry-content/components/entry-read-history | — | 🔁 intentionally replaced — no other users |
| AI summary block at the top of the entry | apps/desktop/layer/renderer/src/modules/entry-content/components/AISummary.tsx | AI summary card | ✅ done (M5) |
| Smart AI sidebar in the reader ("Ask AI anything", "Get insights about this article") | locales/ai/en.json (`chat.smart_sidebar.*`) | Contextual chat panel | ✅ done (M5) |
| Next/previous entry (L/→, H/←), scroll (J/K, ↑/↓), "keep pressing to jump to next" at the bottom, "already at first/last" toasts | apps/desktop/layer/renderer/src/modules/entry-content/components/entry-content/EntryScrollingAndNavigationHandler.tsx | Same navigation | ✅ done (M2) |
| External link warning with "trust this domain" | apps/desktop/layer/renderer/src/modules/entry-content/components/WarnGoToExternalLink.tsx | Optional warning with “Always trust” | ✅ done (M7) |
| Entry timeline sidebar (mini list beside the reader in wide layouts) | apps/desktop/layer/renderer/src/modules/entry-content/components/EntryTimelineSidebar.tsx | Wide mode with quick look | 🔁 intentionally replaced — wide mode and quick look cover it |
| Apply action results in the reader (auto readability / source content / translation from rules) | apps/desktop/layer/renderer/src/modules/entry-content/components/ApplyEntryActions.tsx | Rule-set open mode (full text / website) applied once when the entry opens | ✅ done (M4) |
| Placeholder screen with AI prompts when no entry is selected (summarize timeline, sort by importance, suggest feeds, personalise AI) | locales/app/en.json (`entry_content.placeholder.*`) | Empty-reader screen with quick actions | ✅ done (M5) |

## Media: audio player, video, TTS

| Folo feature / setting | Where in Folo (file path, relative to repo root) | Lumen equivalent | Status |
|---|---|---|---|
| Corner (mini) audio player: play/pause (Space), ±10 s, progress, volume, mute, download, open entry, close, full screen | apps/desktop/layer/renderer/src/modules/player/corner-player.tsx; locales/app/en.json (`player.*`) | Corner player: play/pause (Space), −10 s / +30 s (Shift+←/→), seek bar, volume, mute, speed (0.75–2×), download, open episode, close, full-screen player with artwork and transcript | ✅ done (M3) |
| Playback position memory, background playback | apps/desktop/layer/renderer/src/modules/player | Positions saved server-side (`PUT /api/entries/{id}/playback`, every 15 s, on pause, on close and on page hide) and resumed on any device; one app-wide audio element keeps playing while you browse; OS media keys via the Media Session API | ✅ done (M3) |
| Media Session / OS media keys | apps/mobile (native player) | Media Session API: OS media keys, lock-screen and headset controls with artwork | ✅ done (M7) |
| Inline video player and video previews (autoplay setting) | apps/desktop/layer/renderer/src/modules/entry-column/Items/video-item.tsx | Video players in the lightbox and the reader (`autoplay_video` respected), muted hover previews in the Videos grid | ✅ done (M3) |
| TTS for entries (play entry as audio with the selected voice; ⇧⌘V) | apps/desktop/layer/renderer/src/modules/player/entry-tts.ts; apps/desktop/layer/renderer/src/modules/player/tts-service.ts | TTS via local Piper or a remote provider, played in the mini player | ✅ done (M5) |
| TTS quota (paid) | locales/settings/en.json (`plan.features.MAX_AI_TEXT_TO_SPEECH_PER_DAY`) | Unlimited | 🔁 intentionally replaced — no quotas |
| Native context menu on media: save image/video (as), copy image/address, open in browser, save to Eagle | locales/native/en.json (`contextMenu.*`) | The web view's own menu, the lightbox's Download button and Lumen's entry menu | 🔁 intentionally replaced — no custom media context menu |

## AI features

| Folo feature / setting | Where in Folo (file path, relative to repo root) | Lumen equivalent | Status |
|---|---|---|---|
| AI entry summary (automatic or on demand; output language; cached per language and content version) | apps/desktop/layer/renderer/src/modules/entry-content/components/AISummary.tsx | `POST /api/entries/:id/summary`, cached | ✅ done (M5) |
| AI translation (title, description, content; bilingual or translation-only; per-view fields) | apps/desktop/layer/renderer/src/modules/entry-column/translation.tsx; apps/desktop/layer/renderer/src/modules/entry-content/atoms.tsx | Translation service with cache | ✅ done (M5) |
| AI chat panel (floating or fixed), ⌘I toggle, full-page AI route | apps/desktop/layer/renderer/src/modules/ai-chat; apps/desktop/layer/renderer/src/modules/app-layout/ai/AIChatFloatingPanel.tsx; apps/desktop/layer/renderer/src/modules/app-layout/ai/AIChatFixedPanel.tsx; apps/desktop/layer/renderer/src/pages/(main)/(layer)/(ai)/ai/index.tsx | Chat panel plus a full-page chat | ✅ done (M5) |
| Chat context chips: current entry, view, filter, files; "Unread only" context | locales/ai/en.json (`chat.context.*`, `chat.block_label.*`) | Context chips | ✅ done (M5) |
| @-mentions in the chat editor: entries, feeds, categories, views, dates (relative ranges like today, last 7 days, this month; weekdays) | apps/desktop/layer/renderer/src/modules/ai-chat/editor/plugins/mention; locales/ai/en.json (`mentions.*`) | @-mentions for entries, feeds, **folders**, views, date ranges | ✅ done (M5) |
| /-shortcut typeahead in the chat editor | apps/desktop/layer/renderer/src/modules/ai-chat/editor/plugins/shortcut | Slash commands for AI shortcuts | ✅ done (M5) |
| File attachments in chat (images, PDFs, text; size limits; drag and drop) | apps/desktop/layer/renderer/src/modules/ai-chat/editor/plugins/file-upload; locales/ai/en.json (`chat.file.*`) | Attachments (model permitting) | ✅ done (M5) |
| Tool calling with a reasoning / chain-of-thought display (calling tool X, arguments, result) | apps/desktop/layer/renderer/src/modules/ai-chat/components/displays/AIChainOfThought.tsx; apps/desktop/layer/renderer/src/modules/ai-chat/components/displays/AIReasoningPart.tsx | Lumen tools (search entries, read entry, list feeds, subscribe, mark read, …) plus MCP tools, with a tool-call display | ✅ done (M5) |
| Generated flow charts (Mermaid-like) with full-screen preview | locales/ai/en.json (`chat.flow_chart.*`) | No diagram rendering: the chat doesn't ask for diagrams, and any a model writes anyway show as a code block | 🔁 intentionally replaced — no diagram rendering in chat (decided 2026-11-25, to keep a ~2.5 MB JavaScript library out of the app) |
| Chat history (recent chats, unread, delete, auto or manual title generation), task-session tab | apps/desktop/layer/renderer/src/modules/ai-chat-session; locales/ai/en.json (`chat.history.*`, `common.generate_title`) | Chat sessions stored server-side | ✅ done (M5) |
| Edit message / copy message / stop generating / retry interrupted session | locales/ai/en.json (`chat.message.*`, `session.interrupted.*`) | Same | ✅ done (M5) |
| Share chat | apps/desktop/layer/renderer/src/modules/ai-chat/components/displays/share.tsx | Export chat as Markdown | ✅ done (M5) |
| AI shortcuts in the entry and list context menus | locales/ai/en.json (`shortcuts.context_menu.*`) | Same | ✅ done (M5) |
| AI scheduled tasks with task reports (unread report badge) | apps/desktop/layer/renderer/src/modules/ai-task; locales/ai/en.json (`chat.task_reports.*`) | Scheduled AI jobs | ✅ done (M5) |
| AI timeline ranking and timeline summary | locales/app/en.json (`entry_list_header.ai_timeline`, `timeline_summary`) | Same | ✅ done (M5) |
| AI onboarding ("Vibe reading"): describe interests in chat, get recommended feeds, select and subscribe, reroll suggestions | apps/desktop/layer/renderer/src/modules/ai-onboarding; locales/app/en.json (`new_user_guide.*`) | AI-assisted starter: recommends from the RSSHub catalogue and curated OPMLs | ✅ done (M5) |
| MCP client (connect external MCP servers for chat tools) | apps/desktop/layer/renderer/src/modules/settings/tabs/ai/mcp | MCP client | ✅ done (M5) |
| Bring-your-own-key providers | apps/desktop/layer/renderer/src/modules/settings/tabs/ai/byok | Provider config (the only mode) | ✅ done (M5) |
| AI quotas: summaries/day, translations/day, chats/day/month, credits, tasks | locales/settings/en.json (`plan.features.MAX_AI_*`, `AI_CREDIT`) | Unlimited (limited only by the user's own provider) | 🔁 intentionally replaced — no quotas |
| AI Assistant floating indicator button | apps/desktop/layer/renderer/src/modules/app-layout/ai/AISplineButton.tsx | Optional launcher button (no 3D model) | ✅ done (M5) |

## Actions (automation rules)

Folo calls a rule an "action". Each rule has a name, an enabled flag, a condition and a result. The condition groups are ORed, and the items inside a group are ANDed. Users manage rules on the Actions page.

| Folo feature / setting | Where in Folo (file path, relative to repo root) | Lumen equivalent | Status |
|---|---|---|---|
| Rules list: create ("New Rule"), name, enable/disable, delete (confirm), unsaved-changes guard, save | apps/desktop/layer/renderer/src/modules/action/action-setting.tsx; apps/desktop/layer/renderer/src/modules/action/rule-card.tsx | Rules editor (bolt button or ⌘K › Rules…): list, New rule, name, on/off, delete with confirm, unsaved-changes guard, Save | ✅ done (M4) |
| Rule summary ("n actions enabled") | apps/desktop/layer/renderer/src/modules/action/rule-summary.ts | Summary line per rule | ✅ done (M4) |
| Conflict detection when rules changed on another device (Load latest / Save mine anyway) | locales/settings/en.json (`actions.conflict.*`) | `updated_at` version on every save; a stale save gets 409 and the editor offers “Load the latest” / “Save mine anyway” | ✅ done (M4) |
| Import/export rules (JSON file, clipboard), share, validation messages | locales/settings/en.json (`actions.share.*`, `actions.import_result.*`) | Import a JSON file, Paste from the clipboard, Export all (`/api/rules/export`), Copy one rule as JSON; every rule is validated before anything is saved | ✅ done (M4) |
| Rule scope: All feeds, or "When feeds match…" with conditions (Or groups of And items) | apps/desktop/layer/renderer/src/modules/action/when-section.tsx | All subscriptions or a folder subtree, plus OR-of-AND condition groups | ✅ done (M4) |
| **Condition field: Status** (Read / Collected = starred). Operators: equal. | packages/internal/store/src/modules/action/constant.ts | `status`: unread, read, starred, not starred | ✅ done (M4) |
| **Condition field: Subscription View**. Operators: equal, not equal. | packages/internal/store/src/modules/action/constant.ts | `view` field | ✅ done (M4) |
| **Condition field: Feed Title** (text) | packages/internal/store/src/modules/action/constant.ts | `feed_title` | ✅ done (M4) |
| **Condition field: Feed Category** (text) | packages/internal/store/src/modules/action/constant.ts | `folder` (matches any ancestor folder) | ✅ done (M4) |
| **Condition field: Site URL** (text) | packages/internal/store/src/modules/action/constant.ts | `site_url` | ✅ done (M4) |
| **Condition field: Feed URL** (text) | packages/internal/store/src/modules/action/constant.ts | `feed_url` | ✅ done (M4) |
| **Condition field: Entry Title** (text) | packages/internal/store/src/modules/action/constant.ts | `entry_title` | ✅ done (M4) |
| **Condition field: Entry Content** (text) | packages/internal/store/src/modules/action/constant.ts | `entry_content` | ✅ done (M4) |
| **Condition field: Entry URL** (text) | packages/internal/store/src/modules/action/constant.ts | `entry_url` | ✅ done (M4) |
| **Condition field: Entry Author** (text) | packages/internal/store/src/modules/action/constant.ts | `entry_author` | ✅ done (M4) |
| **Condition field: Entry Media Length** (number: count of media items) | packages/internal/store/src/modules/action/constant.ts | `media_count` | ✅ done (M4) |
| **Condition field: Entry Video Length** (number: attachment duration) | packages/internal/store/src/modules/action/constant.ts (`entry_attachments_duration`) | `attachment_duration_secs` | ✅ done (M4) |
| **Operator: Contains / Does not contain** (text) | packages/internal/store/src/modules/action/constant.ts (`contains`, `not_contains`) | Same | ✅ done (M4) |
| **Operator: Is equal to / Is not equal to** (text, number, view; equal also for status) | packages/internal/store/src/modules/action/constant.ts (`eq`, `not_eq`) | Same | ✅ done (M4) |
| **Operator: Is greater than / Is less than** (number) | packages/internal/store/src/modules/action/constant.ts (`gt`, `lt`) | Same | ✅ done (M4) |
| **Operator: Matches regex** (validated; invalid regex blocks saving) | packages/internal/store/src/modules/action/constant.ts (`regex`); locales/settings/en.json (`actions.save_invalid_regex`) | Rust `regex` (validated on save) | ✅ done (M4) |
| **Operation: Generate summary using AI** | packages/internal/store/src/modules/action/constant.ts (`summary`); wiki/Actions.md | Auto-summary action | ✅ done (M5) |
| **Operation: Translate** into a chosen language (en, ja, zh-CN, zh-TW) | packages/internal/store/src/modules/action/constant.ts (`translation`, `translationOptions`) | Auto-translate to any language | ✅ done (M5) |
| **Operation: Enable Readability** | packages/internal/store/src/modules/action/constant.ts (`readability`) | Fetch full text at arrival; the reader opens it in full-text mode | ✅ done (M4) |
| **Operation: View Source Content** | packages/internal/store/src/modules/action/constant.ts (`sourceContent`) | The reader opens the website view for that entry | ✅ done (M4) |
| **Operation: Notification of New Entry** (links to Notifications settings) | packages/internal/store/src/modules/action/constant.ts (`newEntryNotification`) | In-app notification (stored, SSE toast) and a system notification when Lumen is in the background; ntfy/Gotify/Telegram/Web Push channels are separate rows | ✅ done (M4) |
| **Operation: Silence** (mark as read automatically) | packages/internal/store/src/modules/action/constant.ts (`silence`) | Auto mark read | ✅ done (M4) |
| **Operation: Block** (hide from the timeline) | packages/internal/store/src/modules/action/constant.ts (`block`) | Hidden (kept, searchable, never shown in lists or counted as new) | ✅ done (M4) |
| **Operation: Star** | packages/internal/store/src/modules/action/constant.ts (`star`) | Auto star | ✅ done (M4) |
| **Operation: Rewrite Rules** (from → to replacements in title, description and body) | packages/internal/store/src/modules/action/constant.ts (`rewriteRules`); apps/desktop/layer/renderer/src/modules/action/then-section.tsx | Literal (case-insensitive) or regex replacements in title, body or both, applied before the entry is stored | ✅ done (M4) |
| **Operation: Webhooks** (POST JSON payload `{entry, feed, view}` to URLs) | packages/internal/store/src/modules/action/constant.ts (`webhooks`); wiki/Actions.md (WebhookPayload) | POST `{entry, feed, view}` JSON to each URL from the job queue, with retries | ✅ done (M4) |
| Rules apply server-side to new entries (and client-side to display effects) | locales/settings/en.json (`actions.info`) | At ingest (feeds and inboxes), when starring, and “Run on existing” (latest 5,000 entries); “Test on recent entries” previews matches | ✅ done (M4) |
| Action count quota (1 / 5 / 10 / 100 by plan) | locales/settings/en.json (`plan.features.MAX_ACTIONS`) | Unlimited | 🔁 intentionally replaced — no quotas |
| Mobile rule editors (edit rule, condition, rewrite rules, webhooks) | apps/mobile/src/modules/settings/routes/EditRule.tsx; apps/mobile/src/modules/settings/routes/EditCondition.tsx; apps/mobile/src/modules/settings/routes/EditRewriteRules.tsx; apps/mobile/src/modules/settings/routes/EditWebhooks.tsx | The rules editor stacks into one column on phones | ✅ done (M4) |

## Inbox

| Folo feature / setting | Where in Folo (file path, relative to repo root) | Lumen equivalent | Status |
|---|---|---|---|
| Create inbox: handle (3–32 chars: lowercase letters, digits, `-`, `_`) and title | apps/desktop/layer/renderer/src/modules/discover/InboxForm.tsx; locales/app/en.json (`discover.inbox.*`) | Inbox dialog: handle (validated), title, layout | ✅ done (M4) |
| Inbox email address (`handle@…` on Folo's mail domain), receives newsletters as entries | locales/app/en.json (`discover.inbox.email`); wiki/Folo-Flavored-Feed-Spec.md (Convert from Email) | IMAP polling or SMTP receiver on the self-hosted server (see additions) | 🔁 intentionally replaced — no Folo mail domain; Lumen uses the user's own IMAP mailbox or SMTP ingest |
| Inbox webhook: POST to the inbox endpoint with secret and handle headers; payload with guid, publishedAt, title, url, content, author, media, categories, attachments, extra links, authorUrl, authorAvatar | wiki/Inbox.md | `POST /api/inboxes/{handle}/webhook` with `X-Lumen-Secret` (or Bearer), one item or up to 100, guid/title/url/content/author/publishedAt/media; sanitised; rules applied | ✅ done (M4) |
| Copy secret, edit inbox, destroy inbox (permanent) | locales/app/en.json (`discover.inbox_*`) | Copy / show / rotate secret, edit title and layout, delete with warning | ✅ done (M4) |
| Inbox in the sidebar, "Copy email address", delete inbox entries | apps/desktop/layer/renderer/src/hooks/biz/useFeedActions.tsx | Inboxes section in the sidebar, Copy webhook address, Delete entry; the email address comes with the IMAP inbox (Lumen addition) | ✅ done (M4) |
| Inbox quota (1 / 10 / 20 / 200) | locales/settings/en.json (`plan.features.MAX_INBOXES`) | Unlimited | 🔁 intentionally replaced — no quotas |

## Lists

| Folo feature / setting | Where in Folo (file path, relative to repo root) | Lumen equivalent | Status |
|---|---|---|---|
| Lists: curated collections of feeds that others can subscribe to; subscribers get every feed in the list | locales/settings/en.json (`lists.info`) | Lists: cross-folder feed groups with their own timeline and unread count, optional public page | ✅ done (M4) |
| Add feeds to a list from the feed context menu, or create a list inline | apps/desktop/layer/renderer/src/hooks/biz/useFeedActions.tsx | Feed menu › Lists (tick to add/remove) and “New list with this feed…” | ✅ done (M4) |
| Subscribe to someone else's list (list appears in the sidebar; edit / unfollow / navigate / open in browser / copy URL / copy ID) | apps/desktop/layer/renderer/src/modules/command/commands/id.ts (`list:*`) | A public Lumen list offers RSS / JSON Feed (follow as one feed) and OPML (import its feeds, keeping them together) | ✅ done (M4) |
| Sell lists (fee in Power) | locales/app/en.json (`feed_form.fee`) | — | 🔁 intentionally replaced — no payments |
| List quota (1 / 5 / 15 / 100) | locales/settings/en.json (`plan.features.MAX_LISTS`) | Unlimited | 🔁 intentionally replaced — no quotas |
| Public list share page / OG image | apps/ssr/src/router/og/list.tsx | Opt-in `/public/lists/{slug}` page with OG title/description/image (the list image), plus `.rss`, `.json`, `.opml` | ✅ done (M4) |

## Collections (starred)

| Folo feature / setting | Where in Folo (file path, relative to repo root) | Lumen equivalent | Status |
|---|---|---|---|
| Star / unstar entries (S), "Starred" timeline per view | apps/desktop/layer/renderer/src/modules/command/commands/entry.tsx; apps/cli/src/commands/collection.ts | Star plus a Starred smart view | ✅ done (M2) |
| Starred entries kept even if the feed is unsubscribed | — (Folo backend behaviour) | Unsubscribing hides the feed but keeps starred and read-later entries (and the feed's title); re-subscribing revives it; retention never purges them | ✅ done (M1) |
| Action condition on "Collected" status (e.g. forward starred entries to a webhook) | wiki/Actions.md | Rule trigger “When I star an entry” (e.g. forward starred entries to a webhook) | ✅ done (M4) |

## Search

| Folo feature / setting | Where in Folo (file path, relative to repo root) | Lumen equivalent | Status |
|---|---|---|---|
| Quick search panel (⌘K) over entries and feeds; search type All / Entry / Feed | apps/desktop/layer/renderer/src/modules/command/commands/global.tsx; locales/app/en.json (`search.*`) | ⌘K finds commands, feeds, lists, inboxes and settings, and searches entries in the list on screen or everywhere (server-side FTS) | ✅ done (M4) |
| Local-mode search notice (searches locally cached data) | locales/app/en.json (`search.result_count_local_mode`, `search.tooltip.local_search`) | Not needed: search always runs server-side (SQLite FTS5), over the list on screen, or the whole archive from Everything (ADR 0013) | ✅ done (M4) |
| Discover search for feeds and lists | apps/desktop/layer/renderer/src/modules/discover | Discover: RSSHub catalogue search and following lists by URL | ✅ done (M4) |
| Find in page (Electron find bar: next/previous match) | apps/desktop/layer/main/src/manager/find-bar.ts; locales/native/en.json (`findBar.*`) | Find in page (⌘F) in the desktop app, next/previous match; browsers use their own | ✅ done (M7) |
| CLI search (feeds, lists, trending) | apps/cli/src/commands/search.ts | `lumen search` | ✅ done (M7) |

## Notifications

| Folo feature / setting | Where in Folo (file path, relative to repo root) | Lumen equivalent | Status |
|---|---|---|---|
| New-entry notifications via the Action operation | packages/internal/store/src/modules/action/constant.ts | Rule → notify | ✅ done (M4) |
| Desktop OS notifications (Electron) | apps/desktop/layer/main | Native notifications for rule notifications while the window is in the background (notification plugin) | ✅ done (M6) |
| Web push notifications (browser) | apps/desktop/layer/renderer/src/modules/settings/tabs/notifications.tsx | Web Push with VAPID from the server (RFC 8291/8292, no third-party service), service worker shows it and opens the entry | ✅ done (M4) |
| Mobile push notifications (FCM/APNs) | apps/mobile; locales/mobile/default/en.json (`permission.notification_denied`) | ntfy / Gotify / Telegram push instead (see additions) | 🔁 intentionally replaced — APNs needs an Apple Developer account and a push relay, so the iPhone app shows the unread badge and notifications while it runs; self-hosted push channels |
| Email notification of AI task results | locales/ai/en.json (`tasks.notify.email*`) | SMTP notification channel | ✅ done (M5) |
| In-app toast for app update available / upgraded | locales/app/en.json (`notify.*`) | Toast “Lumen x.y is available” with “Restart to update” | ✅ done (M6) |

## Keyboard shortcuts (default map)

Source of the defaults: `apps/desktop/layer/renderer/src/modules/command/hooks/use-command-binding.ts` (`defaultCommandShortcuts`), plus the context-menu and list handlers noted per row. `$mod` is ⌘ on macOS and Ctrl elsewhere. Lumen keeps the same defaults so people moving from Folo keep their muscle memory.

| Folo feature / setting | Where in Folo (file path, relative to repo root) | Lumen equivalent | Status |
|---|---|---|---|
| Toggle subscription column: `$mod+B` | apps/desktop/layer/renderer/src/modules/command/hooks/use-command-binding.ts | `layout.toggle_sidebar` | ✅ done (M2) |
| Mark all as read: `Shift+$mod+A` | apps/desktop/layer/renderer/src/modules/command/hooks/use-command-binding.ts | `subscription.mark_all_read` | ✅ done (M2) |
| Open feed in browser: `O` | apps/desktop/layer/renderer/src/modules/command/hooks/use-command-binding.ts | `subscription.open_feed_url` | ✅ done (M2) |
| Open site in browser: `$mod+O` | apps/desktop/layer/renderer/src/modules/command/hooks/use-command-binding.ts | `subscription.open_site` | ✅ done (M2) |
| Previous subscription: `K` / `↑` (sidebar focused) | apps/desktop/layer/renderer/src/modules/command/hooks/use-command-binding.ts | `subscription.previous` | ✅ done (M2) |
| Next subscription: `J` / `↓` (sidebar focused) | apps/desktop/layer/renderer/src/modules/command/hooks/use-command-binding.ts | `subscription.next` | ✅ done (M2) |
| Open selected subscription: `Enter` / `L` / `→` | apps/desktop/layer/renderer/src/modules/subscription-column/subscription-list/SubscriptionList.tsx | `subscription.open` | ✅ done (M2) |
| Next view tab: `Tab` | apps/desktop/layer/renderer/src/modules/command/hooks/use-command-binding.ts | `view.next` | ✅ done (M2) |
| Previous view tab: `Shift+Tab` | apps/desktop/layer/renderer/src/modules/command/hooks/use-command-binding.ts | `view.previous` | ✅ done (M2) |
| Switch directly to Articles / Social / Pictures / Videos / Audio / Notifications tab (commands, no default key) | apps/desktop/layer/renderer/src/modules/command/commands/id.ts (`subscription:switch-tab-to-*`) | `view.goto_articles` … `view.goto_notifications` (palette); keys `1`–`6` follow the custom tab order | ✅ done (M3) |
| Toggle folder collapse: `Z` | apps/desktop/layer/renderer/src/modules/command/hooks/use-command-binding.ts | `folder.toggle_collapse` (nested) | ✅ done (M2) |
| Refetch timeline: `R` | apps/desktop/layer/renderer/src/modules/command/hooks/use-command-binding.ts | `timeline.refresh` | ✅ done (M2) |
| Toggle unread only: `U` | apps/desktop/layer/renderer/src/modules/command/hooks/use-command-binding.ts | `timeline.toggle_unread_only` | ✅ done (M2) |
| Previous timeline item: `K` / `↑` (timeline focused) | apps/desktop/layer/renderer/src/modules/command/hooks/use-command-binding.ts | `timeline.previous` | ✅ done (M2) |
| Next timeline item: `J` / `↓` (timeline focused) | apps/desktop/layer/renderer/src/modules/command/hooks/use-command-binding.ts | `timeline.next` | ✅ done (M2) |
| Open entry: `Enter` / `L` / `→`; back: `Backspace` / `Esc` / `H` / `←` | apps/desktop/layer/renderer/src/modules/entry-column/EntryColumnShortcutHandler.tsx | `entry.open` / `entry.close` | ✅ done (M2) |
| Copy link: `Shift+$mod+C` | apps/desktop/layer/renderer/src/modules/command/hooks/use-command-binding.ts | `entry.copy_link` | ✅ done (M2) |
| Copy title: `Shift+$mod+B` | apps/desktop/layer/renderer/src/modules/command/hooks/use-command-binding.ts | `entry.copy_title` | ✅ done (M2) |
| Open entry in browser: `B` | apps/desktop/layer/renderer/src/modules/command/hooks/use-command-binding.ts | `entry.open_in_browser` | ✅ done (M2) |
| Toggle read: `M` | apps/desktop/layer/renderer/src/modules/command/hooks/use-command-binding.ts | `entry.toggle_read` | ✅ done (M2) |
| Share: `$mod+Alt+S` | apps/desktop/layer/renderer/src/modules/command/hooks/use-command-binding.ts | `entry.share` (⌥⌘S): Web Share, or copy the link | ✅ done (M4) |
| Star: `S` | apps/desktop/layer/renderer/src/modules/command/hooks/use-command-binding.ts | `entry.toggle_star` | ✅ done (M2) |
| TTS: `Shift+$mod+V` | apps/desktop/layer/renderer/src/modules/command/hooks/use-command-binding.ts | `entry.tts` | ✅ done (M5) |
| Reader next entry: `L` / `→` | apps/desktop/layer/renderer/src/modules/command/hooks/use-command-binding.ts | `→` in the reader (`h`/`l` move between panes, per the Lumen brief) | ✅ done (M2) |
| Reader previous entry: `H` / `←` | apps/desktop/layer/renderer/src/modules/command/hooks/use-command-binding.ts | `←` in the reader | ✅ done (M2) |
| Reader scroll up: `K` / `↑` | apps/desktop/layer/renderer/src/modules/command/hooks/use-command-binding.ts | `reader.scroll_up` | ✅ done (M2) |
| Reader scroll down: `J` / `↓` | apps/desktop/layer/renderer/src/modules/command/hooks/use-command-binding.ts | `reader.scroll_down` | ✅ done (M2) |
| Toggle corner audio play/pause: `Space` | apps/desktop/layer/renderer/src/modules/command/hooks/use-command-binding.ts | `player.toggle` (Space; in the focused reader Space still scrolls) | ✅ done (M3) |
| Quick add: `$mod+N` | apps/desktop/layer/renderer/src/modules/command/hooks/use-command-binding.ts | `global.quick_add` | ✅ done (M2) |
| Show shortcuts guide: `?` | apps/desktop/layer/renderer/src/modules/command/hooks/use-command-binding.ts | `global.show_shortcuts` (cheat-sheet modal) | ✅ done (M2) |
| Toggle AI chat: `$mod+I` | apps/desktop/layer/renderer/src/modules/command/hooks/use-command-binding.ts | `ai.toggle_chat` | ✅ done (M5) |
| Quick search: `$mod+K` | apps/desktop/layer/renderer/src/modules/command/hooks/use-command-binding.ts | `global.command_palette` | ✅ done (M2) |
| Edit feed/list/inbox: `E` (context menu) | apps/desktop/layer/renderer/src/hooks/biz/useFeedActions.tsx | `subscription.edit` | ✅ done (M2) |
| Unfollow: `$mod+Backspace` (context menu) | apps/desktop/layer/renderer/src/hooks/biz/useFeedActions.tsx | `subscription.unsubscribe` | ✅ done (M2) |
| Copy feed ID / list ID / inbox email: `$mod+Shift+C`; copy list URL: `$mod+C` (context menu) | apps/desktop/layer/renderer/src/hooks/biz/useFeedActions.tsx | Copy feed ID and feed URL from the context menu. List ID/URL is split out to M4 | ✅ done (M2) |
| Copy list ID / list URL (context menu) | apps/desktop/layer/renderer/src/modules/command/commands/list.tsx | Copy list ID / URL | ✅ done (M4) |
| Claim feed: `C` (context menu) | apps/desktop/layer/renderer/src/hooks/biz/useFeedActions.tsx | — | 🔁 intentionally replaced — no feed claiming |
| Undo (unsubscribe / mark all read): `$mod+Z` | apps/desktop/layer/renderer/src/hooks/biz/useSubscriptionActions.tsx; apps/desktop/layer/renderer/src/modules/entry-column/components/mark-all-button.tsx | `global.undo` | ✅ done (M2) |
| Close subview: `Esc` | apps/desktop/layer/renderer/src/modules/app-layout/subview/SubviewLayout.tsx | `global.back` | ✅ done (M2) |
| Focus timeline / subscription / entry render (commands) | apps/desktop/layer/renderer/src/modules/command/commands/id.ts (`layout:focus-to-*`) | `g f` sidebar, `g t` timeline, `g r` reader (also `h`) | ✅ done (M2) |
| Per-AI-shortcut hotkeys (`hotkey` field) | packages/internal/shared/src/settings/interface.ts (`AIShortcut.hotkey`) | AI shortcut hotkeys | ✅ done (M5) |

## Command palette & command system

| Folo feature / setting | Where in Folo (file path, relative to repo root) | Lumen equivalent | Status |
|---|---|---|---|
| Central command registry (id, category, title, icon, run, keybinding), used by toolbar, menus, hotkeys and palette | apps/desktop/layer/renderer/src/modules/command/registry; apps/desktop/layer/renderer/src/modules/command/README.md | Leptos command registry | ✅ done (M2) |
| Entry commands: read, read above/below, view source, readability, open in browser, star, toggle AI translation, image gallery, copy link/title, TTS, export PDF, delete, share | apps/desktop/layer/renderer/src/modules/command/commands/id.ts (`entry`) | Commands: read, star, read later, read above/below, full text, view website, open in browser, copy link/title, share. AI translation, gallery and TTS are split out (M3/M5) | ✅ done (M2) |
| Entry commands: image gallery | apps/desktop/layer/renderer/src/modules/command/commands/entry.tsx | `entry.gallery` (I) | ✅ done (M3) |
| Entry commands: AI translation, text-to-speech | apps/desktop/layer/renderer/src/modules/command/commands/entry.tsx | Translate / read aloud commands | ✅ done (M5) |
| Integration commands (save to each integration, custom) | apps/desktop/layer/renderer/src/modules/command/commands/id.ts (`integration`) | “Save to …” palette entries for every enabled integration, `entry.save_to` (Shift+S) | ✅ done (M4) |
| List commands: edit, unfollow, navigate to, open in browser, copy URL, copy ID | apps/desktop/layer/renderer/src/modules/command/commands/id.ts (`list`) | Palette: Go to / Edit / Copy ID / Copy URL / Open page for each list (plus the sidebar menu) | ✅ done (M4) |
| Settings commands: theme auto/dark/light, customise toolbar | apps/desktop/layer/renderer/src/modules/command/commands/id.ts (`settings`) | Theme commands plus "Settings: …" entries for every setting. Toolbar customisation is split out to M7 | ✅ done (M2) |
| Settings command: customise toolbar | apps/desktop/layer/renderer/src/modules/command/commands/settings.tsx | “Customise the reader toolbar…” command | ✅ done (M7) |
| Global commands: show shortcuts, corner play, quick add, AI chat, quick search | apps/desktop/layer/renderer/src/modules/command/commands/id.ts (`global`) | Shortcuts sheet, quick add, palette/search, undo, settings. Corner audio player (M3) and AI chat (M5) are split out | ✅ done (M2) |
| Global commands: corner audio player | apps/desktop/layer/renderer/src/modules/command/commands/global.tsx | Player commands: `player.toggle`, `player.back`, `player.forward`, `player.mute`, `player.speed`, `player.expand`, `player.open_entry`, `player.close` | ✅ done (M3) |
| Global commands: AI chat | apps/desktop/layer/renderer/src/modules/command/commands/global.tsx | Open AI chat | ✅ done (M5) |
| Layout, timeline, entry-render and subscription commands (see shortcut table) | apps/desktop/layer/renderer/src/modules/command/commands/id.ts | Same | ✅ done (M2) |
| Quick search / palette UI (⌘K): entries, feeds, commands | apps/desktop/layer/renderer/src/modules/command/commands/global.tsx | Palette with fuzzy match over commands, feeds, folders, entries | ✅ done (M2) |

## Onboarding, tips & first-run

| Folo feature / setting | Where in Folo (file path, relative to repo root) | Lumen equivalent | Status |
|---|---|---|---|
| New-user dialog: Overview (calm home view, pinning, two-column layout, shortcuts) → Import OPML → AI copilot; replay video | apps/desktop/layer/renderer/src/modules/app-tip; locales/app/en.json (`new_user_dialog.*`) | Welcome tour on an empty library: theme, starter feeds or OPML import, reading style, AI (optional) | ✅ done (M7) |
| AI onboarding guide (chat-based interest discovery, suggestions, selected feeds) | apps/desktop/layer/renderer/src/modules/ai-onboarding; locales/app/en.json (`new_user_guide.*`) | Optional AI step | ✅ done (M5) |
| Mobile onboarding: language, reading preferences, interests, import, edit profile | locales/mobile/default/en.json (`onboarding.*`) | Covered by the welcome tour (minus profile) | ✅ done (M7) |
| App tip / feature introduction dialog | apps/desktop/layer/renderer/src/modules/app-tip | What's new toast after upgrades; Tips in About | ✅ done (M7) |
| Login screen (email/password, magic link, OAuth providers, last used) | apps/desktop/layer/renderer/src/modules/auth; locales/app/en.json (`login.*`) | Sign-in screen with email and password, first-run setup, and sign-up when an admin opens it; no magic link or OAuth providers | ✅ done (M6) |
| Download app prompts (get mobile/desktop app) | apps/desktop/layer/renderer/src/modules/download; locales/app/en.json (`download.*`) | — | 🔁 intentionally replaced — no app-store funnel |
| Error pages (crash, not found, entry/feed not found, reset local DB, submit issue, RSSHub problem, web app updated) | locales/app/en.json (`errors_page.*`) | Crash screen with Reload and Report; offline answers say what isn't cached; unknown addresses open the default timeline | ✅ done (M7) |

## Desktop app (Electron → Tauri)

| Folo feature / setting | Where in Folo (file path, relative to repo root) | Lumen equivalent | Status |
|---|---|---|---|
| System tray icon (open, quit, unread) and start-in-tray at login | apps/desktop/layer/main/src/lib/tray.ts; packages/internal/shared/src/desktop-launch.ts | Tray: Open Lumen, Refresh all feeds, Quit; unread count in the tooltip; click opens the window; starts in the tray at login | ✅ done (M6) |
| Dock/taskbar unread badge | apps/desktop/layer/main/src/lib/dock.ts | Dock badge with the unread count (macOS, Linux; Windows has no badge API) | ✅ done (M6) |
| Application menu: File/Edit/View/Window/Help, Quick Add, Discover, Search, Settings…, Always on top, Toggle full screen, Zoom, Reload/Force reload, Dev tools, Speech, Check for updates, Open log file, Clear all data, Folo releases | apps/desktop/layer/main/src/menu.ts; locales/native/en.json (`menu.*`) | Native menu: Lumen (About, Settings…, Account…, Switch Server…, Check for Updates…, Hide, Quit), File (Add Feed…, Discover…, Refresh All Feeds, Import or Export OPML…), Edit (standard items, Command Palette…), View (Reload, Full Screen), Window (Minimize, Zoom, Always on Top), Help (Keyboard Shortcuts, Lumen on GitHub); items run the web app's commands. Zoom, dev tools, speech and log file items are not included | ✅ done (M6) |
| Always on top window | locales/native/en.json (`menu.alwaysOnTop`) | Window › Always on Top | ✅ done (M6) |
| Auto-updater (GitHub releases, store builds, update toast "click to restart") | apps/desktop/layer/main/src/updater; locales/app/en.json (`notify.update_info*`) | Updater plugin against GitHub Releases `latest.json`; signed bundles from the release workflow once `TAURI_SIGNING_PRIVATE_KEY` is set (ADR 0010) | ✅ done (M6) |
| Renderer OTA hot updates | apps/ota | — | 🔁 intentionally replaced — Tauri updater ships whole builds; the server UI updates with the Docker image |
| Deep links / custom protocol (open feed, entry, add feed from browser) | apps/desktop/layer/main/src/lib/deep-link.ts | `lumen://subscribe?url=…` (opens Add feed), `lumen://entry/{id}`, and `feed:` URLs; a second launch hands the link to the running app | ✅ done (M6) |
| Window state (size, position), multiple-window handling, lifecycle | apps/desktop/layer/main/src/manager/window.ts; apps/desktop/layer/main/src/manager/lifecycle.ts | Window state plugin (size, position); one main window | ✅ done (M6) |
| Native context menus (copy, look up, search with Google, spelling, inspect, save image/video/link as) | locales/native/en.json (`contextMenu.*`) | The system web view's context menu (copy, look up, spelling) | 🔁 intentionally replaced — the web view's own menu |
| "Open external app?" confirmation for non-http URL schemes | locales/native/en.json (`dialog.openExternalApp.*`) | Pages can only open `http(s)` and `mailto` links; other schemes are refused | 🔁 intentionally replaced — other schemes are refused instead of confirmed |
| File downloads (media, attachments) with sane file names | apps/desktop/layer/main/src/lib/download.ts | Downloads go to the Downloads folder with a safe, unique name | ✅ done (M7) |
| Proxy for app traffic | apps/desktop/layer/main/src/lib/proxy.ts | The built-in server uses Settings › Feeds › Proxy; remote mode uses the server's | 🔁 intentionally replaced — the server's own proxy setting covers Lumen's traffic |
| Window blur/vibrancy (opaque sidebar setting) | apps/desktop/layer/renderer/src/modules/settings/tabs/appearance.tsx | — | 🔁 intentionally replaced — Lumen uses opaque surfaces (ADR 0011) |
| Web build of the same app (browser) | apps/desktop (vite.config.ts, wrangler.jsonc) | Leptos WASM web UI served by the Axum server | ✅ done (M2) |
| Native mobile apps (iOS / Android, React Native) | apps/mobile | iPhone app from the desktop app's code (Tauri 2 iOS, ADR 0011): connects to your server, unread badge, `lumen://` / `feed:` links, Safari for outside links; simulator builds in CI, no App Store / TestFlight build yet (needs an Apple Developer team). No Android app | ✅ done (post-M7, iPhone) |
| Settings sync across devices through the Folo account (with sync indicator, offline, sync queue) | apps/desktop/layer/renderer/src/modules/settings/helper/sync-queue.ts; apps/desktop/layer/renderer/src/modules/settings/helper/SyncIndicator.tsx; locales/app/en.json (`sync_indicator.*`) | Settings live on the self-hosted server; desktop Remote mode reads and writes them there; per-device keys stay local | 🔁 intentionally replaced — self-hosted server instead of Folo cloud sync |
| Offline local database cache (SQLite/IndexedDB on the client, rebuildable) | packages/internal/database | Local mode works offline; remote mode keeps recent lists and opened entries in the service worker and queues read/star changes (ADR 0011). The same cache gives an instant first paint: the tree, list and article show from it, then refresh (ADR 0012) | ✅ done (M7) |

## Paid plan features (all map to "unlimited, no billing")

Plan matrix from folo.is/pricing (Free / Basic / Plus / Pro) and `locales/settings/en.json` (`plan.features.*`).

| Folo feature / setting | Where in Folo (file path, relative to repo root) | Lumen equivalent | Status |
|---|---|---|---|
| Feed subscriptions limit (150 / 1K / 2.5K / 25K) | locales/settings/en.json (`plan.features.MAX_SUBSCRIPTIONS`) | Unlimited | 🔁 intentionally replaced — no billing, unlimited |
| RSSHub subscriptions limit (30 / 200 / 500 / 5K) | locales/settings/en.json (`plan.features.MAX_RSSHUB_SUBSCRIPTIONS`) | Unlimited | 🔁 intentionally replaced — no billing, unlimited |
| Lists limit (1 / 5 / 15 / 100) | locales/settings/en.json (`plan.features.MAX_LISTS`) | Unlimited | 🔁 intentionally replaced — no billing, unlimited |
| Inboxes limit (1 / 10 / 20 / 200) | locales/settings/en.json (`plan.features.MAX_INBOXES`) | Unlimited | 🔁 intentionally replaced — no billing, unlimited |
| Actions limit (1 / 5 / 10 / 100) | locales/settings/en.json (`plan.features.MAX_ACTIONS`) | Unlimited | 🔁 intentionally replaced — no billing, unlimited |
| AI summaries per day (3 / 30 / ∞ / ∞) | locales/settings/en.json (`plan.features.MAX_AI_ENTRY_SUMMARY_PER_DAY`) | Unlimited (own provider) | 🔁 intentionally replaced — no billing, unlimited |
| AI translations per day (0 / 300 / ∞ / ∞) | locales/settings/en.json (`plan.features.MAX_AI_ENTRY_TRANSLATION_PER_DAY`) | Unlimited | 🔁 intentionally replaced — no billing, unlimited |
| AI chats per day / per month | locales/settings/en.json (`plan.features.MAX_AI_REQUESTS_PER_DAY`, `MAX_AI_REQUESTS_PER_MONTH`) | Unlimited | 🔁 intentionally replaced — no billing, unlimited |
| AI text-to-speech per day (1 / 1 / ∞ / ∞) | locales/settings/en.json (`plan.features.MAX_AI_TEXT_TO_SPEECH_PER_DAY`) | Unlimited (Piper local) | 🔁 intentionally replaced — no billing, unlimited |
| AI credits (0 / 0 / 5M / 50M) | locales/settings/en.json (`plan.features.AI_CREDIT`) | No credits | 🔁 intentionally replaced — no billing, unlimited |
| AI tasks (0 / 0 / ∞ / ∞) | locales/settings/en.json (`plan.features.MAX_AI_TASKS`) | Unlimited | 🔁 intentionally replaced — no billing, unlimited |
| AI model selection (none / none / curated / all) | locales/settings/en.json (`plan.features.AI_MODEL_SELECTION`) | Any model from any configured provider | 🔁 intentionally replaced — no billing, unlimited |
| Bring your own key (Plus+) | locales/settings/en.json (`plan.features.AI_BRING_YOUR_OWN_KEY`) | Always on (the only way AI works) | 🔁 intentionally replaced — no billing, unlimited |
| Boosts / feed refresh acceleration (0 / 0 / ×10 / ×100) | locales/settings/en.json (`plan.features.BOOSTS`; apps/desktop/layer/renderer/src/modules/power) | Per-feed and per-folder refresh interval, down to a configurable minimum | 🔁 intentionally replaced — self-hosted scheduler, user sets intervals |
| Private subscriptions (Basic+) | locales/settings/en.json (`plan.features.PRIVATE_SUBSCRIPTION`) | Everything is private by default | 🔁 intentionally replaced — everything is private to its account |
| Secure image proxy (Basic+) | locales/settings/en.json (`plan.features.SECURE_IMAGE_PROXY`) | Built-in image proxy for everyone | 🔁 intentionally replaced — no billing, unlimited |
| Third-party integrations (Basic+) | locales/settings/en.json (`plan.features.INTEGRATION_SUPPORTED`) | All integrations free | 🔁 intentionally replaced — no billing, unlimited |
| Priority support (email / Discord) | locales/settings/en.json (`plan.features.PRIORITY_SUPPORT`) | Community issues | 🔁 intentionally replaced — open-source self-hosted project |
| Free trial / activation / upgrade flows, in-app purchase (Apple, Google Play), Stripe checkout | apps/desktop/layer/renderer/src/modules/upgrade; apps/mobile/src/modules/settings/routes/plan-billing.ts; locales/settings/en.json (`subscription.*`) | — | 🔁 intentionally replaced — no billing |

## Account, social & crypto features

| Folo feature / setting | Where in Folo (file path, relative to repo root) | Lumen equivalent | Status |
|---|---|---|---|
| User accounts, sign-up/sign-in (email, magic link, OAuth: Google, GitHub, Apple, …), one-time token login | apps/desktop/layer/renderer/src/modules/auth; packages/internal/constants/src/auth-providers.ts | Accounts with email and password (ADR 0009): first-run setup, admin-created users, optional open sign-up, browser sessions and personal API tokens | ✅ done (M6) |
| Public user profile (subscriptions, created lists, share profile, toggle item style) | apps/desktop/layer/renderer/src/modules/profile; apps/desktop/layer/renderer/src/modules/user; locales/app/en.json (`user_profile.*`) | — (opt-in public list pages only) | 🔁 intentionally replaced — no social profile |
| Profile OG share images (user, feed, list) | apps/ssr/src/router/og/* | OG meta on public list pages only | 🔁 intentionally replaced — only public lists are shareable |
| Followers counts / subscriber counts on feeds | locales/common/en.json (`feed.follower_*`) | — | 🔁 intentionally replaced — no community data |
| Recent readers and view counts on entries | apps/desktop/layer/renderer/src/modules/entry-content/components/entry-read-history | — | 🔁 intentionally replaced — no community data |
| Feed claiming (verify ownership via description, content or RSS tag; JSON/XML formats) | apps/desktop/layer/renderer/src/modules/claim; locales/app/en.json (`feed_claim_modal.*`) | — | 🔁 intentionally replaced — no social ownership |
| Power token wallet: balance, withdrawable, create wallet, transactions (tip, mint, burn, purchase, airdrop, withdraw), withdraw to an Ethereum address / RSS3 | apps/desktop/layer/renderer/src/modules/power; apps/desktop/layer/renderer/src/modules/wallet; locales/settings/en.json (`wallet.*`) | — | 🔁 intentionally replaced — no crypto |
| Tipping feed owners | locales/settings/en.json (`feeds.tableHeaders.tipAmount`) | — | 🔁 intentionally replaced — no crypto |
| Paid lists / list subscription fee | locales/app/en.json (`feed_form.fee`) | — | 🔁 intentionally replaced — no crypto |
| Boost feeds with Power | apps/desktop/layer/renderer/src/modules/power | — | 🔁 intentionally replaced — no crypto |
| Achievements | apps/mobile/src/modules/settings/routes/Achievement.tsx | — | 🔁 intentionally replaced — no gamification |
| User roles (Admin / Free / Basic / Plus / Pro) | packages/internal/constants/src/enums.ts (`UserRole`) | Admins and regular users; no paid tiers | 🔁 intentionally replaced — admin and regular users, no tiers |
| Anonymous telemetry / tracker | packages/internal/tracker | — | 🔁 intentionally replaced — no telemetry |

---

## Lumen additions beyond Folo

Lumen-only features. They are not counted in the parity summary above.

| Lumen feature | Closest Folo equivalent (file path, relative to repo root) | Lumen design | Status |
|---|---|---|---|
| **Nested folders of any depth**: drag-and-drop tree, collapse state, move feeds and folders, recursive mark-read and unsubscribe | Flat categories (apps/desktop/layer/renderer/src/modules/subscription-column/FeedCategory.tsx) | `folders(id, parent_id, position)`; feeds reference a folder | ✅ done (M2) |
| **Folder roll-up unread counts** (sum of all descendants) | Category unread count | Recursive CTE or maintained counters | ✅ done (M2) |
| **Folder-level inherited defaults**: view, refresh interval, readability, auto-summary/translate, sort order, hide-from-timeline, notification rule. Children inherit unless they override. | — | Folder settings with nearest-ancestor resolution: view, refresh interval, full text, sort, hide from timeline, picture layout; notifications via folder-scoped rules. auto-summary and auto-translate (M5) | ✅ done (M4) |
| **Smart folders**: saved searches or rule-based virtual folders (e.g. "unread in Tech from the last 3 days containing 'Rust'") | — | Smart folders: unread, age, view, folder, search words and rule conditions (`/api/smart-folders`, `smart_id` on `/api/entries`) | ✅ done (M4) |
| **Read-later queue** (separate from star) | — (Folo has only starred) | `entries.read_later_at` plus a smart view | ✅ done (M2) |
| **IMAP/SMTP inbox**: poll a user-owned IMAP mailbox or receive via a built-in SMTP listener; newsletters become inbox entries | Folo inbox email on its own domain (wiki/Folo-Flavored-Feed-Spec.md, Convert from Email) | IMAP polling per inbox (TLS, encrypted password, folder, UID tracking); newsletters become inbox entries. No built-in SMTP listener, by decision (2026-11-25): it would open a port to the internet and run a mail server inside Lumen | ✅ done (M4) |
| **ntfy notifications** | Folo push channels | ntfy channel (server, topic, optional token, priority, click link) | ✅ done (M4) |
| **Gotify notifications** | — | Gotify channel (app token, click link) | ✅ done (M4) |
| **Telegram notifications** | — (wiki shows n8n → Telegram via webhook) | Telegram channel (bot token, chat id) | ✅ done (M4) |
| **Wallabag integration** | — | OAuth password grant with your API client, save entry | ✅ done (M4) |
| **Readeck integration** (also in Folo) | packages/internal/shared/src/settings/defaults.ts (`readeck*`) | Bookmark via the Readeck API | ✅ done (M4) |
| **Linkding integration** | — | Bookmark with tags | ✅ done (M4) |
| **Karakeep (Hoarder) integration** | — | Link bookmark via the API | ✅ done (M4) |
| **Zotero integration** (also in Folo) | packages/internal/shared/src/settings/defaults.ts (`zotero*`) | See the integrations table | ✅ done (M4) |
| **Notion integration** (also in Folo) | apps/desktop/layer/renderer/src/modules/settings/tabs/integration/NotionSettings.tsx | See the integrations table | ✅ done (M4) |
| **Cubox integration** (also in Folo) | packages/internal/shared/src/settings/defaults.ts (`cubox*`) | See the integrations table | ✅ done (M4) |
| **Outline integration** (also in Folo) | packages/internal/shared/src/settings/defaults.ts (`outline*`) | See the integrations table | ✅ done (M4) |
| **Local Ollama** as a first-class AI provider (summaries, translation, chat, embeddings) with no cloud | BYOK providers (no Ollama) | `ai.providers[]` type `ollama` | ✅ done (M5) |
| **Local Piper TTS** (offline voices) | Folo cloud TTS voices | Piper binary on the server (not bundled in the image) and a voice download manager | ✅ done (M5) |
| **Semantic search via embeddings** ("find similar", natural-language search, related entries) | Keyword quick search | `entry_embeddings` (unit f32 vectors in SQLite, exact scan, no native extension), hybrid FTS5 + vector ranking (reciprocal rank fusion), related entries in the reader | ✅ done (M5) |
| **Docker server** (single container: Axum API, WASM UI, SQLite, scheduler; optional RSSHub sidecar in Compose) | Folo cloud backend | `Dockerfile` (static musl on distroless, 30.2 MB) and `docker-compose.yml` (127.0.0.1-only, optional RSSHub profile); arm64 verified locally, amd64 built in CI | ✅ done (M1) |
| **Desktop "Local" vs "Remote" mode**: embedded server, or connect to a self-hosted server with URL plus token | Folo account sync | First-run page and Lumen › Switch Server…: the built-in server (data in the app folder, stable local port) or a server address, checked with `/api/health`; sign-in is the server's own (ADR 0010) | ✅ done (M6) |
| **Public read-only list pages** (opt-in per list, with RSS/JSON Feed/OPML output and OG meta) | Folo public list/profile pages (apps/ssr) | Opt-in `/public/lists/{slug}` with RSS, JSON Feed, OPML and OG tags | ✅ done (M4) |
| **Rules "run on existing entries"** (backfill) | Folo rules apply to new entries | “Run on existing” in the rules editor (`POST /api/rules/{id}/run`) | ✅ done (M4) |
| **Lumen CLI** (Rust) against the local or remote API | Folo CLI (apps/cli, npx-based, needs a Folo login) | `lumen` (crates/cli) | ✅ done (M7) |
| **Layout side**: the sidebar, toolbars and corner tools on the right (default) or the left; text always left to right | — (Folo's sidebar is always on the left) | `ui.layout_side` (`right` / `left`), applied live; the panes, resizers, corner tools, mini player and chat mirror | ✅ done (post-M7) |
| **YouTube Shorts filter** in Videos | — | Hidden by default, Shorts button to show them (`ui.show_shorts`, `hide_shorts` on `/api/entries`). A Short is a `youtube.com/shorts/` link (YouTube feeds carry no duration and give every video the same size), or a vertical video of three minutes or less where the feed gives size and duration | ✅ done (post-M7) |
| **Popular sites without RSS**: X, Instagram, Threads, TikTok and Telegram profile addresses map to RSSHub routes; Bluesky, Reddit and Medium to their own feeds; Facebook and LinkedIn get a clear “can't be followed” | — | `lumen_core::sites`; a refusal from the RSSHub instance explains why (X and Instagram need an instance with the site's credentials) | ✅ done (post-M7) |
| **Instant first paint** from the offline cache (stale-while-revalidate), scoped to the signed-in account and capped at 32 MB / 600 answers | — | ADR 0012 | ✅ done (post-M7) |
| **Privacy-friendly video embeds**: YouTube through `youtube-nocookie.com`, Vimeo with `dnt=1`, all in sandboxed iframes; nothing loads until you press play | Folo embeds the regular players | `media::embed_url` in the web UI | ✅ done (M3) |
