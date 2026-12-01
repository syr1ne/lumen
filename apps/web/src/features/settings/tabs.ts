// Settings' sections, apart from the page so the palette can list them
// without loading Settings.

import type { IconName } from "../../components/Icon";
import type { Key } from "../../i18n";

export const TABS: {
  id: string;
  label: Key;
  /** Its row in the list of sections on a phone. */
  icon: IconName;
  admin?: boolean;
  desktop?: boolean;
}[] = [
  { id: "account", label: "settings.account", icon: "user" },
  { id: "devices", label: "settings.devices", icon: "phone" },
  { id: "appearance", label: "settings.appearance", icon: "sun" },
  { id: "library", label: "settings.library", icon: "folder" },
  { id: "rules", label: "rules.title", icon: "sliders" },
  { id: "notifications", label: "notify.title", icon: "bell" },
  { id: "shortcuts", label: "shortcuts.title", icon: "keyboard" },
  { id: "desktop", label: "desktop.tab", icon: "monitor", desktop: true },
  { id: "users", label: "users.title", icon: "users", admin: true },
  { id: "server", label: "settings.server", icon: "server", admin: true },
  { id: "about", label: "about.title", icon: "info" },
];
