// Discovery helpers without UI: RSSHub route forms, list addresses and the
// OPML import tree with its selection (export links are in exportLink.ts).
// Tested in discover.test.ts.

import type { Schemas } from "../../api/client";

export type Route = Schemas["RsshubRoute"];
export type OpmlPreview = Schemas["OpmlPreview"];
export type OpmlPreviewFeed = Schemas["OpmlPreviewFeed"];

/**
 * Fills a route path (`/github/issue/:user/:repo/:state?`) with parameter
 * values into an `rsshub://` address; `undefined` while a required one is
 * empty. An empty optional parameter ends the path (later ones can't be
 * given without it).
 */
export function fillRoute(path: string, values: Record<string, string>): string | undefined {
  const out: string[] = [];
  for (const seg of path.replace(/^\/+/, "").split("/")) {
    if (!seg.startsWith(":")) {
      out.push(seg);
      continue;
    }
    const optional = seg.endsWith("?");
    const name = /^:(\w+)/.exec(seg)?.[1] ?? "";
    const v = (values[name] ?? "").trim();
    if (!v) {
      if (optional) break;
      return undefined;
    }
    // As typed: some parameters are paths themselves (`a/b`), and some are
    // already encoded. Only what would end the path is escaped: a space,
    // `?` (it would start a query) and `#` (it would cut the address).
    out.push(v.replace(/[ ?#]/g, (c) => `%${c.charCodeAt(0).toString(16).toUpperCase()}`));
  }
  return `rsshub://${out.join("/")}`;
}

/** The RSSHub documentation page for a route's first category. */
export function routeDocsUrl(route: Pick<Route, "categories">): string {
  const c = route.categories?.[0];
  return c ? `https://docs.rsshub.app/routes/${encodeURIComponent(c)}` : "https://docs.rsshub.app/";
}

/** A word to look up among RSSHub routes rather than an address. */
export function isSearchWord(input: string): boolean {
  const s = input.trim();
  return (
    s.length > 0 && !s.includes(".") && !s.includes("://") && !s.includes("/") && !/^localhost\b/.test(s)
  );
}

// ── OPML import preview ───────────────────────────────────────────────────

export interface ImportFolder {
  id: number;
  name: string;
  folders: ImportFolder[];
  feeds: OpmlPreviewFeed[];
}

/** The preview's flat lists as a tree; the root has id -1 and no name. */
export function importTree(p: Pick<OpmlPreview, "folders" | "feeds">): ImportFolder {
  const root: ImportFolder = { id: -1, name: "", folders: [], feeds: [] };
  const byId = new Map<number, ImportFolder>();
  for (const f of p.folders) {
    const node: ImportFolder = { id: f.id, name: f.name, folders: [], feeds: [] };
    byId.set(f.id, node);
    (f.parent != null ? (byId.get(f.parent) ?? root) : root).folders.push(node);
  }
  for (const feed of p.feeds) (feed.folder != null ? (byId.get(feed.folder) ?? root) : root).feeds.push(feed);
  return root;
}

/** Only new feeds can be chosen (followed, repeated and invalid ones can't). */
export const choosable = (f: OpmlPreviewFeed) => f.status === "new";

/** Every new feed in a folder and the folders inside it. */
export function folderUrls(folder: ImportFolder): string[] {
  return [
    ...folder.feeds.filter(choosable).map((f) => f.url),
    ...folder.folders.flatMap((sub) => folderUrls(sub)),
  ];
}

/** Whether all, none or some of a folder's new feeds are chosen. */
export function folderState(folder: ImportFolder, chosen: ReadonlySet<string>): "all" | "none" | "some" {
  const urls = folderUrls(folder);
  const n = urls.filter((u) => chosen.has(u)).length;
  return n === 0 ? "none" : n === urls.length ? "all" : "some";
}

/** `chosen` with `urls` added (`on`) or removed. */
export function withUrls(chosen: ReadonlySet<string>, urls: readonly string[], on: boolean): Set<string> {
  const next = new Set(chosen);
  for (const u of urls) {
    if (on) next.add(u);
    else next.delete(u);
  }
  return next;
}

/** A feed matches a filter by its name or address. */
export function feedMatches(f: Pick<OpmlPreviewFeed, "url" | "title">, query: string): boolean {
  const q = query.trim().toLowerCase();
  return !q || f.url.toLowerCase().includes(q) || (f.title ?? "").toLowerCase().includes(q);
}

/** A folder is shown under a filter when its name or any feed inside matches. */
export function folderMatches(folder: ImportFolder, query: string): boolean {
  const q = query.trim().toLowerCase();
  return (
    !q ||
    folder.name.toLowerCase().includes(q) ||
    folder.feeds.some((f) => feedMatches(f, q)) ||
    folder.folders.some((sub) => folderMatches(sub, q))
  );
}

/** The new feeds that match a filter. */
export function matchingUrls(p: Pick<OpmlPreview, "feeds">, query: string): string[] {
  return p.feeds.filter((f) => choosable(f) && feedMatches(f, query)).map((f) => f.url);
}

/**
 * An OPML file's text in its own encoding: by its byte order mark, else
 * the encoding its XML declaration names, else UTF-8, as the server reads
 * one it downloads (`File.text()` reads every file as UTF-8, which turns an
 * ISO-8859-1 file's accents into replacement characters and a UTF-16 one
 * into noise). A declaration readable as ASCII that says UTF-16 is wrong.
 */
export function opmlText(bytes: Uint8Array): string {
  const [a, b, c] = bytes;
  const bom =
    a === 0xef && b === 0xbb && c === 0xbf
      ? "utf-8"
      : a === 0xff && b === 0xfe
        ? "utf-16le"
        : a === 0xfe && b === 0xff
          ? "utf-16be"
          : undefined;
  if (bom) return new TextDecoder(bom).decode(bytes);
  const head = new TextDecoder("windows-1252").decode(bytes.subarray(0, 1024));
  const label = /^\s*<\?xml[^>]*?\sencoding\s*=\s*["']([^"']+)["']/i.exec(head)?.[1]?.trim();
  let declared: TextDecoder | undefined;
  if (label) {
    try {
      const d = new TextDecoder(label);
      if (!d.encoding.startsWith("utf-16")) declared = d;
    } catch {
      // An encoding the browser doesn't know: read as UTF-8.
    }
  }
  return (declared ?? new TextDecoder("utf-8")).decode(bytes);
}
