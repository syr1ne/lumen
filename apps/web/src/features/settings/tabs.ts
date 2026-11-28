// Settings' sections, apart from the page so the palette can list them
// without loading Settings.

import type { Key } from "../../i18n";

export const TABS: { id: string; label: Key; admin?: boolean; desktop?: boolean }[] = [
  { id: "account", label: "settings.account" },
  { id: "devices", label: "settings.devices" },
  { id: "appearance", label: "settings.appearance" },
  { id: "library", label: "settings.library" },
  { id: "rules", label: "rules.title" },
  { id: "notifications", label: "notify.title" },
  { id: "shortcuts", label: "shortcuts.title" },
  { id: "desktop", label: "desktop.tab", desktop: true },
  { id: "users", label: "users.title", admin: true },
  { id: "server", label: "settings.server", admin: true },
  { id: "about", label: "about.title" },
];
