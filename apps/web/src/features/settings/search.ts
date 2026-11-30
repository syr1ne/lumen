// Settings search: every section of every tab by its heading, with the names
// of the settings inside it, so "accent" or "refresh interval" finds where
// they are. Matched against the translated text, so it works in every
// language. A test checks each section heading in the settings files is
// listed here (search.test.ts); add new sections when you add them.

import type { Key } from "../../i18n";
import { TABS } from "./tabs";

export interface SettingsSection {
  tab: string;
  /** The section's heading (its `<h2>`): how a result finds it on the page. */
  title: Key;
  /** The settings inside it, by their names. */
  keys?: Key[];
}

export const SETTINGS_SECTIONS: SettingsSection[] = [
  // Account
  { tab: "account", title: "settings.profile", keys: ["auth.name"] },
  { tab: "account", title: "account.email", keys: ["account.new_email", "account.change_email"] },
  {
    tab: "account",
    title: "settings.change_password",
    keys: ["settings.current_password", "settings.new_password", "auth.password_again"],
  },
  {
    tab: "account",
    title: "hidden.settings",
    keys: ["hidden.set_password", "hidden.change_password", "hidden.remove_password", "hidden.lock"],
  },
  { tab: "account", title: "account.your_data", keys: ["account.export", "hidden.include_in_export"] },
  { tab: "account", title: "auth.sign_out" },
  { tab: "account", title: "account.delete" },
  // Devices
  { tab: "devices", title: "settings.devices", keys: ["settings.this_device", "settings.sign_out_device"] },
  { tab: "devices", title: "devices.tokens", keys: ["devices.token_create", "devices.token_name"] },
  // Appearance
  {
    tab: "appearance",
    title: "appearance.look",
    keys: [
      "settings.language",
      "settings.theme",
      "appearance.accent",
      "appearance.ui_size",
      "appearance.ui_font",
      "appearance.date_format",
    ],
  },
  {
    tab: "appearance",
    title: "appearance.layout_section",
    keys: [
      "settings.layout",
      "settings.sidebar_side",
      "appearance.reduce_motion",
      "appearance.pixel_dissolve",
      "appearance.pointer",
      "appearance.dim_dialogs",
    ],
  },
  {
    tab: "appearance",
    title: "appearance.lists",
    keys: [
      "settings.mark_read_on_open",
      "appearance.dim_read",
      "appearance.thumbnails",
      "appearance.thumb_shape",
      "settings.thumbs_via_server",
      "settings.proxy_images",
      "timeline.grid_motion",
    ],
  },
  {
    tab: "appearance",
    title: "appearance.reading",
    keys: [
      "appearance.reader_font",
      "appearance.text_size",
      "appearance.line_height",
      "appearance.width",
      "appearance.text_color",
      "appearance.reset_reading",
    ],
  },
  {
    tab: "appearance",
    title: "appearance.articles",
    keys: [
      "appearance.code_colours",
      "appearance.inline_styles",
      "appearance.auto_hide_toolbar",
      "links.warning",
    ],
  },
  {
    tab: "appearance",
    title: "settings.playback",
    keys: [
      "settings.skip_back",
      "settings.skip_forward",
      "settings.transcript_view",
      "settings.autoplay_video",
    ],
  },
  { tab: "appearance", title: "appearance.toolbar" },
  { tab: "appearance", title: "appearance.category_tabs" },
  { tab: "appearance", title: "appearance.spotlight", keys: ["appearance.spot_add"] },
  { tab: "appearance", title: "appearance.custom_css", keys: ["appearance.safe_mode"] },
  { tab: "appearance", title: "appearance.device", keys: ["appearance.device_reset"] },
  // Library
  { tab: "library", title: "health.title", keys: ["health.refetch"] },
  { tab: "library", title: "manager.title", keys: ["manager.open"] },
  { tab: "library", title: "discover.title", keys: ["discover.browse_rsshub", "discover.page_to_feed"] },
  { tab: "library", title: "settings.opml" },
  { tab: "library", title: "settings.opml_export", keys: ["opml.structure", "opml.rsshub_urls"] },
  // Rules
  { tab: "rules", title: "rules.title", keys: ["rules.new"] },
  { tab: "rules", title: "rules.files", keys: ["rules.import_file", "rules.import_paste", "rules.export"] },
  // Notifications
  { tab: "notifications", title: "notify.title", keys: ["notify.trigger_rules", "notify.trigger_mute"] },
  { tab: "notifications", title: "notify.push", keys: ["notify.push_here", "notify.test"] },
  { tab: "notifications", title: "notify.permission" },
  // Shortcuts
  { tab: "shortcuts", title: "shortcuts.title", keys: ["shortcuts.reset_all"] },
  // Desktop app
  { tab: "desktop", title: "desktop.server", keys: ["desktop.change_server", "desktop.disconnect"] },
  {
    tab: "desktop",
    title: "desktop.app",
    keys: ["desktop.start_at_login", "desktop.close_to_tray", "desktop.dock_badge", "desktop.notifications"],
  },
  { tab: "desktop", title: "desktop.updates", keys: ["desktop.check_updates"] },
  // Users (admin)
  { tab: "users", title: "users.title", keys: ["users.search"] },
  // Server (admin)
  {
    tab: "server",
    title: "server.accounts",
    keys: ["settings.registration", "settings.feed_cap"],
  },
  { tab: "server", title: "settings.invites", keys: ["settings.invite_create"] },
  {
    tab: "server",
    title: "server.refresh",
    keys: ["server.refresh_min", "server.refresh_max", "server.refresh_default"],
  },
  {
    tab: "server",
    title: "server.outbound",
    keys: ["server.user_agent", "server.timeout", "server.proxy", "server.workers", "server.per_host"],
  },
  { tab: "server", title: "server.retention", keys: ["server.retention_days"] },
  { tab: "server", title: "server.image_cache", keys: ["server.image_cache_size", "server.cache_empty"] },
  {
    tab: "server",
    title: "server.rsshub",
    keys: ["server.rsshub_url", "server.rsshub_key", "server.fallbacks"],
  },
  // About
  { tab: "about", title: "about.tips", keys: ["about.show_welcome"] },
  { tab: "about", title: "about.credits" },
];

/** One search result: where the section is, and the setting inside that matched. */
export interface SettingsHit {
  tab: string;
  /** The tab's name and the section's heading, translated. */
  tabLabel: string;
  title: string;
  /** The setting inside the section the words matched, when not the heading. */
  match?: string;
}

const fold = (s: string) => s.toLocaleLowerCase().normalize("NFKC");

/**
 * The sections every word of `query` appears in (in the heading, a setting
 * inside, or the tab's name), headings that match first, in the tabs' order.
 * `tabs` is which tabs this person has (admin and desktop ones may be left
 * out); `translate` gives the text of a key.
 */
export function searchSettings(
  query: string,
  translate: (key: Key) => string,
  tabs: readonly string[],
  limit = 30,
): SettingsHit[] {
  const words = fold(query).split(/\s+/).filter(Boolean);
  if (words.length === 0) return [];
  const label = new Map(TABS.map((x) => [x.id, translate(x.label)]));
  const shown = new Set(tabs);
  const hits: (SettingsHit & { rank: number })[] = [];
  for (const section of SETTINGS_SECTIONS) {
    if (!shown.has(section.tab)) continue;
    const tabLabel = label.get(section.tab) ?? section.tab;
    const title = translate(section.title);
    const settings = (section.keys ?? []).map(translate);
    const haystack = fold([tabLabel, title, ...settings].join("\n"));
    if (!words.every((w) => haystack.includes(w))) continue;
    const inTitle = words.every((w) => fold(title).includes(w));
    // The setting to point at: the first one holding the first word.
    const first = words[0] ?? "";
    const match = inTitle ? undefined : settings.find((s) => fold(s).includes(first));
    hits.push({ tab: section.tab, tabLabel, title, ...(match && { match }), rank: inTitle ? 0 : 1 });
  }
  return hits
    .sort((a, b) => a.rank - b.rank)
    .slice(0, limit)
    .map(({ rank: _, ...hit }) => hit);
}
