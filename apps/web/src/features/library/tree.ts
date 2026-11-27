// Builds the sidebar tree from the flat library (folders by parent_id,
// subscriptions by folder_id), with unread counts rolled up into folders.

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
  unread: number;
}

const byOrder = <T extends { sort_order: number; id: number }>(a: T, b: T) =>
  a.sort_order - b.sort_order || a.id - b.id;

export function buildTree(library: Library): Tree {
  const known = new Set(library.folders.map((f) => f.id));
  const subsIn = new Map<number | null, Subscription[]>();
  for (const s of [...library.subscriptions].sort(byOrder)) {
    // A subscription pointing at an unknown folder shows at the top level.
    const key = s.folder_id != null && known.has(s.folder_id) ? s.folder_id : null;
    subsIn.set(key, [...(subsIn.get(key) ?? []), s]);
  }
  const foldersIn = new Map<number | null, Folder[]>();
  for (const f of [...library.folders].sort(byOrder)) {
    const key = f.parent_id != null && known.has(f.parent_id) ? f.parent_id : null;
    foldersIn.set(key, [...(foldersIn.get(key) ?? []), f]);
  }
  const visited = new Set<number>();
  const build = (parent: number | null): FolderNode[] =>
    (foldersIn.get(parent) ?? [])
      .filter((f) => !visited.has(f.id) && visited.add(f.id))
      .map((folder) => {
        const children = build(folder.id);
        const subscriptions = subsIn.get(folder.id) ?? [];
        const unread =
          subscriptions.reduce((n, s) => n + s.unread_count, 0) + children.reduce((n, c) => n + c.unread, 0);
        return { folder, children, subscriptions, unread };
      });
  const folders = build(null);
  const subscriptions = subsIn.get(null) ?? [];
  const unread = library.subscriptions.reduce((n, s) => n + s.unread_count, 0);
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

/** Folders in tree order, indented by depth (no-break spaces survive in `<option>`), for a `<select>`. */
export function folderChoices(library: Library | undefined): { id: number; label: string }[] {
  if (!library) return [];
  return flattenFolders(buildTree(library)).map((o) => ({
    id: o.folder.id,
    label: `${"\u00a0\u00a0".repeat(o.depth)}${o.folder.name}`,
  }));
}
