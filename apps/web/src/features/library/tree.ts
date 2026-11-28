// Builds the sidebar tree from the flat library (folders by parent_id,
// subscriptions by folder_id), with unread counts rolled up into folders.
// Every folder belongs to one category and holds only that category's
// feeds (ADR 0018), so the sidebar builds one tree per category group.

import type { Folder, Library, Subscription } from "../../api/client";

export interface FolderNode {
  folder: Folder;
  children: FolderNode[];
  subscriptions: Subscription[];
  /** Unread entries in this folder and all of its subfolders. */
  unread: number;
}

export interface Tree {
  folders: FolderNode[];
  /** Subscriptions at the top level. */
  subscriptions: Subscription[];
  /** Unread entries in the library given. */
  unread: number;
}

/** How the sidebar orders folders and feeds. */
export type SubscriptionSort = "manual" | "name" | "name-desc" | "unread" | "unread-asc" | "added";
export const SUBSCRIPTION_SORTS: readonly SubscriptionSort[] = [
  "manual",
  "name",
  "name-desc",
  "unread",
  "unread-asc",
  "added",
];

interface TreeOptions {
  sort?: SubscriptionSort;
  /** Leave out feeds with nothing unread, and folders left empty by that. */
  hideRead?: boolean;
  /** Kept even when `hideRead` would drop them (what is open right now). */
  keepFeedId?: number | undefined;
  keepFolderId?: number | undefined;
}

/** Adds to a map of lists (in place: copying the list per item was quadratic). */
function push<K, V>(map: Map<K, V[]>, key: K, value: V): void {
  const list = map.get(key);
  if (list) list.push(value);
  else map.set(key, [value]);
}

const byOrder = <T extends { sort_order: number; id: number }>(a: T, b: T) =>
  a.sort_order - b.sort_order || a.id - b.id;

const collator = () => new Intl.Collator(undefined, { sensitivity: "base", numeric: true });

/** Orders sibling rows: `name`, `unread` and `added` read the given values. */
function sorter<T extends { sort_order: number; id: number }>(
  sort: SubscriptionSort,
  name: (x: T) => string,
  unread: (x: T) => number,
  added: (x: T) => string,
): (a: T, b: T) => number {
  const c = collator();
  switch (sort) {
    case "manual":
      return byOrder;
    case "name":
      return (a, b) => c.compare(name(a), name(b)) || byOrder(a, b);
    case "name-desc":
      return (a, b) => c.compare(name(b), name(a)) || byOrder(a, b);
    case "unread":
      return (a, b) => unread(b) - unread(a) || c.compare(name(a), name(b)) || byOrder(a, b);
    case "unread-asc":
      return (a, b) => unread(a) - unread(b) || c.compare(name(a), name(b)) || byOrder(a, b);
    case "added":
      return (a, b) => added(b).localeCompare(added(a)) || byOrder(a, b);
  }
}

export function buildTree(library: Library, options: TreeOptions = {}): Tree {
  const sort = options.sort ?? "manual";
  const known = new Set(library.folders.map((f) => f.id));
  const subsIn = new Map<number | null, Subscription[]>();
  for (const s of library.subscriptions) {
    // A subscription pointing at an unknown folder shows at the top level.
    const key = s.folder_id != null && known.has(s.folder_id) ? s.folder_id : null;
    push(subsIn, key, s);
  }
  const subOrder = sorter<Subscription>(
    sort,
    (s) => s.title,
    (s) => s.unread_count,
    (s) => s.created_at,
  );
  const foldersIn = new Map<number | null, Folder[]>();
  for (const f of [...library.folders].sort(byOrder)) {
    const key = f.parent_id != null && known.has(f.parent_id) ? f.parent_id : null;
    push(foldersIn, key, f);
  }
  const keepSub = (s: Subscription) =>
    !options.hideRead || s.unread_count > 0 || s.feed_id === options.keepFeedId;
  const visited = new Set<number>();
  const build = (parent: number | null): FolderNode[] => {
    const nodes = (foldersIn.get(parent) ?? [])
      .filter((f) => !visited.has(f.id) && visited.add(f.id))
      .map((folder) => {
        const children = build(folder.id);
        const all = subsIn.get(folder.id) ?? [];
        const unread =
          all.reduce((n, s) => n + s.unread_count, 0) + children.reduce((n, c) => n + c.unread, 0);
        const subscriptions = all.filter(keepSub).sort(subOrder);
        return { folder, children, subscriptions, unread };
      })
      .filter(
        (n) =>
          !options.hideRead ||
          n.unread > 0 ||
          n.folder.id === options.keepFolderId ||
          n.children.length > 0 ||
          n.subscriptions.length > 0,
      );
    const unreadOf = new Map(nodes.map((n) => [n.folder.id, n.unread]));
    const order = sorter<Folder>(
      sort,
      (f) => f.name,
      (f) => unreadOf.get(f.id) ?? 0,
      (f) => f.created_at,
    );
    return nodes.sort((a, b) => order(a.folder, b.folder));
  };
  const folders = build(null);
  const subscriptions = (subsIn.get(null) ?? []).filter(keepSub).sort(subOrder);
  const unread = allUnread(library).total;
  return { folders, subscriptions, unread };
}

/** Folders as an indented list (for "move to folder" pickers). */
export function flattenFolders(tree: Tree): { folder: Folder; depth: number }[] {
  const out: { folder: Folder; depth: number }[] = [];
  const walk = (nodes: FolderNode[], depth: number) => {
    for (const n of nodes) {
      out.push({ folder: n.folder, depth });
      walk(n.children, depth + 1);
    }
  };
  walk(tree.folders, 0);
  return out;
}

/**
 * Folders in tree order, indented by depth (no-break spaces survive in
 * `<option>`), for a `<select>`. `exclude` leaves out a folder and
 * everything inside it (a folder can't move into its own subtree).
 */
export function folderChoices(
  library: Library | undefined,
  exclude?: number,
  category?: number,
): { id: number; label: string; depth: number; name: string; category: number }[] {
  if (!library) return [];
  const skip = exclude === undefined ? new Set<number>() : folderSubtree(library, exclude);
  const scoped = category === undefined ? library : categoryLibrary(library, category);
  return flattenFolders(buildTree(scoped))
    .filter((o) => !skip.has(o.folder.id))
    .map((o) => ({
      id: o.folder.id,
      label: `${"\u00a0\u00a0".repeat(o.depth)}${o.folder.name}`,
      depth: o.depth,
      name: o.folder.name,
      category: o.folder.category,
    }));
}

/** The nearest folder's value of an inherited setting (itself, then its parents). */
export function inherited<
  K extends "refresh_interval_secs" | "full_text" | "entry_order" | "pictures_layout",
>(
  library: Pick<Library, "folders">,
  folderId: number | null | undefined,
  key: K,
): NonNullable<Folder[K]> | undefined {
  const byId = new Map(library.folders.map((f) => [f.id, f]));
  let at = folderId == null ? undefined : byId.get(folderId);
  for (let depth = 0; at && depth < 70; depth++) {
    const value = at[key];
    if (value != null) return value as NonNullable<Folder[K]>;
    at = at.parent_id == null ? undefined : byId.get(at.parent_id);
  }
  return undefined;
}

/**
 * A folder's display setting (entry order, Pictures layout) for a list: the
 * folder's own or its nearest ancestor's, or a feed's folder's. Undefined
 * when nothing overrides the account's preference.
 */
export function scopeFolderSetting<K extends "entry_order" | "pictures_layout">(
  library: Pick<Library, "folders" | "subscriptions"> | undefined,
  scope: { kind: string; feedId?: number; folderId?: number },
  key: K,
): NonNullable<Folder[K]> | undefined {
  if (!library) return undefined;
  if (scope.kind === "folder") return inherited(library, scope.folderId, key);
  if (scope.kind === "feed") {
    const sub = library.subscriptions.find((s) => s.feed_id === scope.feedId);
    return inherited(library, sub?.folder_id, key);
  }
  return undefined;
}

/** Unread counts of a library's feeds: in total and per category. */
export function allUnread(library: Pick<Library, "subscriptions">): { total: number; byView: number[] } {
  const byView = [0, 0, 0, 0, 0, 0];
  let total = 0;
  for (const s of library.subscriptions) {
    total += s.unread_count;
    byView[s.view_type] = (byView[s.view_type] ?? 0) + s.unread_count;
  }
  return { total, byView };
}

/** Whether a folder is hidden: marked so, or inside a hidden folder. */
export function isHiddenFolder(library: Pick<Library, "folders">, id: number | null | undefined): boolean {
  const byId = new Map(library.folders.map((f) => [f.id, f]));
  let at = id == null ? undefined : byId.get(id);
  for (let depth = 0; at && depth < 70; depth++) {
    if (at.hidden) return true;
    at = at.parent_id == null ? undefined : byId.get(at.parent_id);
  }
  return false;
}

/** Whether a feed is hidden: marked so, or in a hidden folder. */
export function isHiddenSub(library: Pick<Library, "folders">, sub: Subscription): boolean {
  return sub.hidden || isHiddenFolder(library, sub.folder_id);
}

/**
 * The library without hidden feeds and folders. While hidden feeds are
 * locked the server already leaves them out; while unlocked they appear
 * only in the Hidden tab.
 */
export function visibleLibrary(library: Library): Library {
  if (!library.folders.some((f) => f.hidden) && !library.subscriptions.some((s) => s.hidden)) return library;
  return {
    ...library,
    folders: library.folders.filter((f) => !isHiddenFolder(library, f.id)),
    subscriptions: library.subscriptions.filter((s) => !isHiddenSub(library, s)),
  };
}

/**
 * What the Hidden tab shows: the hidden feeds, the hidden folders, and the
 * folders that hold them (so they appear where they are).
 */
export function hiddenLibrary(library: Library): Library {
  const subscriptions = library.subscriptions.filter((s) => isHiddenSub(library, s));
  const byId = new Map(library.folders.map((f) => [f.id, f]));
  const keep = new Set<number>();
  const withParents = (id: number | null | undefined) => {
    let at = id == null ? undefined : byId.get(id);
    for (let depth = 0; at && depth < 70 && !keep.has(at.id); depth++) {
      keep.add(at.id);
      at = at.parent_id == null ? undefined : byId.get(at.parent_id);
    }
  };
  for (const f of library.folders) if (isHiddenFolder(library, f.id)) withParents(f.id);
  for (const s of subscriptions) withParents(s.folder_id);
  return { ...library, folders: library.folders.filter((f) => keep.has(f.id)), subscriptions };
}

/** One category's folders and feeds. */
export function categoryLibrary(library: Library, category: number): Library {
  return {
    ...library,
    folders: library.folders.filter((f) => f.category === category),
    subscriptions: library.subscriptions.filter((s) => s.view_type === category),
  };
}

/** A folder and every folder inside it, at any depth. */
export function folderSubtree(library: Pick<Library, "folders">, id: number): Set<number> {
  const out = new Set([id]);
  let grew = true;
  while (grew) {
    grew = false;
    for (const f of library.folders) {
      if (f.parent_id != null && out.has(f.parent_id) && !out.has(f.id)) {
        out.add(f.id);
        grew = true;
      }
    }
  }
  return out;
}

/** "Parent › Child" for a folder. */
export function folderPath(library: Pick<Library, "folders">, id: number | null | undefined): string {
  const byId = new Map(library.folders.map((f) => [f.id, f]));
  const names: string[] = [];
  let at = id == null ? undefined : byId.get(id);
  while (at && names.length < 70) {
    names.unshift(at.name);
    at = at.parent_id == null ? undefined : byId.get(at.parent_id);
  }
  return names.join(" › ");
}

/** The website a subscription belongs to (its site, else its feed's host). */
function siteHost(sub: Pick<Subscription, "site_url" | "url">): string | undefined {
  for (const raw of [sub.site_url, sub.url]) {
    if (!raw) continue;
    try {
      const url = new URL(raw);
      if (url.protocol === "http:" || url.protocol === "https:") return url.hostname.replace(/^www\./, "");
    } catch {
      // Not a URL: try the next one.
    }
  }
  return undefined;
}

/** Feeds from one website, shown together. */
export interface SiteGroup {
  key: string;
  host: string;
  subscriptions: Subscription[];
  unread: number;
}

export const isSiteGroup = (x: Subscription | SiteGroup): x is SiteGroup => "host" in x;

/**
 * Puts feeds from the same website (two or more) into one group, where the
 * first of them was; the rest keep their order.
 */
export function groupBySite(subs: Subscription[], scope: string): (Subscription | SiteGroup)[] {
  const byHost = new Map<string, Subscription[]>();
  for (const s of subs) {
    const host = siteHost(s);
    if (host) push(byHost, host, s);
  }
  const out: (Subscription | SiteGroup)[] = [];
  const placed = new Set<string>();
  for (const s of subs) {
    const host = siteHost(s);
    const group = host ? byHost.get(host) : undefined;
    if (!host || !group || group.length < 2) {
      out.push(s);
      continue;
    }
    if (placed.has(host)) continue;
    placed.add(host);
    out.push({
      key: `${scope}:${host}`,
      host,
      subscriptions: group,
      unread: group.reduce((n, x) => n + x.unread_count, 0),
    });
  }
  return out;
}
