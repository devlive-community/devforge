// A search in a tree: the folders that hold matches are opened, so the matches show.

import type { Item } from "./types.ts";

/** Folders a search opens by itself; the rest stay closed, for the user to open. */
export const OPENED_FOLDERS = 60;

/**
 * The children of the folders to open below `top`, by the folder's key: level by level, so
 * that near matches come first, until `limit` folders are open. A folder without matching
 * children, or that cannot be read, stays closed. Stops early once `live` says no.
 */
export async function openMatches(
  top: readonly Item[],
  keyOf: (item: Item) => string,
  load: (key: string) => Promise<Item[]>,
  live: () => boolean,
  limit: number = OPENED_FOLDERS,
): Promise<Map<string, Item[]>> {
  const opened = new Map<string, Item[]>();
  let level = top.filter((item) => item.hasChildren);
  let left = limit;
  while (level.length > 0 && left > 0 && live()) {
    const folders = level.slice(0, left);
    left -= folders.length;
    const loaded = await Promise.all(folders.map((folder) => load(keyOf(folder)).catch(() => [] as Item[])));
    level = [];
    folders.forEach((folder, index) => {
      const items = loaded[index] ?? [];
      if (items.length === 0) return;
      opened.set(keyOf(folder), items);
      level.push(...items.filter((item) => item.hasChildren));
    });
  }
  return opened;
}
