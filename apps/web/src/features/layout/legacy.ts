// Old bookmarks: the legacy app's addresses (`/pictures`,
// `/articles/feed/3/entry/42`, `…/search/rust`; legacy router.rs) mapped to
// today's routes, so links people saved still land on the same list, search
// and entry. Anything else goes to All.

import { VIEW } from "./state";

const VIEW_NAMES: Record<string, number> = {
  articles: VIEW.articles,
  social: VIEW.social,
  pictures: VIEW.pictures,
  videos: VIEW.videos,
  audio: VIEW.audio,
  notifications: VIEW.notifications,
};

/** Legacy capped searches at this many characters. */
const MAX_SEARCH = 200;

function decode(s: string): string {
  try {
    return decodeURIComponent(s);
  } catch {
    return s;
  }
}

const id = (s: string | undefined): number | undefined => (s && /^\d+$/.test(s) ? Number(s) : undefined);

/**
 * Today's address for a legacy path (with its query string), or `/` when
 * the path means nothing. Read from the end, as legacy did: search words
 * may be any text, even "entry".
 */
export function legacyPath(pathname: string): string {
  const parts = pathname.split("/").filter((p) => p.length > 0);
  const params = new URLSearchParams();
  const suffix = (marker: string): string | undefined => {
    if (parts.length >= 2 && parts[parts.length - 2] === marker) {
      const value = parts[parts.length - 1];
      parts.length -= 2;
      return value;
    }
    return undefined;
  };
  const entry = id(suffix("entry"));
  const search = suffix("search");
  const q = search === undefined ? "" : decode(search).trim().slice(0, MAX_SEARCH);

  let path = "/";
  const [first, second, third] = parts;
  if (parts.length === 1 && (first === "starred" || first === "later" || first === "history")) {
    path = `/${first}`;
  } else if (parts.length === 2 && (first === "list" || first === "smart") && id(second) !== undefined) {
    path = `/${first}/${second}`;
  } else if (first !== undefined && first in VIEW_NAMES) {
    if (parts.length === 1) path = `/view/${VIEW_NAMES[first]}`;
    else if (parts.length === 3 && (second === "feed" || second === "folder") && id(third) !== undefined)
      path = `/${second}/${third}`;
  }
  // `/everything`, `/inbox/{id}` (inboxes are gone) and anything unknown: All.

  if (q) params.set("q", q);
  if (entry !== undefined) params.set("entry", String(entry));
  const query = params.toString();
  return query ? `${path}?${query}` : path;
}
