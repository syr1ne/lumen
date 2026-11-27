// A public list's addresses: its page and its feeds. The address its owner
// chose wins over the random one (both work).

import type { List } from "../../api/client";

/** The address part: the chosen one, else the random one. */
export function listAddress(list: Pick<List, "share_slug" | "custom_slug">): string {
  return list.custom_slug || list.share_slug;
}

/** The public page. */
export function shareUrl(list: Pick<List, "share_slug" | "custom_slug">, origin = location.origin): string {
  return `${origin}/l/${listAddress(list)}`;
}

/** The page for a chosen address that isn't saved yet (the live preview). */
export function addressUrl(slug: string, origin = location.origin): string {
  return `${origin}/l/${slug}`;
}

/** Shape of a chosen address, as the server checks it (`lists::check_address`). */
export const ADDRESS_PATTERN = /^[a-z0-9](?:[a-z0-9]|-(?!-)){1,38}[a-z0-9]$/;

/** Words nobody can choose (mirrors `lists::RESERVED_ADDRESSES`). */
export const RESERVED_ADDRESSES = new Set([
  "about",
  "account",
  "admin",
  "administrator",
  "api",
  "app",
  "assets",
  "atom",
  "edit",
  "feed",
  "feeds",
  "help",
  "home",
  "index",
  "json",
  "list",
  "lists",
  "login",
  "logout",
  "lumen",
  "new",
  "null",
  "official",
  "opml",
  "privacy",
  "public",
  "root",
  "rss",
  "security",
  "settings",
  "signin",
  "signup",
  "static",
  "support",
  "system",
  "terms",
  "undefined",
  "user",
  "users",
  "www",
]);

export type AddressProblem = "length" | "chars" | "hyphens" | "reserved";

/** An address typed by the owner, cleaned as the server will store it. */
export function cleanAddress(input: string): string {
  return input.trim().toLowerCase();
}

/** What is wrong with a typed address, if anything. */
export function addressProblem(input: string): AddressProblem | undefined {
  const slug = cleanAddress(input);
  if (slug.length < 3 || slug.length > 40) return "length";
  if (!/^[a-z0-9-]+$/.test(slug)) return "chars";
  if (!ADDRESS_PATTERN.test(slug)) return "hyphens";
  if (RESERVED_ADDRESSES.has(slug)) return "reserved";
  return undefined;
}

/**
 * A suggestion from the list's title: "Morning Reads!" → "morning-reads".
 * Letters outside a to z are dropped (accents first lose their marks).
 */
export function suggestAddress(title: string): string {
  return title
    .normalize("NFKD")
    .replace(/[̀-ͯ]/g, "")
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, "-")
    .replace(/^-+|-+$/g, "")
    .slice(0, 40)
    .replace(/-+$/g, "");
}
