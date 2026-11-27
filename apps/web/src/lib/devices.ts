// Readable names for signed-in browsers and apps ("Chrome on macOS",
// "Lumen for Windows") from what the server recorded: the session's kind,
// the name the app gave and the user agent.

import { t } from "../i18n";

export interface UserAgentInfo {
  browser?: string;
  os?: string;
}

const BROWSERS: [RegExp, string][] = [
  [/\bEdg(?:e|A|iOS)?\//, "Edge"],
  [/\b(?:OPR|Opera)\//, "Opera"],
  [/\bSamsungBrowser\//, "Samsung Internet"],
  [/\bVivaldi\//, "Vivaldi"],
  [/\b(?:Firefox|FxiOS)\//, "Firefox"],
  [/\b(?:Chrome|CriOS|Chromium)\//, "Chrome"],
  [/\bVersion\/[\d.]+.*\bSafari\//, "Safari"],
];

const SYSTEMS: [RegExp, string][] = [
  [/\biPhone\b/, "iOS"],
  [/\biPad\b/, "iPadOS"],
  [/\bAndroid\b/, "Android"],
  [/\bCrOS\b/, "ChromeOS"],
  [/\bWindows\b/, "Windows"],
  [/\b(?:Macintosh|Mac OS X)\b/, "macOS"],
  [/\bLinux\b/, "Linux"],
];

/** The browser and operating system in a `User-Agent` string, when known. */
export function parseUserAgent(ua: string | null | undefined): UserAgentInfo {
  const info: UserAgentInfo = {};
  if (!ua) return info;
  const browser = BROWSERS.find(([re]) => re.test(ua));
  if (browser) info.browser = browser[1];
  const os = SYSTEMS.find(([re]) => re.test(ua));
  if (os) info.os = os[1];
  return info;
}

/** The system named by the desktop app's device name ("Lumen desktop (macOS)"). */
function desktopSystem(name: string): string | undefined {
  return /^Lumen desktop \((.+)\)$/.exec(name.trim())?.[1];
}

export interface SessionLike {
  kind: "browser" | "device" | "token";
  name: string;
  user_agent?: string | null;
}

/** What a session is called in Settings → Devices. */
export function deviceLabel(s: SessionLike): string {
  if (s.kind === "token") return s.name || t("devices.token");
  if (s.kind === "device") {
    const os = desktopSystem(s.name);
    if (os) return t("devices.app_on", { os });
    return s.name || t("settings.device");
  }
  const { browser, os } = parseUserAgent(s.user_agent);
  if (browser && os) return t("devices.browser_on", { browser, os });
  return browser ?? os ?? t("settings.browser");
}
