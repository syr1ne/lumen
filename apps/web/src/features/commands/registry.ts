// The command registry: every action people can take from the keyboard,
// with its label, category and default keys. The shortcuts, the ⌘K palette,
// the help sheet and Settings › Shortcuts all read this one table; what each
// command does lives in commands.ts (keyed by these ids, which the type
// checker holds to this list).
//
// To add a command: add its row here, its `run` in commands.ts, and its
// label in the locales. Keys are canonical (see lib/shortcuts.ts): "j",
// "shift+a", "mod+k", "g s". Defaults must not clash (a test checks), and
// ids are stored with people's custom keys, so don't rename them.

import type { Key } from "../../i18n";

export const CATEGORIES = [
  "navigate",
  "entry",
  "timeline",
  "subscriptions",
  "media",
  "layout",
  "app",
] as const;
export type Category = (typeof CATEGORIES)[number];

export const CATEGORY_LABELS: Record<Category, Key> = {
  navigate: "shortcuts.category_navigate",
  entry: "shortcuts.category_entry",
  timeline: "shortcuts.category_timeline",
  subscriptions: "shortcuts.category_subscriptions",
  media: "shortcuts.category_media",
  layout: "shortcuts.category_layout",
  app: "shortcuts.category_app",
};

/**
 * Which pane has the keyboard. Some keys depend on it (`j` steps entries in
 * the list, scrolls the article in the reader, moves the cursor in the
 * sidebar).
 */
export type Pane = "sidebar" | "list" | "reader";

export interface CommandDef {
  id: string;
  label: Key;
  category: Category;
  /** Default keys, alternatives in order (the first is shown in the palette). */
  keys: readonly string[];
  /** Hidden from the palette (next / previous make sense only as keys). */
  keyOnly?: true;
  /** The keys work only while this pane has the keyboard. */
  pane?: Pane;
  /** The dialog it toggles: its keys also work while that dialog is open. */
  dialog?: string;
  /** Its keys also work while typing in a text field. */
  anywhere?: true;
}

export const COMMANDS = [
  // Navigate
  {
    id: "entry.next",
    label: "command.next",
    category: "navigate",
    keys: ["j", "arrowdown"],
    keyOnly: true,
    pane: "list",
  },
  {
    id: "entry.prev",
    label: "command.prev",
    category: "navigate",
    keys: ["k", "arrowup"],
    keyOnly: true,
    pane: "list",
  },
  { id: "entry.first", label: "command.first", category: "navigate", keys: ["g g"] },
  { id: "entry.last", label: "command.last", category: "navigate", keys: ["shift+g"] },
  {
    id: "entry.open",
    label: "command.open_entry",
    category: "navigate",
    keys: ["l", "enter"],
    keyOnly: true,
    pane: "list",
  },
  { id: "entry.close", label: "command.close", category: "navigate", keys: ["escape"], keyOnly: true },
  {
    id: "reader.down",
    label: "command.scroll_down",
    category: "navigate",
    keys: ["j", "space"],
    keyOnly: true,
    pane: "reader",
  },
  {
    id: "reader.up",
    label: "command.scroll_up",
    category: "navigate",
    keys: ["k"],
    keyOnly: true,
    pane: "reader",
  },
  {
    id: "reader.next",
    label: "command.reader_next",
    category: "navigate",
    keys: ["arrowright"],
    keyOnly: true,
    pane: "reader",
  },
  {
    id: "reader.prev",
    label: "command.reader_prev",
    category: "navigate",
    keys: ["arrowleft"],
    keyOnly: true,
    pane: "reader",
  },
  {
    id: "tree.down",
    label: "command.tree_down",
    category: "navigate",
    keys: ["j", "arrowdown"],
    keyOnly: true,
    pane: "sidebar",
  },
  {
    id: "tree.up",
    label: "command.tree_up",
    category: "navigate",
    keys: ["k", "arrowup"],
    keyOnly: true,
    pane: "sidebar",
  },
  {
    id: "tree.collapse",
    label: "command.tree_collapse",
    category: "navigate",
    keys: ["arrowleft"],
    keyOnly: true,
    pane: "sidebar",
  },
  {
    id: "tree.expand",
    label: "command.tree_expand",
    category: "navigate",
    keys: ["arrowright"],
    keyOnly: true,
    pane: "sidebar",
  },
  {
    id: "tree.open",
    label: "command.tree_open",
    category: "navigate",
    keys: ["l", "enter"],
    keyOnly: true,
    pane: "sidebar",
  },
  { id: "sub.next", label: "command.next_feed", category: "navigate", keys: ["shift+j"] },
  { id: "sub.prev", label: "command.prev_feed", category: "navigate", keys: ["shift+k"] },
  // Legacy bound Tab / Shift+Tab here (when nothing had focus). Not by
  // default: from an unfocused page Tab would never reach the controls.
  // People can bind Tab in Settings › Shortcuts.
  { id: "view.next", label: "command.next_view", category: "navigate", keys: [] },
  { id: "view.prev", label: "command.prev_view", category: "navigate", keys: [] },
  { id: "go.all", label: "command.go_all", category: "navigate", keys: ["g a", "g e"] },
  { id: "go.starred", label: "command.go_starred", category: "navigate", keys: ["g s"] },
  { id: "go.later", label: "command.go_later", category: "navigate", keys: ["g l"] },
  { id: "go.history", label: "command.go_history", category: "navigate", keys: ["g h"] },
  { id: "go.highlights", label: "command.go_highlights", category: "navigate", keys: ["g n"] },
  // The palette goes to a category by name; the number keys follow the tab
  // strip's order (All, the categories as Settings › Appearance has them,
  // then Hidden while unlocked), so they match what's on screen.
  { id: "view.articles", label: "command.view_articles", category: "navigate", keys: [] },
  { id: "view.social", label: "command.view_social", category: "navigate", keys: [] },
  { id: "view.pictures", label: "command.view_pictures", category: "navigate", keys: [] },
  { id: "view.videos", label: "command.view_videos", category: "navigate", keys: [] },
  { id: "view.audio", label: "command.view_audio", category: "navigate", keys: [] },
  { id: "view.notifications", label: "command.view_notifications", category: "navigate", keys: [] },
  { id: "view.tab1", label: "command.view_tab1", category: "navigate", keys: ["1"], keyOnly: true },
  { id: "view.tab2", label: "command.view_tab2", category: "navigate", keys: ["2"], keyOnly: true },
  { id: "view.tab3", label: "command.view_tab3", category: "navigate", keys: ["3"], keyOnly: true },
  { id: "view.tab4", label: "command.view_tab4", category: "navigate", keys: ["4"], keyOnly: true },
  { id: "view.tab5", label: "command.view_tab5", category: "navigate", keys: ["5"], keyOnly: true },
  { id: "view.tab6", label: "command.view_tab6", category: "navigate", keys: ["6"], keyOnly: true },
  { id: "view.tab7", label: "command.view_tab7", category: "navigate", keys: ["7"], keyOnly: true },
  { id: "view.tab8", label: "command.view_tab8", category: "navigate", keys: ["8"], keyOnly: true },
  // Entry
  { id: "entry.star", label: "command.toggle_star", category: "entry", keys: ["s"] },
  { id: "entry.read", label: "command.toggle_read", category: "entry", keys: ["m"] },
  { id: "entry.later", label: "command.toggle_later", category: "entry", keys: ["b"] },
  { id: "entry.browser", label: "command.open_original", category: "entry", keys: ["v"] },
  { id: "entry.full_text", label: "command.full_text", category: "entry", keys: ["f"] },
  // Reader extras (batch B3). The website view (`w`) opens the page in the
  // browser: the CSPs' frame-src allows only video players.
  { id: "entry.website", label: "command.website", category: "entry", keys: ["w"] },
  { id: "entry.copy_link", label: "command.copy_link", category: "entry", keys: ["c", "mod+shift+c"] },
  { id: "entry.copy_title", label: "command.copy_title", category: "entry", keys: ["mod+shift+b"] },
  { id: "entry.copy_title_link", label: "command.copy_title_link", category: "entry", keys: [] },
  { id: "entry.copy_markdown", label: "command.copy_markdown", category: "entry", keys: [] },
  { id: "entry.share", label: "command.share", category: "entry", keys: ["mod+alt+s"] },
  { id: "entry.print", label: "command.print", category: "entry", keys: ["mod+p"] },
  { id: "reader.find", label: "command.find", category: "entry", keys: ["mod+f"], pane: "reader" },
  { id: "entry.toc", label: "command.toc", category: "entry", keys: [] },
  { id: "entry.gallery", label: "command.gallery", category: "entry", keys: ["i"] },
  {
    id: "entry.quick_look",
    label: "command.quick_look",
    category: "entry",
    keys: ["p"],
    dialog: "dialog.quick-look",
  },
  // Highlights and notes (batch B10). Legacy had no keys for them.
  { id: "entry.highlight", label: "command.highlight", category: "entry", keys: ["shift+h"] },
  { id: "entry.note", label: "command.note", category: "entry", keys: ["shift+n"] },
  { id: "entry.highlights_markdown", label: "command.highlights_markdown", category: "entry", keys: [] },
  { id: "highlights.export", label: "command.highlights_export", category: "app", keys: [] },
  { id: "entry.read_above", label: "command.mark_above_read", category: "entry", keys: [] },
  { id: "entry.read_below", label: "command.mark_below_read", category: "entry", keys: [] },
  // Timeline
  { id: "timeline.mark_all", label: "command.mark_all_read", category: "timeline", keys: ["shift+a"] },
  { id: "timeline.refresh", label: "command.refresh", category: "timeline", keys: ["r"] },
  { id: "timeline.unread", label: "command.toggle_unread_only", category: "timeline", keys: ["u"] },
  { id: "timeline.search", label: "command.search", category: "timeline", keys: ["/"] },
  { id: "timeline.shorts", label: "command.toggle_shorts", category: "timeline", keys: [] },
  { id: "timeline.sort", label: "command.toggle_sort", category: "timeline", keys: [] },
  { id: "timeline.group_date", label: "command.toggle_group_date", category: "timeline", keys: [] },
  { id: "timeline.masonry", label: "command.toggle_masonry", category: "timeline", keys: [] },
  { id: "timeline.images_only", label: "command.toggle_images_only", category: "timeline", keys: [] },
  // Subscriptions
  { id: "sub.edit", label: "command.edit_subscription", category: "subscriptions", keys: ["e"] },
  { id: "sub.unsubscribe", label: "command.unsubscribe", category: "subscriptions", keys: ["mod+backspace"] },
  { id: "sub.open_feed", label: "command.open_feed_url", category: "subscriptions", keys: ["o"] },
  { id: "sub.open_site", label: "command.open_site", category: "subscriptions", keys: ["mod+o"] },
  { id: "sub.toggle_folder", label: "command.toggle_folder", category: "subscriptions", keys: ["z"] },
  { id: "sub.collapse_all", label: "command.collapse_all", category: "subscriptions", keys: ["shift+c"] },
  { id: "sub.expand_all", label: "command.expand_all", category: "subscriptions", keys: ["shift+e"] },
  { id: "sub.manager", label: "command.feed_manager", category: "subscriptions", keys: [] },
  { id: "sub.move", label: "command.move_to_folder", category: "subscriptions", keys: [] },
  { id: "sub.refetch", label: "command.refetch", category: "subscriptions", keys: [] },
  // No default key: browsers keep Mod+Shift+R for a hard reload. The
  // desktop app's File menu gives it Mod+Shift+R.
  { id: "app.refresh_all", label: "command.refresh_all", category: "subscriptions", keys: [] },
  { id: "app.new_folder", label: "command.new_folder", category: "subscriptions", keys: [] },
  // Media (the podcast player). Space plays from the list; in the reader
  // it scrolls, as legacy.
  { id: "player.toggle", label: "command.player_toggle", category: "media", keys: ["space"], pane: "list" },
  { id: "player.back", label: "command.player_back", category: "media", keys: ["shift+arrowleft"] },
  { id: "player.forward", label: "command.player_forward", category: "media", keys: ["shift+arrowright"] },
  { id: "player.mute", label: "command.player_mute", category: "media", keys: [] },
  { id: "player.speed", label: "command.player_speed", category: "media", keys: [] },
  { id: "player.expand", label: "command.player_expand", category: "media", keys: [] },
  { id: "player.open_entry", label: "command.player_open", category: "media", keys: [] },
  { id: "player.close", label: "command.player_close", category: "media", keys: [] },
  // Layout
  { id: "focus.sidebar", label: "command.focus_sidebar", category: "layout", keys: ["g f"] },
  { id: "focus.timeline", label: "command.focus_timeline", category: "layout", keys: ["g t"] },
  { id: "focus.reader", label: "command.focus_reader", category: "layout", keys: ["g r"] },
  { id: "focus.left", label: "command.focus_left", category: "layout", keys: ["h"], keyOnly: true },
  { id: "layout.sidebar", label: "command.toggle_sidebar", category: "layout", keys: ["mod+b"] },
  { id: "layout.side", label: "command.sidebar_side", category: "layout", keys: [] },
  { id: "layout.wide", label: "command.wide_mode", category: "layout", keys: [] },
  { id: "theme.toggle", label: "command.toggle_theme", category: "layout", keys: [] },
  { id: "theme.light", label: "command.theme_light", category: "layout", keys: [] },
  { id: "theme.dark", label: "command.theme_dark", category: "layout", keys: [] },
  { id: "theme.system", label: "command.theme_system", category: "layout", keys: [] },
  // App
  {
    id: "app.palette",
    label: "command.palette",
    category: "app",
    keys: ["mod+k"],
    keyOnly: true,
    dialog: "dialog.palette",
    anywhere: true,
  },
  { id: "app.add", label: "command.add_feed", category: "app", keys: ["mod+n", "n"], anywhere: true },
  { id: "app.discover", label: "command.discover", category: "app", keys: [] },
  { id: "app.settings", label: "command.settings", category: "app", keys: ["mod+,", "g p"], anywhere: true },
  { id: "app.account", label: "command.account", category: "app", keys: [] },
  { id: "app.rules", label: "command.rules", category: "app", keys: [] },
  { id: "app.toolbar", label: "command.customize_toolbar", category: "app", keys: [] },
  { id: "app.data", label: "command.opml", category: "app", keys: [] },
  { id: "app.sign_out", label: "command.sign_out", category: "app", keys: [] },
  { id: "app.undo", label: "command.undo", category: "app", keys: ["mod+z"] },
  { id: "app.help", label: "command.help", category: "app", keys: ["?"], dialog: "dialog.help-sheet" },
] as const satisfies readonly CommandDef[];

export type CommandId = (typeof COMMANDS)[number]["id"];

/** The registry as plain definitions (for code that doesn't need the literal types). */
export const COMMAND_DEFS: readonly CommandDef[] = [...COMMANDS];
